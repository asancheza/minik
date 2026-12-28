//! One-player, asynchronous host bridge. The host must copy/authorize source URLs
//! before dispatch and report actual backend state; no decoding occurs here.
use super::{Span, NONE};

pub const ACTIONS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MediaActionKind {
    Load,
    Play,
    Pause,
    Seek,
    Volume,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MediaAction {
    pub generation: u32,
    pub node: u16,
    pub kind: MediaActionKind,
    pub source: Span,
    pub time_ms: u32,
    pub volume_milli: u16,
    pub muted: bool,
}
impl MediaAction {
    pub const EMPTY: Self = Self {
        generation: 0,
        node: NONE,
        kind: MediaActionKind::Pause,
        source: Span { start: 0, len: 0 },
        time_ms: 0,
        volume_milli: 1000,
        muted: false,
    };
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MediaEvent {
    LoadedMetadata,
    Play,
    Pause,
    TimeUpdate,
    Ended,
    Error,
}
impl MediaEvent {
    pub fn name(self) -> &'static str {
        match self {
            Self::LoadedMetadata => "loadedmetadata",
            Self::Play => "play",
            Self::Pause => "pause",
            Self::TimeUpdate => "timeupdate",
            Self::Ended => "ended",
            Self::Error => "error",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MediaSnapshot {
    pub generation: u32,
    pub node: u16,
    pub current_time_ms: u32,
    /// Zero means duration is not known yet.
    pub duration_ms: u32,
    pub volume_milli: u16,
    pub muted: bool,
    pub paused: bool,
    pub ended: bool,
    pub ready_state: u8,
    /// HTML media error codes 1..4; zero means no error.
    pub error: u8,
}
impl MediaSnapshot {
    pub const EMPTY: Self = Self {
        generation: 0,
        node: NONE,
        current_time_ms: 0,
        duration_ms: 0,
        volume_milli: 1000,
        muted: false,
        paused: true,
        ended: false,
        ready_state: 0,
        error: 0,
    };
}
