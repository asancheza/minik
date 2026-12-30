//! One shared app/widget session; exclusive cancellable worker owns all network/disk I/O.
use crate::{
    desktop::Text as Ascii,
    messages::Text,
    office_storage,
    weather::{self, City, Forecast, Model, Settings, Ticket},
    weather_view::{Action, WidgetInput},
};
use core::{
    cell::UnsafeCell,
    fmt::{self, Write},
    ptr::NonNull,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};
use minik_user::{self as os, buffer::Buffer};

const PREFS: &str = "/data/weather.json";
const FILE_BYTES: usize = weather::MAX_BODY + 64;

#[derive(Debug)]
enum Failure {
    System(i64),
    Http(os::http::Error),
    Data(weather::Error),
}
impl From<i64> for Failure {
    fn from(e: i64) -> Self {
        Self::System(e)
    }
}
impl From<weather::Error> for Failure {
    fn from(e: weather::Error) -> Self {
        Self::Data(e)
    }
}
impl From<os::http::Error> for Failure {
    fn from(e: os::http::Error) -> Self {
        Self::Http(e)
    }
}
impl fmt::Display for Failure {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::System(e) => write!(out, "{} ({e})", os::error_message(*e)),
            Self::Http(e) => write!(out, "{e}"),
            Self::Data(e) => write!(out, "{e}"),
        }
    }
}
#[derive(Clone, Copy)]
enum Command {
    Load,
    Save(Settings, Option<u64>),
    Search(Text<80>),
    Forecast(Ticket, City),
    Cache(City),
}
enum Data {
    Loaded(Option<(Settings, u64)>),
    Saved(Option<u64>, Option<(i64, bool)>),
    Search([City; weather::RESULTS], usize),
    Forecast(Ticket, Forecast, Option<i64>),
    Cache(u32, Option<Forecast>),
}
struct Job {
    references: AtomicUsize,
    done: AtomicBool,
    control: os::request::Control,
    command: Command,
    result: UnsafeCell<Option<Result<Data, Failure>>>,
}
struct Shared(NonNull<Job>);
impl Shared {
    fn job(&self) -> &Job {
        unsafe { self.0.as_ref() }
    }
    fn new(command: Command) -> os::Result<Self> {
        let pages = core::mem::size_of::<Job>().div_ceil(os::PAGE_SIZE);
        os::memory::admit(pages.checked_add(8).ok_or(os::INVALID)?)?;
        let address = os::memory::reserve(
            pages,
            os::VM_READ | os::VM_WRITE,
        )?;
        let pointer = NonNull::new(address as *mut Job).expect("mapping");
        unsafe {
            pointer.as_ptr().write(Job {
                references: AtomicUsize::new(1),
                done: AtomicBool::new(false),
                control: os::request::Control::new(),
                command,
                result: UnsafeCell::new(None),
            });
        }
        Ok(Self(pointer))
    }
    fn worker_reference(&self) -> usize {
        self.job().references.fetch_add(1, Ordering::Relaxed);
        self.0.as_ptr() as usize
    }
}
impl Drop for Shared {
    fn drop(&mut self) {
        if self.job().references.fetch_sub(1, Ordering::AcqRel) == 1 {
            unsafe {
                core::ptr::drop_in_place(self.0.as_ptr());
            }
            if let Err(e) = os::memory::unmap(
                self.0.as_ptr() as u64,
                core::mem::size_of::<Job>().div_ceil(os::PAGE_SIZE),
            ) {
                os::eprintln!("weather: job unmap {e}");
            }
        }
    }
}
struct Mapping {
    pointer: *mut u8,
    pages: usize,
}
impl Mapping {
    fn new(bytes: usize) -> os::Result<Self> {
        let pages = bytes.div_ceil(os::PAGE_SIZE);
        os::memory::admit(pages.checked_add(8).ok_or(os::INVALID)?)?;
        Ok(Self {
            pointer: os::memory::reserve(pages, os::VM_READ | os::VM_WRITE)? as *mut u8,
            pages,
        })
    }
    fn bytes(&mut self) -> &mut [u8] {
        unsafe { core::slice::from_raw_parts_mut(self.pointer, self.pages * os::PAGE_SIZE) }
    }
}
impl Drop for Mapping {
    fn drop(&mut self) {
        if let Err(e) = os::memory::unmap(self.pointer as u64, self.pages) {
            os::eprintln!("weather: scratch unmap {e}");
        }
    }
}
fn path(city: City) -> Ascii<80> {
    let mut out = Ascii::default();
    write!(out, "/data/weather-{}.cache", city.id).expect("bounded");
    out
}
fn cache(city: City) -> Result<Option<Forecast>, Failure> {
    let mut memory = Mapping::new(FILE_BYTES)?;
    let bytes = memory.bytes();
    let n = match office_storage::read(path(city).as_str(), bytes) {
        Ok(n) => n,
        Err(os::NOT_FOUND) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let text = core::str::from_utf8(&bytes[..n]).map_err(|_| weather::Error::Invalid)?;
    let (date, json) = text.split_once('\n').ok_or(weather::Error::Invalid)?;
    let received = date.parse().map_err(|_| weather::Error::Invalid)?;
    Ok(Some(weather::parse_forecast(json, received)?))
}
fn store_cache(city: City, received: u64, json: &str) -> Result<(), i64> {
    let mut output = Mapping::new(FILE_BYTES)?;
    let mut scratch = Mapping::new(FILE_BYTES)?;
    let mut writer = Bytes {
        bytes: output.bytes(),
        used: 0,
    };
    write!(writer, "{received}\n{json}").map_err(|_| os::TOO_LARGE)?;
    let path = path(city);
    let mut expected = match office_storage::read(path.as_str(), scratch.bytes()) {
        Ok(n) => Some(office_storage::fingerprint(&scratch.bytes()[..n])),
        Err(os::NOT_FOUND) => None,
        Err(e) => return Err(e),
    };
    office_storage::save(
        path.as_str(),
        &writer.bytes[..writer.used],
        &mut expected,
        scratch.bytes(),
        city.id,
    )
    .map_err(|e| e.code)
}
struct Bytes<'a> {
    bytes: &'a mut [u8],
    used: usize,
}
impl Write for Bytes<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let end = self.used.checked_add(s.len()).ok_or(fmt::Error)?;
        self.bytes
            .get_mut(self.used..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(s.as_bytes());
        self.used = end;
        Ok(())
    }
}
fn perform(job: &Job) -> Result<Data, Failure> {
    match job.command {
        Command::Load => {
            let mut storage = Mapping::new(4096)?;
            match office_storage::read(PREFS, storage.bytes()) {
                Ok(n) => {
                    let settings = Settings::parse(
                        core::str::from_utf8(&storage.bytes()[..n])
                            .map_err(|_| weather::Error::Invalid)?,
                    )?;
                    Ok(Data::Loaded(Some((
                        settings,
                        office_storage::fingerprint(&storage.bytes()[..n]),
                    ))))
                }
                Err(os::NOT_FOUND) => Ok(Data::Loaded(None)),
                Err(e) => Err(e.into()),
            }
        }
        Command::Save(settings, mut expected) => {
            let mut output = Mapping::new(4096)?;
            let mut scratch = Mapping::new(4096)?;
            let mut writer = Bytes {
                bytes: output.bytes(),
                used: 0,
            };
            settings.write(&mut writer)?;
            let failure = office_storage::save(
                PREFS,
                &writer.bytes[..writer.used],
                &mut expected,
                scratch.bytes(),
                0x5758,
            )
            .err()
            .map(|e| (e.code, e.committed));
            Ok(Data::Saved(expected, failure))
        }
        Command::Cache(city) => Ok(Data::Cache(city.id, cache(city)?)),
        Command::Search(_) | Command::Forecast(_, _) => {
            let _scope = job.control.enter(25_000)?;
            os::request::check()?;
            let mut url = Buffer::<768>::default();
            match &job.command {
                Command::Search(query) => weather::search_url(query.as_str(), &mut url)?,
                Command::Forecast(_, city) => weather::forecast_url(city, &mut url)?,
                _ => unreachable!(),
            }
            let mut memory = Mapping::new(os::http::HEADER_LIMIT + weather::MAX_BODY)?;
            let (headers, body) = memory.bytes().split_at_mut(os::http::HEADER_LIMIT);
            // These borrows never escape this worker. Drop Client before reclaiming its mapping.
            let headers =
                unsafe { core::slice::from_raw_parts_mut(headers.as_mut_ptr(), headers.len()) };
            let body = unsafe { core::slice::from_raw_parts_mut(body.as_mut_ptr(), body.len()) };
            let mut client = os::http::Client::with_bounded_buffers(headers, body)?;
            let response = client.request(
                url.text(),
                &os::http::Request {
                    method: os::http::Method::Get,
                    bearer: None,
                    content_type: None,
                    body: &[],
                    prefer_text: false,
                },
            )?;
            if response.status != 200 {
                return Err(os::http::Error::Status(response.status).into());
            }
            os::request::check()?;
            let json =
                core::str::from_utf8(response.body()).map_err(|_| weather::Error::Invalid)?;
            match job.command {
                Command::Search(_) => {
                    let (cities, count) = weather::parse_search(json)?;
                    os::request::check()?;
                    Ok(Data::Search(cities, count))
                }
                Command::Forecast(ticket, city) => {
                    let received = os::unix_time()?;
                    let forecast = weather::parse_forecast(json, received)?;
                    os::request::check()?;
                    // Persistence is off the WM thread too. Failed cache writes are visible.
                    let save_error = store_cache(city, received, json).err();
                    Ok(Data::Forecast(ticket, forecast, save_error))
                }
                _ => unreachable!(),
            }
        }
    }
}
extern "C" fn run(argument: usize) -> i64 {
    let shared = Shared(NonNull::new(argument as *mut Job).expect("worker reference"));
    let result = perform(shared.job());
    unsafe {
        *shared.job().result.get() = Some(result);
    }
    shared.job().done.store(true, Ordering::Release);
    os::display::notify();
    0
}
pub struct Session {
    pub model: Model,
    pub widget_input: WidgetInput,
    job: Option<Shared>,
    pending: Option<Command>,
    pub initialized: bool,
    dirty: bool,
    expected: Option<u64>,
    last_request: u64,
    cache_city: u32,
    abandoned: bool,
    persist_allowed: bool,
    reap: Option<os::thread::Thread>,
    clock: Option<(u64, u64)>,
}
impl Session {
    pub fn new() -> Self {
        Self {
            model: Model::default(),
            widget_input: WidgetInput::default(),
            job: None,
            pending: Some(Command::Load),
            initialized: false,
            dirty: false,
            expected: None,
            last_request: 0,
            cache_city: 0,
            abandoned: false,
            persist_allowed: true,
            reap: None,
            clock: None,
        }
    }
    pub fn save(&mut self) {
        self.dirty = true;
        self.model.unsaved = true;
    }
    fn message(&mut self, text: &str) {
        self.model.notice.set(text).expect("bounded notice");
    }
    fn failure(&mut self, e: &Failure) {
        let mut text = Buffer::<160>::default();
        if write!(text, "{e}").is_err() {
            text.clear();
            text.write_str("Weather operation failed; see serial log")
                .expect("label");
        }
        self.model.error.set(text.text()).expect("bounded error");
        os::eprintln!("weather: {e}");
    }
    pub fn cancel(&mut self) {
        self.cancel_worker();
        self.model.cancel();
    }
    fn cancel_worker(&mut self) {
        if let Some(job) = &self.job {
            if matches!(
                job.job().command,
                Command::Search(_) | Command::Forecast(_, _)
            ) {
                job.job().control.cancel();
                self.abandoned = true;
            }
        }
        if matches!(
            self.pending,
            Some(Command::Search(_) | Command::Forecast(_, _))
        ) {
            self.pending = None;
        }
    }
    pub fn close(&mut self, widget_active: bool) {
        self.model.editing = false;
        if !widget_active {
            self.cancel();
        }
    }
    pub fn can_quit(&mut self) -> bool {
        if self.widget_input.dragging() {
            self.save();
            self.widget_input.cancel();
        }
        let saving = self.dirty
            || self
                .job
                .as_ref()
                .is_some_and(|job| matches!(job.job().command, Command::Save(_, _)));
        if saving {
            self.message(
                "Saving preferences. Esc cancels a network request; retry exit after saving.",
            );
        }
        !saving
    }
    pub fn action(&mut self, action: Action, workspace: u8) {
        if !self.initialized {
            return;
        }
        let effects = crate::weather_view::action(&mut self.model, action, workspace);
        self.apply(effects);
    }
    pub fn key(&mut self, code: u16, bytes: &[u8], workspace: u8) {
        if !self.initialized {
            return;
        }
        let ready = self.model.now >= self.last_request;
        let effects = crate::weather_view::key(&mut self.model, code, bytes, workspace, ready);
        self.apply(effects);
    }
    fn apply(&mut self, effects: crate::weather_view::Effects) {
        if effects.cancel {
            self.cancel_worker();
        }
        if effects.persist {
            self.save();
        }
        if effects.reload_cache {
            self.cache_city = 0;
        }
        if let Some(query) = effects.search {
            self.pending = Some(Command::Search(query));
        }
    }
    fn start(&mut self, command: Command) -> os::Result<()> {
        let shared = Shared::new(command)?;
        let argument = shared.worker_reference();
        match os::thread::Thread::spawn(run, argument) {
            Ok(thread) => {
                // Thread::detach transfers the task handle without waiting for network work.
                let result = unsafe { os::raw_syscall(os::THREAD_DETACH, thread.id(), 0, 0, 0) };
                if result < 0 {
                    shared.job().control.cancel();
                    os::eprintln!("weather: detach failed {result}");
                    // Retain the job and task ownership; the completed task is reaped below.
                    self.job = Some(shared);
                    self.reap = Some(thread);
                    return Ok(());
                }
                self.job = Some(shared);
                Ok(())
            }
            Err(e) => {
                drop(Shared(
                    NonNull::new(argument as *mut Job).expect("worker reference"),
                ));
                Err(e)
            }
        }
    }
    pub fn service(&mut self, now: u64, active: bool, width: i32, height: i32) -> bool {
        self.model.now = now;
        if let Some((utc, started)) = self.clock {
            self.model.utc = Some(utc.saturating_add(now.saturating_sub(started) / 1000));
        }
        let mut changed = false;
        if self
            .job
            .as_ref()
            .is_some_and(|j| j.job().done.load(Ordering::Acquire))
        {
            let shared = self.job.take().expect("completed");
            if let Some(thread) = self.reap.take() {
                if let Err(e) = thread.join() {
                    self.failure(&Failure::System(e));
                }
            }
            let command = shared.job().command;
            let result = unsafe {
                (*shared.job().result.get())
                    .take()
                    .expect("published result")
            };
            let abandoned = core::mem::replace(&mut self.abandoned, false);
            if !abandoned {
                match result {
                    Ok(Data::Loaded(loaded)) => {
                        if let Some((settings, hash)) = loaded {
                            self.model.settings = settings;
                            self.expected = Some(hash);
                        }
                        self.model.settings.clamp_widget(width, height);
                        self.initialized = true;
                    }
                    Ok(Data::Saved(hash, error)) => {
                        self.expected = hash;
                        if let Some((code, committed)) = error {
                            self.model.unsaved = true;
                            self.message(if committed {
                                "Settings renamed; final flush failed. S retries."
                            } else {
                                "Settings NOT saved. S retries; see error."
                            });
                            self.failure(&Failure::System(code));
                        } else {
                            self.model.unsaved = self.dirty;
                            self.message("Settings saved");
                        }
                    }
                    Ok(Data::Search(cities, count)) => {
                        self.model.results = cities;
                        self.model.result_count = count;
                        self.model.searching = false;
                        self.message(if count == 0 {
                            "No cities found. Try a city and country."
                        } else {
                            "Select result / 1-5 to save. Esc returns to saved cities."
                        });
                    }
                    Ok(Data::Forecast(ticket, forecast, save_error)) => {
                        self.model.complete(ticket, Ok(forecast));
                        self.model.cache_write_failed = save_error.is_some();
                        if let Some(code) = save_error {
                            os::eprintln!("weather: cache save failed {code}");
                            self.message("Weather loaded; disk cache NOT saved (see serial log)");
                        }
                    }
                    Ok(Data::Cache(city, forecast)) => {
                        if let Some(f) = forecast {
                            self.model.restore_cache(city, f);
                        }
                    }
                    Err(e) => {
                        if matches!(command, Command::Load) {
                            self.initialized = true;
                            self.persist_allowed = false;
                            self.message(
                                "Settings unreadable; preserving file. Restart after repair.",
                            );
                        }
                        if let Command::Forecast(ticket, _) = command {
                            self.model
                                .complete(ticket, Err("Weather request failed; see error"));
                        }
                        self.model.searching = false;
                        self.failure(&e);
                    }
                }
            }
            changed = true;
        }
        if self.job.is_none() {
            let command = if let Some(command) = self.pending.take() {
                Some(command)
            } else if self.dirty && self.initialized {
                self.dirty = false;
                if self.persist_allowed {
                    Some(Command::Save(self.model.settings, self.expected))
                } else {
                    self.message("Settings file invalid; not overwritten.");
                    None
                }
            } else if active && self.initialized && !self.model.searching {
                if let Some(city) = self.model.city().copied() {
                    if self.cache_city != city.id {
                        self.cache_city = city.id;
                        if self.model.forecast().is_none() {
                            Some(Command::Cache(city))
                        } else {
                            None
                        }
                    } else if now >= self.last_request {
                        self.model
                            .begin()
                            .map(|ticket| Command::Forecast(ticket, city))
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(command) = command {
                if matches!(command, Command::Search(_) | Command::Forecast(_, _)) {
                    self.last_request = now.saturating_add(2000);
                    match os::unix_time() {
                        Ok(utc) => {
                            self.model.utc = Some(utc);
                            self.clock = Some((utc, now));
                        }
                        Err(e) => {
                            self.model.utc = None;
                            self.clock = None;
                            os::eprintln!("weather: RTC unavailable {e}");
                        }
                    }
                }
                if let Err(e) = self.start(command) {
                    if let Command::Forecast(ticket, _) = command {
                        self.model
                            .complete(ticket, Err("Cannot start Weather worker"));
                    }
                    if matches!(command, Command::Load) {
                        self.initialized = true;
                        self.persist_allowed = false;
                    }
                    self.model.searching = false;
                    self.failure(&Failure::System(e));
                }
                changed = true;
            }
        }
        changed
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        if let Some(job) = &self.job {
            job.job().control.cancel();
        }
    }
}
