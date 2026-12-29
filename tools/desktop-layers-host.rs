//! HOST state/resource tests of the real WM layer planner, not GPU execution.
#[path = "../apps/src/wm.rs"]
mod wm;
pub use wm::{Desktop, Rect};
mod os {
    pub use minik_abi::*;
    pub use std::eprintln;
    pub type Result<T> = core::result::Result<T, i64>;
    pub mod graphics {
        use super::*;
        use std::{cell::RefCell, collections::BTreeMap, marker::PhantomData};
        pub struct Compositor<'a> {
            size: (u64, u64),
            textures: RefCell<BTreeMap<u64, GpuTexture>>,
            next: std::cell::Cell<u64>,
            attempts: std::cell::Cell<usize>,
            fail: std::cell::Cell<Option<usize>>,
            _life: PhantomData<&'a ()>,
        }
        impl Compositor<'_> {
            pub fn new(width: u64, height: u64) -> Self {
                Self {
                    size: (width, height),
                    textures: RefCell::new(BTreeMap::new()),
                    next: std::cell::Cell::new(1),
                    attempts: std::cell::Cell::new(0),
                    fail: std::cell::Cell::new(None),
                    _life: PhantomData,
                }
            }
            pub fn dimensions(&self) -> (u64, u64) {
                self.size
            }
            pub fn create(&self, width: u64, height: u64) -> Result<GpuTexture> {
                let attempt = self.attempts.get() + 1;
                self.attempts.set(attempt);
                if self.fail.get() == Some(attempt) {
                    return Err(QUOTA);
                }
                let mut textures = self.textures.borrow_mut();
                if textures.len() == GPU_MAX_TEXTURES {
                    return Err(QUOTA);
                }
                let bytes = self.size.0 * self.size.1 * 4
                    + textures
                        .values()
                        .map(|t| t.width * t.height * 4)
                        .sum::<u64>()
                    + width * height * 4;
                if bytes > GPU_MAX_BYTES {
                    return Err(QUOTA);
                }
                let texture = GpuTexture {
                    width,
                    height,
                    handle: self.next.get(),
                };
                self.next.set(texture.handle + 1);
                textures.insert(texture.handle, texture);
                Ok(texture)
            }
            pub fn destroy(&self, handle: u64) -> Result<()> {
                self.textures.borrow_mut().remove(&handle).ok_or(INVALID)?;
                Ok(())
            }
            pub fn count(&self) -> usize {
                self.textures.borrow().len()
            }
            pub fn attempts(&self) -> usize {
                self.attempts.get()
            }
            pub fn fail_after(&self, offset: usize) {
                self.fail.set(Some(self.attempts.get() + offset));
            }
        }
    }
}
#[path = "../apps/src/bin/minikwm/layers.rs"]
mod layers;

#[test]
fn retained_handles_survive_cursor_move_focus_and_same_size_window_move() {
    let gpu = os::graphics::Compositor::new(1280, 800);
    let base = gpu.create(1280, 800).unwrap();
    let mut desktop = Desktop::new(1280, 800);
    let mut layers = layers::Layers::new();
    assert!(layers.prepare(&gpu, &desktop, 1).unwrap());
    let before: Vec<_> = layers
        .windows
        .iter()
        .flatten()
        .map(|w| (w.id, w.texture.handle))
        .collect();
    let attempts = gpu.attempts();
    desktop.x += 3;
    assert!(!layers.prepare(&gpu, &desktop, 1).unwrap());
    desktop.windows[0].x += 20;
    assert!(layers.prepare(&gpu, &desktop, 1).unwrap());
    assert_eq!(gpu.attempts(), attempts);
    assert_eq!(
        before,
        layers
            .windows
            .iter()
            .flatten()
            .map(|w| (w.id, w.texture.handle))
            .collect::<Vec<_>>()
    );
    let (frame, count) = layers.frame(base, 1);
    assert_eq!(count, before.len() + 2);
    assert_eq!(frame[0].alpha, 0);
    for (layer, window) in frame[1..count - 1]
        .iter()
        .zip(layers.windows.iter().flatten())
    {
        assert_eq!(layer.handle, window.texture.handle);
        assert_eq!(layer.alpha, 1);
        assert_eq!(
            (layer.x, layer.y),
            (window.rect.x as u64, window.rect.y as u64)
        );
    }
    assert_eq!(frame[count - 1].handle, layers.overlay.unwrap().handle);
}

#[test]
fn hide_resize_and_budget_fallback_release_every_obsolete_texture() {
    let gpu = os::graphics::Compositor::new(1280, 800);
    gpu.create(1280, 800).unwrap();
    let mut desktop = Desktop::new(1280, 800);
    let mut layers = layers::Layers::new();
    layers.prepare(&gpu, &desktop, 1).unwrap();
    desktop.hidden[0] = true;
    layers.prepare(&gpu, &desktop, 1).unwrap();
    assert_eq!(gpu.count(), 4);
    desktop.windows[1].w += 8;
    layers.prepare(&gpu, &desktop, 1).unwrap();
    assert_eq!(gpu.count(), 4);
    for id in 0..7 {
        desktop.opened[id] = true;
        desktop.hidden[id] = false;
        desktop.windows[id] = Rect {
            x: 40,
            y: 80,
            w: 300,
            h: 200,
        };
    }
    assert!(layers.prepare(&gpu, &desktop, 1).unwrap());
    assert!(!layers.enabled);
    assert_eq!(gpu.count(), 1);
    let attempts = gpu.attempts();
    assert!(!layers.prepare(&gpu, &desktop, 1).unwrap());
    assert_eq!(gpu.attempts(), attempts);
    desktop.hidden[6] = true;
    assert!(layers.prepare(&gpu, &desktop, 1).unwrap());
    assert!(layers.enabled);
    assert_eq!(gpu.count(), 8);
}

#[test]
fn allocation_failure_rolls_back_without_retrying_on_every_pointer_event() {
    let gpu = os::graphics::Compositor::new(1280, 800);
    gpu.create(1280, 800).unwrap();
    gpu.fail_after(3);
    let mut desktop = Desktop::new(1280, 800);
    let mut layers = layers::Layers::new();
    assert!(layers.prepare(&gpu, &desktop, 1).unwrap());
    assert!(!layers.enabled);
    assert_eq!(gpu.count(), 1);
    let attempts = gpu.attempts();
    desktop.x += 1;
    assert!(!layers.prepare(&gpu, &desktop, 1).unwrap());
    assert_eq!(gpu.attempts(), attempts);
}

#[test]
fn hidpi_clips_offscreen_shadows_and_preserves_gpu_memory_quota() {
    let gpu = os::graphics::Compositor::new(2560, 1600);
    gpu.create(2560, 1600).unwrap();
    let mut desktop = Desktop::new(1280, 800);
    desktop.windows[0].x = -30;
    let mut layers = layers::Layers::new();
    layers.prepare(&gpu, &desktop, 2).unwrap();
    assert!(layers.enabled);
    for window in layers.windows.iter().flatten() {
        assert!(window.rect.x >= 0 && window.rect.y >= 0);
        assert_eq!(window.texture.width, (window.rect.w * 2) as u64);
    }
    for id in 0..6 {
        desktop.opened[id] = true;
        desktop.hidden[id] = false;
        desktop.windows[id] = Rect {
            x: 0,
            y: 0,
            w: 1200,
            h: 700,
        };
    }
    layers.prepare(&gpu, &desktop, 2).unwrap();
    assert!(!layers.enabled);
    assert_eq!(gpu.count(), 1);
}
