use super::{os, Desktop, Rect};

const WINDOW_LAYERS: usize = os::GPU_MAX_TEXTURES - 2;

#[derive(Clone, Copy)]
pub struct Window {
    pub id: usize,
    pub rect: Rect,
    pub texture: os::GpuTexture,
}

pub struct Layers {
    pub overlay: Option<os::GpuTexture>,
    pub windows: [Option<Window>; WINDOW_LAYERS],
    pub enabled: bool,
    fallback: bool,
    focus: Option<usize>,
    fullscreen: Option<usize>,
    workspace: u8,
    desired: [Option<(usize, Rect)>; WINDOW_LAYERS],
    fits: bool,
}

pub fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    let right = (a.x + a.w).min(b.x + b.w);
    let bottom = (a.y + a.h).min(b.y + b.h);
    (right > x && bottom > y).then_some(Rect {
        x,
        y,
        w: right - x,
        h: bottom - y,
    })
}

impl Layers {
    pub fn new() -> Self {
        Self {
            overlay: None,
            windows: [None; WINDOW_LAYERS],
            enabled: false,
            fallback: false,
            focus: None,
            fullscreen: None,
            workspace: 0,
            desired: [None; WINDOW_LAYERS],
            fits: false,
        }
    }

    fn release(&mut self, gpu: &os::graphics::Compositor<'_>) -> os::Result<()> {
        for window in &mut self.windows {
            if let Some(window) = window.take() {
                gpu.destroy(window.texture.handle)?;
            }
        }
        if let Some(texture) = self.overlay.take() {
            gpu.destroy(texture.handle)?;
        }
        self.enabled = false;
        Ok(())
    }

    /// Returns true when every surface needs a fresh complete image.
    pub fn prepare(
        &mut self,
        gpu: &os::graphics::Compositor<'_>,
        desktop: &Desktop,
        scale: i32,
    ) -> os::Result<bool> {
        let (width, height) = gpu.dimensions();
        let screen = Rect {
            x: 0,
            y: 0,
            w: width as i32 / scale,
            h: height as i32 / scale,
        };
        let mut desired = [None; WINDOW_LAYERS];
        let mut count = 0;
        let mut bytes = width * height * 4 * 3; // scanout, backdrop and overlay
        let mut fits = true;
        for id in desktop.order {
            if !desktop.visible(id) || desktop.fullscreen.is_some_and(|active| active != id) {
                continue;
            }
            let r = desktop.windows[id];
            let Some(rect) = intersect(
                Rect {
                    x: r.x - 12,
                    y: r.y - 5,
                    w: r.w + 24,
                    h: r.h + 24,
                },
                screen,
            ) else {
                continue;
            };
            if count == WINDOW_LAYERS {
                fits = false;
                break;
            }
            bytes += (rect.w * scale) as u64 * (rect.h * scale) as u64 * 4;
            desired[count] = Some((id, rect));
            count += 1;
        }
        fits &= bytes <= os::GPU_MAX_BYTES;
        if self.fallback
            && desired == self.desired
            && fits == self.fits
            && self.focus == desktop.active()
            && self.fullscreen == desktop.fullscreen
            && self.workspace == desktop.workspace
        {
            return Ok(false);
        }
        self.desired = desired;
        self.fits = fits;
        let context_changed = self.focus != desktop.active()
            || self.fullscreen != desktop.fullscreen
            || self.workspace != desktop.workspace;
        self.focus = desktop.active();
        self.fullscreen = desktop.fullscreen;
        self.workspace = desktop.workspace;
        if !fits {
            let changed = self.enabled;
            self.release(gpu)?;
            if !self.fallback {
                os::eprintln!(
                    "wm: GPU layer budget exceeded; retained single-scene CPU composition"
                );
            }
            self.fallback = true;
            return Ok(changed);
        }
        let mut changed = !self.enabled || context_changed;
        for (old, next) in self.windows.iter().zip(desired.iter()) {
            if old.map(|w| (w.id, w.rect)) != *next {
                changed = true;
            }
        }
        if !changed {
            return Ok(false);
        }
        let mut previous = core::mem::replace(&mut self.windows, [None; WINDOW_LAYERS]);
        for old in &mut previous {
            if old.is_some_and(|window| {
                !desired.iter().flatten().any(|(id, rect)| {
                    *id == window.id
                        && (rect.w * scale) as u64 == window.texture.width
                        && (rect.h * scale) as u64 == window.texture.height
                })
            }) {
                gpu.destroy(old.take().expect("obsolete layer").texture.handle)?;
            }
        }
        let result = (|| {
            if self.overlay.is_none() {
                self.overlay = Some(gpu.create(width, height)?);
            }
            for (slot, desired) in self.windows.iter_mut().zip(desired) {
                if let Some((id, rect)) = desired {
                    let retained = previous
                        .iter_mut()
                        .find(|old| old.is_some_and(|window| window.id == id))
                        .and_then(Option::take);
                    *slot = Some(Window {
                        id,
                        rect,
                        texture: if let Some(window) = retained {
                            window.texture
                        } else {
                            gpu.create((rect.w * scale) as u64, (rect.h * scale) as u64)?
                        },
                    });
                }
            }
            Ok(())
        })();
        if let Err(error) = result {
            for old in previous.into_iter().flatten() {
                gpu.destroy(old.texture.handle)?;
            }
            self.release(gpu)?;
            if error != os::QUOTA && error != os::NO_MEMORY {
                return Err(error);
            }
            os::eprintln!(
                "wm: GPU layer allocation failed error={}; CPU scene retained",
                error
            );
            self.fallback = true;
            return Ok(true);
        }
        self.enabled = true;
        self.fallback = false;
        Ok(true)
    }

    pub fn frame(
        &self,
        backdrop: os::GpuTexture,
        scale: i32,
    ) -> ([os::GpuLayer; os::GPU_MAX_LAYERS], usize) {
        let mut layers = [os::GpuLayer::default(); os::GPU_MAX_LAYERS];
        layers[0] = os::GpuLayer {
            handle: backdrop.handle,
            source_width: backdrop.width,
            source_height: backdrop.height,
            width: backdrop.width,
            height: backdrop.height,
            ..os::GpuLayer::default()
        };
        let mut count = 1;
        for window in self.windows.iter().flatten() {
            layers[count] = os::GpuLayer {
                handle: window.texture.handle,
                source_width: window.texture.width,
                source_height: window.texture.height,
                x: (window.rect.x * scale) as u64,
                y: (window.rect.y * scale) as u64,
                width: window.texture.width,
                height: window.texture.height,
                alpha: 1,
                ..os::GpuLayer::default()
            };
            count += 1;
        }
        if let Some(overlay) = self.overlay {
            layers[count] = os::GpuLayer {
                handle: overlay.handle,
                source_width: overlay.width,
                source_height: overlay.height,
                width: overlay.width,
                height: overlay.height,
                alpha: 1,
                ..os::GpuLayer::default()
            };
            count += 1;
        }
        (layers, count)
    }
}
