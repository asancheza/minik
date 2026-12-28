//! Exclusive page ownership moves to one detached task for every operation
//! that can fetch resources. The WM never reads a page while that task owns it.
use super::{NativeModel, Page, Rect, Row, URL};
use core::{
    cell::UnsafeCell,
    fmt::Write,
    ptr::NonNull,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};
use minik_user::{self as os, buffer::Buffer};

const LOAD_BUDGET_MS: u64 = 30_000;

enum Command {
    Url(Buffer<URL>),
    Key(u64, [u8; 8], usize),
    Click(i32, i32, Rect),
    Viewport(Rect),
    Tick(u64),
}

struct Job {
    references: AtomicUsize,
    done: AtomicBool,
    control: os::request::Control,
    page: UnsafeCell<Option<NativeModel<Page>>>,
    command: UnsafeCell<Option<Command>>,
}

struct Shared(NonNull<Job>);
impl Shared {
    fn new(page: NativeModel<Page>, command: Command) -> Result<Self, (i64, NativeModel<Page>)> {
        let pages = core::mem::size_of::<Job>().div_ceil(os::PAGE_SIZE);
        let address = match os::memory::reserve(pages, os::VM_READ | os::VM_WRITE) {
            Ok(address) => address,
            Err(error) => return Err((error, page)),
        };
        let pointer = NonNull::new(address as *mut Job).expect("reserved mapping");
        unsafe { pointer.as_ptr().write(Job {
            references: AtomicUsize::new(1),
            done: AtomicBool::new(false),
            control: os::request::Control::new(),
            page: UnsafeCell::new(Some(page)),
            command: UnsafeCell::new(Some(command)),
        }) };
        Ok(Self(pointer))
    }
    fn job(&self) -> &Job {
        unsafe { self.0.as_ref() }
    }
    fn worker_reference(&self) -> usize {
        self.job().references.fetch_add(1, Ordering::Relaxed);
        self.0.as_ptr() as usize
    }
    fn take_page(&self) -> Option<NativeModel<Page>> {
        assert!(self.job().done.load(Ordering::Acquire));
        // Release/acquire publishes the exclusively worker-owned page.
        unsafe { (*self.job().page.get()).take() }
    }
}
impl Drop for Shared {
    fn drop(&mut self) {
        if self.job().references.fetch_sub(1, Ordering::AcqRel) == 1 {
            // Both the GUI owner and detached task have relinquished all borrows.
            drop(NativeModel { pointer: self.0 });
        }
    }
}

extern "C" fn run(argument: usize) -> i64 {
    let shared = Shared(NonNull::new(argument as *mut Job).expect("worker reference"));
    let job = shared.job();
    let command = unsafe { (*job.command.get()).take().expect("worker command") };
    let page = unsafe { (*job.page.get()).as_mut().expect("exclusive page") };
    let mut previous = Buffer::<URL>::default();
    previous.write_str(page.current.text()).expect("same URL bound");
    let previous_depth = page.depth;
    match job.control.enter(LOAD_BUDGET_MS) {
        Ok(scope) => {
            match command {
                Command::Url(url) => {
                    let result = page.navigate(url.text());
                    page.report(result);
                }
                Command::Key(code, bytes, length) => {
                    page.key(code, &bytes[..length]);
                }
                Command::Click(x, y, rect) => {
                    page.click(x, y, rect);
                }
                Command::Viewport(rect) => page.viewport(rect),
                Command::Tick(now) => {
                    page.tick(now);
                }
            }
            drop(scope);
            if job.control.cancelled() {
                // Single-arena storage cannot retain the old paint tree.
                // Discard all effects of an abandoned load, including timers.
                page.vm.reset();
                page.images.reset();
                page.fonts.get_mut().reset();
                let _ = page.engine.parse_markup(b"", true, os::html::entity);
                page.code = 0;
                page.links = 0;
                page.selected = 0;
                page.scroll = 0;
                page.depth = previous_depth;
                page.current.clear();
                page.current.write_str(previous.text()).expect("same bound");
                page.address.clear();
                page.address.write_str(previous.text()).expect("same bound");
                page.editing = false;
                page.status.clear();
                page.status
                    .write_str("CANCELLED: VIEW CLEARED; PREVIOUS URL/HISTORY RETAINED")
                    .expect("label");
                os::println!("browser: cancelled worker retired");
            }
        }
        Err(error) => {
            page.status.clear();
            write!(
                page.status,
                "ERROR: LOADER START: {} ({})",
                os::error_message(error),
                error
            )
            .expect("bounded error");
            os::eprintln!("browser: loader start {}", error);
        }
    }
    // No access to page or its backing mappings after this publication.
    job.done.store(true, Ordering::Release);
    0
}

pub struct Browser {
    page: Option<NativeModel<Page>>,
    job: Option<Shared>,
    pending: Option<Command>,
    viewport: Option<Rect>,
    address: Buffer<URL>,
    status: Buffer<256>,
    pub editing: bool,
    edit_override: bool,
    stage: &'static str,
}

impl Browser {
    pub fn new(profile: bool, scale: i32) -> Result<Self, os::http::Error> {
        let page = NativeModel::new(Page::new(profile, scale)?).map_err(os::http::Error::System)?;
        Ok(Self {
            page: Some(page),
            job: None,
            pending: None,
            viewport: None,
            address: Buffer::default(),
            status: Buffer::default(),
            editing: true,
            edit_override: false,
            stage: "",
        })
    }

    fn error(&mut self, error: i64) {
        self.status.clear();
        write!(
            self.status,
            "ERROR: LOADER: {} ({})",
            os::error_message(error),
            error
        )
        .expect("bounded");
        os::eprintln!("browser: loader {}", error);
    }

    fn submit(&mut self, command: Command) {
        if let Some(job) = &self.job {
            job.job().control.cancel();
            self.pending = Some(command);
            self.status.clear();
            self.status
                .write_str("CANCELLING PREVIOUS REQUEST; NEXT NAVIGATION QUEUED")
                .expect("label");
            return;
        }
        let Some(page) = self.page.take() else { return };
        let shared = match Shared::new(page, command) {
            Ok(shared) => shared,
            Err((error, page)) => {
                self.page = Some(page);
                self.error(error);
                return;
            }
        };
        let argument = shared.worker_reference();
        os::println!(
            "browser: starting owned worker; WM active; budget={}ms",
            LOAD_BUDGET_MS
        );
        match os::thread::Thread::spawn(run, argument) {
            Ok(thread) => {
                let detached = unsafe { os::raw_syscall(os::THREAD_DETACH, thread.id(), 0, 0, 0) };
                if detached < 0 {
                    // Retain/reap the real handle on exceptional lifecycle failure.
                    shared.job().control.cancel();
                    os::eprintln!("browser: worker detach failed {}", detached);
                    if let Err(error) = thread.join() {
                        os::eprintln!("browser: worker reap failed {}", error);
                    }
                }
                self.job = Some(shared);
                self.stage = "";
                self.status.clear();
                self.status
                    .write_str("LOADING ASYNC; ESC CANCEL; CTRL-L NEW URL; WM ACTIVE")
                    .expect("label");
            }
            Err(error) => {
                // No task consumed the additional reference.
                drop(Shared(
                    NonNull::new(argument as *mut Job).expect("reference"),
                ));
                shared.job().done.store(true, Ordering::Release);
                self.page = shared.take_page();
                self.error(error);
            }
        }
    }

    fn sync_editing(&mut self) {
        if let Some(page) = &self.page {
            self.editing = page.editing;
            self.address.clear();
            self.address
                .write_str(page.address.text())
                .expect("same URL bound");
        }
    }

    pub fn initial(&mut self, url: &str) {
        let mut target = Buffer::default();
        if target.write_str(url).is_err() {
            self.error(os::TOO_LARGE);
            return;
        }
        self.address.clear();
        self.address.write_str(url).expect("validated bound");
        self.editing = false;
        self.submit(Command::Url(target));
    }

    pub fn tick(&mut self, now: u64) -> bool {
        let mut changed = false;
        if let Some(job) = &self.job {
            let stage = job.job().control.stage();
            if stage != self.stage {
                self.stage = stage;
                changed = true;
            }
            if !job.job().done.load(Ordering::Acquire) {
                return changed;
            }
            self.page = job.take_page();
            self.job = None;
            self.status.clear();
            if self.edit_override {
                if let Some(page) = &mut self.page {
                    page.editing = true;
                    page.address.clear();
                    page.address.write_str(self.address.text()).expect("same URL bound");
                    page.status.clear();
                    page.status.write_str("ENTER: FETCH; ESC: CANCEL; URL LIMIT 1100 BYTES")
                        .expect("label");
                }
                self.edit_override = false;
            }
            if let Some(command) = self.pending.take() {
                self.submit(command);
            } else {
                self.sync_editing();
                if let Some(rect) = self.viewport.take() {
                    self.submit(Command::Viewport(rect));
                }
            }
            return true;
        }
        if self
            .page
            .as_ref()
            .is_some_and(|page| page.code != 0 && page.vm.ready_turn())
        {
            self.submit(Command::Tick(now));
            changed = true;
        }
        changed
    }

    pub fn viewport(&mut self, rect: Rect) {
        if self.job.is_some() {
            self.viewport = Some(rect);
        } else if self
            .page
            .as_ref()
            .is_some_and(|page| page.engine.count == 0)
        {
            self.page.as_mut().expect("page").viewport(rect);
        } else {
            self.submit(Command::Viewport(rect));
        }
    }

    pub fn key(&mut self, code: u64, bytes: &[u8]) -> bool {
        if code & 128 != 0 {
            return false;
        }
        if bytes.is_empty()
            && (self.editing || !matches!(code, 0x148 | 0x150 | 0x149 | 0x151 | 0x14b | 0x14d))
        {
            return false;
        }
        if self.job.is_some() {
            if bytes == [12] {
                self.editing = true;
                self.edit_override = true;
                self.address.clear();
                return true;
            }
            if self.editing {
                match bytes {
                    [13] => {
                        let mut url = Buffer::default();
                        url.write_str(self.address.text()).expect("URL bound");
                        self.editing = false;
                        self.edit_override = false;
                        self.submit(Command::Url(url));
                    }
                    [8] | [127] => {
                        self.edit_override = true;
                        let mut short = Buffer::default();
                        short
                            .write_str(
                                &self.address.text()
                                    [..self.address.bytes().len().saturating_sub(1)],
                            )
                            .expect("URL bound");
                        self.address = short;
                    }
                    [byte @ 32..=126] => {
                        self.edit_override = true;
                        if self.address.write_char(char::from(*byte)).is_err() {
                            self.error(os::TOO_LARGE);
                        }
                    }
                    [27] => {
                        self.editing = false;
                        self.edit_override = false;
                    }
                    _ => return false,
                }
            } else if matches!(bytes, [b'b'] | [b'r'] | [8] | [127]) {
                let mut input = [0; 8];
                input[..bytes.len()].copy_from_slice(bytes);
                self.editing = false;
                self.submit(Command::Key(code, input, bytes.len()));
            } else if bytes == [27] {
                self.job.as_ref().expect("job").job().control.cancel();
                os::println!("browser: cancellation requested; worker retains page");
                self.pending = None;
                self.status.clear();
                self.status
                    .write_str("CANCELLING: WM ACTIVE; WAITING FOR OWNED I/O TO RETIRE")
                    .expect("label");
            } else {
                return false;
            }
            return true;
        }
        let Some(page) = &mut self.page else {
            return false;
        };
        if bytes == [12] || page.editing && !matches!(bytes, [13] | [27]) {
            let changed = page.key(code, bytes);
            self.sync_editing();
            return changed;
        }
        if bytes.len() > 8 {
            self.error(os::INVALID);
            return true;
        }
        let mut input = [0; 8];
        input[..bytes.len()].copy_from_slice(bytes);
        self.editing = false;
        self.submit(Command::Key(code, input, bytes.len()));
        true
    }

    pub fn click(&mut self, x: i32, y: i32, rect: Rect) -> bool {
        if self.job.is_some() {
            if y >= rect.y + 48 && y < rect.y + 72 {
                if x >= rect.x + 12 && x < rect.x + 44 {
                    return self.key(0, b"b");
                }
                if x >= rect.x + 50 && x < rect.x + 82 {
                    return self.key(0, b"r");
                }
                if x >= rect.x + 90 {
                    return self.key(0, &[12]);
                }
            }
            return false;
        }
        self.submit(Command::Click(x, y, rect));
        true
    }

    pub fn address_edit(&self, bytes: &[u8]) -> bool {
        self.editing && matches!(bytes, [8] | [127] | [32..=126])
    }
    pub fn will_load(&self, _: &[u8]) -> bool {
        false
    }
    pub fn click_will_load(&self, _: i32, _: i32, _: Rect) -> bool {
        false
    }
    pub fn loading(&mut self) {}
    pub fn input_loss(&mut self) {
        self.status.clear();
        self.status
            .write_str("PS/2 INPUT LOSS; RETRY INPUT")
            .expect("label");
    }

    pub fn draw(&self, row: &mut Row<'_>, rect: Rect, active: bool) {
        if let Some(page) = &self.page {
            page.draw(row, rect, active);
            if !self.status.bytes().is_empty() {
                row.small_text(
                    rect.x + 12,
                    rect.y + rect.h - 40,
                    self.status.text(),
                    0xb00000,
                );
            }
            return;
        }
        let x = rect.x + 12;
        let y = rect.y + 56;
        row.rect(
            Rect {
                x,
                y,
                w: rect.w - 24,
                h: rect.h - 72,
            },
            0xffffff,
        );
        let columns = ((rect.w - 40) / 8).max(1) as usize;
        let offset = self.address.bytes().len().saturating_sub(columns);
        row.sized_text(x + 4, y, &self.address.text()[offset..], 0x153448, 12);
        for (index, line) in self.status.bytes().chunks(columns).take(4).enumerate() {
            row.small_text(
                x + 4,
                y + 32 + index as i32 * 10,
                core::str::from_utf8(line).expect("ASCII"),
                0xb00000,
            );
        }
        row.small_text(x + 4, y + 90, self.stage, 0x153448);
        row.small_text(
            x + 4,
            y + 110,
            "OWNED WORKER / 30S TOTAL NETWORK BUDGET",
            0x153448,
        );
    }
}
impl Drop for Browser {
    fn drop(&mut self) {
        if let Some(job) = &self.job {
            job.job().control.cancel();
        }
        // The detached task retains its reference until all page/TLS/socket
        // destructors can run. Never unmap a page still in use or block the WM.
    }
}
