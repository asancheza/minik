//! Observational attribution only: every frame remains Unknown.
//! Uninstrumented producers, early exits and intermediate paints cannot enable
//! reuse; dirty regions, rendering and wakeups remain the existing WM's decision.
use super::{App, Desktop, Grid};

const _: () = assert!(minik_apps::wm::WINDOWS <= u32::BITS as usize);

#[derive(Clone, Copy)]
pub enum Source {
    Input,
    Pointer,
    Pty,
    Browser,
    AppInput,
    Completion,
    Paint,
}

#[derive(Clone, Copy, Debug)]
pub struct Snapshot {
    pub unknown: bool,
    // Conservative potential changes, not a certificate of exclusive ownership.
    pub windows: u32,
    pub placement: u32,
    pub sources: u16,
}

pub struct Frame {
    state: Snapshot,
    completion: u32,
}
const _: () = assert!(core::mem::size_of::<Frame>() <= 32);

impl Frame {
    pub const fn new() -> Self {
        Self {
            state: Snapshot {
                unknown: true,
                windows: 0,
                placement: 0,
                sources: 0,
            },
            completion: 0,
        }
    }

    pub fn begin(&mut self, completion: u32) {
        let previous = self.completion;
        *self = Self::new();
        self.completion = previous;
        self.completion(completion);
    }

    pub fn completion(&mut self, completion: u32) {
        if self.completion != completion {
            self.note(Source::Completion);
            self.completion = completion;
        }
    }

    pub fn note(&mut self, source: Source) {
        self.state.sources |= 1 << source as u16;
    }

    pub fn window(&mut self, app: App, source: Source) {
        self.note(source);
        self.state.windows |= 1 << app.window_id();
    }

    pub fn pointer(&mut self, desktop: &mut Desktop, dx: i64, dy: i64, buttons: u64) {
        let previous = desktop.windows;
        self.note(Source::Pointer);
        desktop.pointer(dx, dy, buttons);
        for (id, (before, after)) in previous.iter().zip(&desktop.windows).enumerate() {
            if before != after {
                self.state.placement |= 1 << id;
            }
        }
    }

    pub fn terminal(&mut self, grid: &mut Grid, bytes: &[u8], mut reply: impl FnMut(&[u8])) {
        self.window(App::Terminal, Source::Pty);
        for &byte in bytes {
            grid.feed(byte, |bytes| reply(bytes));
        }
    }

    pub fn browser(&mut self, tick: impl FnOnce() -> bool) -> bool {
        self.window(App::Browser, Source::Browser);
        tick()
    }

    // Observation never certifies completeness or consumes pending causes.
    pub fn snapshot(&self) -> Snapshot {
        self.state
    }
}
