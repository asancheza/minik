//! Real recorder UI/controller + writer on HOST with explicit syscall shims.
//! Fixtures are test pixels/PCM, never evidence of a Native recording.
#![allow(dead_code)]
extern crate minik_abi;
extern crate self as minik_apps;
#[path = "../user/src/buffer.rs"]
mod buffer;
#[path = "../apps/src/recorder.rs"]
pub mod recorder;
use buffer::Buffer;
#[derive(Clone, Copy)]
pub struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}
impl Rect {
    fn contains(self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}
pub struct Row<'a>(&'a mut Vec<String>);
impl Row<'_> {
    fn rect(&mut self, _: Rect, _: u32) {}
    fn circle(&mut self, _: i32, _: i32, _: i32, _: u32) {}
    fn text(&mut self, _: i32, _: i32, text: &str, _: u32) {
        self.0.push(text.into());
    }
}
mod os {
    pub use minik_abi::*;
    pub use std::eprintln;
    use std::{
        collections::{BTreeMap, VecDeque},
        sync::{LazyLock, Mutex},
    };
    pub type Result<T> = core::result::Result<T, i64>;
    #[derive(Default)]
    pub struct State {
        pub now: u64,
        pub files: BTreeMap<String, Vec<u8>>,
        pub fds: BTreeMap<u64, String>,
        pub pages: BTreeMap<u64, usize>,
        pub next: u64,
        pub capture: bool,
        pub busy: bool,
        pub no_memory: bool,
        pub fail_after: Option<usize>,
        pub capacity: usize,
        pub packets: VecDeque<AudioPacket>,
        pub starts: usize,
        pub stop_error: bool,
        pub open_error: Option<i64>,
        pub unsupported_fs: bool,
    }
    pub static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| {
        Mutex::new(State {
            now: 1000,
            capacity: 2 * 1024 * 1024,
            ..State::default()
        })
    });
    pub fn monotonic_ms() -> Result<u64> {
        Ok(STATE.lock().unwrap().now)
    }
    pub fn open_mode(path: &str, _: u64, mode: u64) -> Result<u64> {
        assert_eq!(mode, 0o600);
        let mut s = STATE.lock().unwrap();
        if s.files.contains_key(path) {
            return Err(EXISTS);
        }
        s.next += 1;
        let fd = s.next;
        s.fds.insert(fd, path.into());
        s.files.insert(path.into(), Vec::new());
        Ok(fd)
    }
    pub fn file_limit(_: &str) -> Result<usize> {
        Ok(STATE.lock().unwrap().capacity)
    }
    pub fn write_fd(fd: u64, bytes: &[u8]) -> Result<usize> {
        let mut s = STATE.lock().unwrap();
        let path = s.fds.get(&fd).ok_or(BAD_FD)?.clone();
        let fail = s.fail_after;
        let file = s.files.get_mut(&path).unwrap();
        let n = bytes
            .len()
            .min(211)
            .min(fail.unwrap_or(usize::MAX).saturating_sub(file.len()));
        if n == 0 {
            return Err(DISK_FULL);
        }
        file.extend_from_slice(&bytes[..n]);
        Ok(n)
    }
    pub fn close(fd: u64) -> Result<()> {
        STATE
            .lock()
            .unwrap()
            .fds
            .remove(&fd)
            .map(|_| ())
            .ok_or(BAD_FD)
    }
    pub fn unlink(path: &str) -> Result<()> {
        STATE
            .lock()
            .unwrap()
            .files
            .remove(path)
            .map(|_| ())
            .ok_or(NOT_FOUND)
    }
    pub unsafe fn raw_syscall(op: u64, fd: u64, length: u64, _: u64, _: u64) -> i64 {
        let mut s = STATE.lock().unwrap();
        let Some(path) = s.fds.get(&fd).cloned() else {
            return BAD_FD;
        };
        match op {
            FD_TRUNCATE => {
                if s.unsupported_fs {
                    return READ_ONLY;
                }
                s.files.get_mut(&path).unwrap().truncate(length as usize);
                0
            }
            FD_SYNC => {
                assert!(
                    !s.capture,
                    "own capture must close before file finalization on WM exit"
                );
                0
            }
            _ => panic!("unexpected syscall {op}"),
        }
    }
    pub mod memory {
        use super::*;
        pub fn reserve(pages: usize, _: u64) -> Result<u64> {
            let mut s = STATE.lock().unwrap();
            if s.no_memory {
                return Err(NO_MEMORY);
            }
            let layout = std::alloc::Layout::from_size_align(pages * PAGE_SIZE, PAGE_SIZE).unwrap();
            let address = unsafe { std::alloc::alloc_zeroed(layout) } as u64;
            if address == 0 {
                return Err(NO_MEMORY);
            }
            s.pages.insert(address, pages);
            Ok(address)
        }
        pub fn unmap(address: u64, pages: usize) -> Result<()> {
            let mut s = STATE.lock().unwrap();
            assert_eq!(s.pages.remove(&address), Some(pages));
            let layout = std::alloc::Layout::from_size_align(pages * PAGE_SIZE, PAGE_SIZE).unwrap();
            unsafe {
                std::alloc::dealloc(address as *mut u8, layout);
            }
            Ok(())
        }
    }
    pub mod audio {
        use super::*;
        pub struct Capture;
        impl Capture {
            pub fn open(source: u64) -> Result<Self> {
                assert!((1..=3).contains(&source));
                let mut s = STATE.lock().unwrap();
                if let Some(error) = s.open_error {
                    return Err(error);
                }
                if s.capture || s.busy {
                    return Err(BUSY);
                }
                s.capture = true;
                s.starts += 1;
                Ok(Self)
            }
            pub fn read(&self, packet: &mut AudioPacket) -> Result<()> {
                *packet = STATE
                    .lock()
                    .unwrap()
                    .packets
                    .pop_front()
                    .unwrap_or(AudioPacket::EMPTY);
                Ok(())
            }
            pub fn close(self) -> Result<()> {
                let error = STATE.lock().unwrap().stop_error;
                drop(self);
                if error {
                    Err(TIMED_OUT)
                } else {
                    Ok(())
                }
            }
        }
        impl Drop for Capture {
            fn drop(&mut self) {
                let mut s = STATE.lock().unwrap();
                assert!(s.capture);
                s.capture = false;
            }
        }
    }
}
#[path = "../apps/src/bin/minikwm/recorder_view.rs"]
mod recorder_view;

#[test]
fn actual_native_controller_opt_in_pause_resume_failures_cancel_and_drop() {
    use recorder_view::Recorder;
    let labels = |r: &Recorder| {
        let mut lines = Vec::new();
        r.draw(&mut Row(&mut lines));
        lines.join("\n")
    };
    let click = |r: &mut Recorder, index| r.click(30 + index * 112, 132);
    let clean = || {
        let s = os::STATE.lock().unwrap();
        assert!(s.pages.is_empty());
        assert!(s.fds.is_empty());
        assert!(!s.capture);
    };
    let mut r = Recorder::new();
    r.toggle();
    r.tick();
    assert_eq!(os::STATE.lock().unwrap().starts, 0);
    r.click(13, 132);
    assert_eq!(
        os::STATE.lock().unwrap().starts,
        0,
        "panel margin is not Start"
    );
    click(&mut r, 0);
    assert!(r.take_full_repaint());
    assert_eq!(os::STATE.lock().unwrap().pages.len(), 1);
    assert!(labels(&r).contains("REC - SCREEN"));
    for y in 0..recorder::HEIGHT {
        r.sample(
            recorder::WIDTH,
            recorder::HEIGHT,
            0,
            y,
            &[0x123456; recorder::WIDTH],
        );
    }
    r.presented();
    let mut packet = os::AudioPacket::EMPTY;
    packet.source = os::CAPTURE_INTERNAL;
    packet.timestamp_ms = 995;
    packet.frames = 242;
    packet.samples[480..484].copy_from_slice(&[11, 12, 13, 14]);
    os::STATE.lock().unwrap().packets.push_back(packet);
    r.tick();
    click(&mut r, 1);
    assert!(!os::STATE.lock().unwrap().capture);
    assert!(labels(&r).contains("PAUSED"));
    let sizes = os::STATE
        .lock()
        .unwrap()
        .files
        .values()
        .map(Vec::len)
        .sum::<usize>();
    os::STATE.lock().unwrap().now = 11_000;
    r.tick();
    assert_eq!(
        os::STATE
            .lock()
            .unwrap()
            .files
            .values()
            .map(Vec::len)
            .sum::<usize>(),
        sizes
    );
    click(&mut r, 1);
    assert!(os::STATE.lock().unwrap().capture);
    r.presented();
    os::STATE.lock().unwrap().now = 11_500;
    packet.timestamp_ms = 11_500;
    packet.frames = 2;
    packet.samples[..4].copy_from_slice(&[5, 6, 7, 8]);
    os::STATE.lock().unwrap().packets.push_back(packet);
    r.tick();
    assert!(
        labels(&r).contains("0.500s"),
        "pause removed, shared monotonic timeline"
    );
    let saved_path = os::STATE
        .lock()
        .unwrap()
        .fds
        .values()
        .next()
        .unwrap()
        .clone();
    click(&mut r, 2);
    assert!(labels(&r).contains("Saved"));
    if let Some(path) = std::env::var_os("MINIK_RECORDER_HOST_CONTROLLER_OUTPUT") {
        std::fs::write(path, &os::STATE.lock().unwrap().files[&saved_path]).unwrap();
    }
    clean();
    click(&mut r, 0);
    let cancelled_path = os::STATE
        .lock()
        .unwrap()
        .fds
        .values()
        .next()
        .unwrap()
        .clone();
    click(&mut r, 3);
    assert!(labels(&r).contains("Cancelled"));
    assert!(os::STATE.lock().unwrap().files[&cancelled_path].is_empty());
    clean();
    let count = os::STATE.lock().unwrap().files.len();
    os::STATE.lock().unwrap().no_memory = true;
    click(&mut r, 0);
    assert!(labels(&r).contains("ERROR"));
    assert_eq!(os::STATE.lock().unwrap().files.len(), count);
    clean();
    os::STATE.lock().unwrap().no_memory = false;
    os::STATE.lock().unwrap().unsupported_fs = true;
    let starts = os::STATE.lock().unwrap().starts;
    click(&mut r, 0);
    assert!(labels(&r).contains("FSv4/v5"));
    assert_eq!(
        os::STATE.lock().unwrap().starts,
        starts,
        "preflight before capture"
    );
    clean();
    os::STATE.lock().unwrap().unsupported_fs = false;
    click(&mut r, 0);
    click(&mut r, 4);
    assert!(
        !r.visible,
        "Close stops recording, never leaves hidden capture"
    );
    clean();
    r.toggle();
    os::STATE.lock().unwrap().busy = true;
    click(&mut r, 0);
    assert!(labels(&r).contains("ERROR"));
    clean();
    os::STATE.lock().unwrap().busy = false;
    click(&mut r, 0);
    r.presented();
    {
        let mut s = os::STATE.lock().unwrap();
        let length = s.fds.values().next().map(|p| s.files[p].len()).unwrap();
        s.fail_after = Some(length + 80);
    }
    assert!(r.tick());
    assert!(labels(&r).contains("ERROR"));
    clean();
    os::STATE.lock().unwrap().fail_after = None;
    os::STATE.lock().unwrap().capacity = 1000;
    let starts = os::STATE.lock().unwrap().starts;
    click(&mut r, 0);
    assert_eq!(
        os::STATE.lock().unwrap().starts,
        starts,
        "must fit a complete image before capture"
    );
    r.presented();
    r.tick();
    assert!(labels(&r).contains("Capacity"));
    clean();
    os::STATE.lock().unwrap().capacity = 2 * 1024 * 1024;
    click(&mut r, 0);
    drop(r);
    clean();
    let mut r = Recorder::new();
    r.toggle();
    click(&mut r, 0);
    os::STATE.lock().unwrap().stop_error = true;
    click(&mut r, 2);
    assert!(labels(&r).contains("STOP UNCONFIRMED"));
    r.toggle();
    click(&mut r, 4);
    assert!(
        r.visible,
        "a failed DMA stop must not be hidden or labelled Saved"
    );
    clean();
    let mut r = Recorder::new();
    r.toggle();
    r.click(30 + 140, 94);
    os::STATE.lock().unwrap().now = 12_000;
    os::STATE.lock().unwrap().open_error = Some(os::TIMED_OUT);
    click(&mut r, 0);
    assert!(
        labels(&r).contains("STOP UNCONFIRMED"),
        "input timeout cannot be claimed safely inactive"
    );
    clean();
    os::STATE.lock().unwrap().open_error = None;
    let mut r = Recorder::new();
    r.toggle();
    // Silent mode never opens an audio lease.
    r.click(30 + 3 * 140, 94);
    let starts = os::STATE.lock().unwrap().starts;
    click(&mut r, 0);
    assert_eq!(os::STATE.lock().unwrap().starts, starts);
    drop(r);
    clean();
}

fn main() {
    use std::io::Write;
    struct Disk(std::fs::File);
    impl recorder::Sink for Disk {
        fn write(&mut self, b: &[u8]) -> Result<usize, i64> {
            self.0.write(b).map_err(|_| -5)
        }
        fn truncate(&mut self, n: u64) -> Result<(), i64> {
            self.0.set_len(n).map_err(|_| -5)
        }
    }
    let path = std::env::args().nth(1).expect("fixture output path");
    let mut writer =
        recorder::Writer::new(Disk(std::fs::File::create(path).unwrap()), 1_000_000, 3).unwrap();
    let mut frame = vec![0; recorder::FRAME_BYTES];
    for y in 0..recorder::HEIGHT {
        let color = if y < 50 { 0xff0000 } else { 0x0000ff };
        recorder::sample_span(
            &mut frame,
            recorder::WIDTH,
            recorder::HEIGHT,
            0,
            y,
            &[color; recorder::WIDTH],
        );
    }
    for time in [0, 500, 1300] {
        writer.block(1, time, &frame).unwrap();
    }
    for time in [0, 1300] {
        writer.block(2, time, &[1, 0, 2, 0, 3, 0, 4, 0]).unwrap();
        writer
            .block(3, time, &[10, 0, 20, 0, 30, 0, 40, 0])
            .unwrap();
    }
    writer.finish().unwrap();
}
