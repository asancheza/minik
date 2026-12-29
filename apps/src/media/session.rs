//! One bounded source loader shared by native Video and future Browser adapters.
//! Only immutable input crosses the worker boundary; decoders stay GUI-owned.
use super::{
    native,
    source::{self, Kind, MediaSource, URL_LIMIT},
    Error, Frame, Player, State, Stats,
};
use core::{
    cell::UnsafeCell,
    fmt,
    ptr::NonNull,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};
use minik_user::{self as os, buffer::Buffer};

const LOAD_BUDGET_MS: u64 = 30_000;

#[derive(Debug)]
pub enum Failure {
    Source(source::Error),
    Load(native::LoadError),
    Media(Error),
    System(i64),
    YouTubeUnavailable,
    ModernDisabled,
}
impl fmt::Display for Failure {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Source(error) => write!(out, "{error}"),
            Self::Load(error) => write!(out, "{error}"),
            Self::Media(Error::System(error)) => {
                write!(out, "media {} ({error})", os::error_message(*error))
            }
            Self::Media(error) => write!(out, "media {error}"),
            Self::System(error) => write!(out, "{} ({error})", os::error_message(*error)),
            Self::YouTubeUnavailable => {
                out.write_str("YouTube todavia no disponible; no playable YouTube source")
            }
            Self::ModernDisabled => {
                out.write_str("WebM VP9/Opus requires the opt-in modern-media build; not streaming")
            }
        }
    }
}

pub enum Backend {
    Mpeg(Player),
    #[cfg(feature = "modern-media")]
    Modern(crate::media_modern::native::Player),
}
impl Backend {
    fn open(input: native::Loaded) -> Result<Self, Failure> {
        if input.bytes().starts_with(b"\x1a\x45\xdf\xa3") {
            #[cfg(feature = "modern-media")]
            {
                let decoder = crate::media_modern::Decoder::open_bytes(input.bytes())
                    .map_err(Failure::Media)?;
                drop(input);
                let mut player = crate::media_modern::native::Player::from_decoder(decoder)
                    .map_err(Failure::Media)?;
                player.enable_audio().map_err(Failure::Media)?;
                return Ok(Self::Modern(player));
            }
            #[cfg(not(feature = "modern-media"))]
            return Err(Failure::ModernDisabled);
        }
        let mut player = Player::open_bytes(input.bytes()).map_err(Failure::Media)?;
        drop(input);
        if let Err(error) = player.enable_audio() {
            os::eprintln!("video: audio unavailable: {error:?}; video-only playback");
        }
        Ok(Self::Mpeg(player))
    }
    pub fn state(&self) -> State {
        match self {
            Self::Mpeg(p) => p.state(),
            #[cfg(feature = "modern-media")]
            Self::Modern(p) => p.state(),
        }
    }
    pub fn dimensions(&self) -> (u32, u32) {
        match self {
            Self::Mpeg(p) => p.dimensions(),
            #[cfg(feature = "modern-media")]
            Self::Modern(p) => {
                let i = p.info();
                (i.width, i.height)
            }
        }
    }
    pub fn current_time_ms(&self) -> u64 {
        match self {
            Self::Mpeg(p) => p.current_time_ms(),
            #[cfg(feature = "modern-media")]
            Self::Modern(p) => p.position_ms(),
        }
    }
    pub fn duration_ms(&self) -> u64 {
        match self {
            Self::Mpeg(p) => p.duration_ms(),
            #[cfg(feature = "modern-media")]
            Self::Modern(p) => p.info().duration_ns / 1_000_000,
        }
    }
    pub fn frame(&self) -> Option<Frame<'_>> {
        match self {
            Self::Mpeg(p) => p.frame(),
            #[cfg(feature = "modern-media")]
            Self::Modern(p) => p.frame(),
        }
    }
    pub fn play(&mut self, now: u64) -> Result<(), Error> {
        match self {
            Self::Mpeg(p) => p.play(now),
            #[cfg(feature = "modern-media")]
            Self::Modern(p) => p.play(now),
        }
    }
    pub fn pause(&mut self, now: u64) -> Result<(), Error> {
        match self {
            Self::Mpeg(p) => p.pause(now),
            #[cfg(feature = "modern-media")]
            Self::Modern(p) => p.pause(now),
        }
    }
    pub fn tick(&mut self, now: u64) -> Result<bool, Error> {
        match self {
            Self::Mpeg(p) => p.tick(now),
            #[cfg(feature = "modern-media")]
            Self::Modern(p) => p.tick(now),
        }
    }
    pub fn seek_ms(&mut self, position: u64, now: u64) -> Result<(), Error> {
        match self {
            Self::Mpeg(p) => p.seek_ms(position, now),
            #[cfg(feature = "modern-media")]
            Self::Modern(_) => Err(Error::Seek),
        }
    }
    pub fn can_seek(&self) -> bool {
        matches!(self, Self::Mpeg(_))
    }
    pub fn stats(&self) -> Option<Stats> {
        match self {
            Self::Mpeg(p) => Some(p.stats()),
            #[cfg(feature = "modern-media")]
            Self::Modern(_) => None,
        }
    }
    #[cfg(feature = "modern-media")]
    pub fn selection_stats(&self) -> Option<crate::media_modern::SelectionStats> {
        match self {
            Self::Modern(player) => Some(player.selection_stats()),
            Self::Mpeg(_) => None,
        }
    }
    pub fn codec(&self) -> &'static str {
        match self {
            Self::Mpeg(_) => "MPEG-1",
            #[cfg(feature = "modern-media")]
            Self::Modern(_) => "WebM VP9/Opus (complete file)",
        }
    }
    pub fn audio_label(&self) -> &'static str {
        match self {
            Self::Mpeg(p) if p.audio_supported() => "MP2 audio",
            Self::Mpeg(p) if p.audio_present() => "video only; audio unavailable",
            Self::Mpeg(_) => "video only; no audio track",
            #[cfg(feature = "modern-media")]
            Self::Modern(_) => "Opus audio",
        }
    }
    pub fn audio_supported(&self) -> bool {
        match self {
            Self::Mpeg(p) => p.audio_supported(),
            #[cfg(feature = "modern-media")]
            Self::Modern(_) => true,
        }
    }
    pub fn audio_status(&self) -> Result<os::AudioStatus, Error> {
        match self {
            Self::Mpeg(p) => p.audio_status(),
            #[cfg(feature = "modern-media")]
            Self::Modern(p) => p.status(),
        }
    }
}

struct Request {
    value: Buffer<URL_LIMIT>,
    kind: Kind,
}
impl Request {
    fn new(source: MediaSource<'_>) -> Result<Self, Failure> {
        use core::fmt::Write;
        let mut value = Buffer::default();
        value
            .write_str(source.value())
            .map_err(|_| Failure::Source(source::Error::Limit))?;
        Ok(Self {
            value,
            kind: source.kind(),
        })
    }
}
struct Job {
    references: AtomicUsize,
    done: AtomicBool,
    control: os::request::Control,
    request: Request,
    result: UnsafeCell<Option<Result<native::Loaded, Failure>>>,
}
struct Shared(NonNull<Job>);
impl Shared {
    fn new(request: Request) -> Result<Self, Failure> {
        let pages = core::mem::size_of::<Job>().div_ceil(os::PAGE_SIZE);
        let address =
            os::memory::reserve(pages, os::VM_READ | os::VM_WRITE).map_err(Failure::System)?;
        let pointer = NonNull::new(address as *mut Job).ok_or(Failure::System(os::NO_MEMORY))?;
        unsafe {
            pointer.as_ptr().write(Job {
                references: AtomicUsize::new(1),
                done: AtomicBool::new(false),
                control: os::request::Control::new(),
                request,
                result: UnsafeCell::new(None),
            });
        }
        Ok(Self(pointer))
    }
    fn job(&self) -> &Job {
        unsafe { self.0.as_ref() }
    }
    fn worker_reference(&self) -> usize {
        self.job().references.fetch_add(1, Ordering::Relaxed);
        self.0.as_ptr() as usize
    }
    fn take(&self) -> Option<Result<native::Loaded, Failure>> {
        assert!(self.job().done.load(Ordering::Acquire));
        unsafe { (*self.job().result.get()).take() }
    }
}
impl Drop for Shared {
    fn drop(&mut self) {
        if self.job().references.fetch_sub(1, Ordering::AcqRel) == 1 {
            unsafe {
                core::ptr::drop_in_place(self.0.as_ptr());
            }
            let pages = core::mem::size_of::<Job>().div_ceil(os::PAGE_SIZE);
            if let Err(error) = os::memory::unmap(self.0.as_ptr() as u64, pages) {
                os::eprintln!("media: job unmap failed {error}");
            }
        }
    }
}
extern "C" fn run(argument: usize) -> i64 {
    let shared = Shared(NonNull::new(argument as *mut Job).expect("worker reference"));
    let job = shared.job();
    let result = (|| {
        if job.control.cancelled() {
            return Err(Failure::System(os::UNAVAILABLE));
        }
        match job.request.kind {
            Kind::TrustedFile => {
                native::load(native::Source::TrustedFile(job.request.value.text()))
                    .map_err(Failure::Load)
            }
            Kind::Https => {
                let _scope = job.control.enter(LOAD_BUDGET_MS).map_err(Failure::System)?;
                native::load(native::Source::Https(job.request.value.text())).map_err(Failure::Load)
            }
            Kind::YouTube => Err(Failure::YouTubeUnavailable),
        }
    })();
    unsafe {
        (*job.result.get()) = Some(result);
    }
    // The GUI may acquire the immutable input, but never a decoder or TLS context.
    job.done.store(true, Ordering::Release);
    os::display::notify();
    0
}

pub struct Session {
    player: Option<Backend>,
    job: Option<Shared>,
    pending: Option<Request>,
    requested: bool,
}
impl Session {
    pub fn new() -> Self {
        Self {
            player: None,
            job: None,
            pending: None,
            requested: false,
        }
    }
    pub fn player(&self) -> Option<&Backend> {
        self.player.as_ref()
    }
    pub fn player_mut(&mut self) -> Option<&mut Backend> {
        self.player.as_mut()
    }
    pub fn loading(&self) -> bool {
        self.requested
    }
    pub fn stage(&self) -> &'static str {
        if self.pending.is_some() && self.job.is_some() {
            return "CANCELLING PREVIOUS REQUEST";
        }
        self.job.as_ref().map_or("QUEUED", |j| {
            if j.job().request.kind == Kind::TrustedFile {
                "LOCAL FILE"
            } else {
                j.job().control.stage()
            }
        })
    }
    pub fn open(&mut self, source: MediaSource<'_>) -> Result<(), Failure> {
        self.cancel();
        if source.kind() == Kind::YouTube {
            return Err(Failure::YouTubeUnavailable);
        }
        self.pending = Some(Request::new(source)?);
        self.requested = true;
        self.start()
    }
    fn start(&mut self) -> Result<(), Failure> {
        if self.job.is_some() {
            return Ok(());
        }
        let Some(request) = self.pending.take() else {
            return Ok(());
        };
        let result = (|| {
            let shared = Shared::new(request)?;
            let argument = shared.worker_reference();
            match os::thread::Thread::spawn(run, argument) {
                Ok(thread) => {
                    let detached =
                        unsafe { os::raw_syscall(os::THREAD_DETACH, thread.id(), 0, 0, 0) };
                    if detached < 0 {
                        shared.job().control.cancel();
                        os::eprintln!("media: worker detach failed {detached}");
                        if let Err(error) = thread.join() {
                            os::eprintln!("media: worker reap failed {error}");
                        }
                        return Err(Failure::System(detached));
                    }
                    self.job = Some(shared);
                    Ok(())
                }
                Err(error) => {
                    drop(Shared(
                        NonNull::new(argument as *mut Job).expect("worker reference"),
                    ));
                    Err(Failure::System(error))
                }
            }
        })();
        if result.is_err() {
            self.requested = false;
        }
        result
    }
    /// Returns true only for a new, accepted decoded session, never a retired result.
    pub fn poll(&mut self) -> Result<bool, Failure> {
        let Some(job) = self.job.as_ref() else {
            return Ok(false);
        };
        if !job.job().done.load(Ordering::Acquire) {
            return Ok(false);
        }
        let result = job.take().expect("completed media result");
        self.job = None;
        if self.pending.is_some() {
            drop(result);
            self.start()?;
            return Ok(false);
        }
        if !self.requested {
            return Ok(false);
        }
        self.requested = false;
        self.player = Some(Backend::open(result?)?);
        Ok(true)
    }
    pub fn cancel(&mut self) {
        self.player = None;
        self.pending = None;
        self.requested = false;
        if let Some(job) = &self.job {
            job.job().control.cancel();
        }
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.cancel();
    }
}
