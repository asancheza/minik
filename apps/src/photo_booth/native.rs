//! One cancelable worker, bounded TLS/JPEG buffers and staged VFS photo writes.
use super::*;
use crate::{desktop::Text, image, office_storage};
use core::{
    cell::UnsafeCell,
    fmt::Write,
    ptr::{addr_of_mut, NonNull},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};
use minik_user as os;

const CA_PATH: &str = "/data/camera-ca.der";
const SERVER_NAME: &str = "minik-camera.local";
const CA_LIMIT: usize = 8192;
const ROOT: &str = "/data/Camera";
const BUDGET_MS: u64 = 5000;

fn system(code: i64) -> Error {
    Error::System(code)
}

struct Pages {
    address: u64,
    count: usize,
}
impl Pages {
    fn new(bytes: usize) -> Result<Self, Error> {
        let count = bytes.div_ceil(os::PAGE_SIZE);
        Ok(Self {
            address: os::memory::reserve(count, os::VM_READ | os::VM_WRITE).map_err(system)?,
            count,
        })
    }
    fn bytes(&mut self) -> &mut [u8] {
        unsafe {
            core::slice::from_raw_parts_mut(self.address as *mut u8, self.count * os::PAGE_SIZE)
        }
    }
}
impl Drop for Pages {
    fn drop(&mut self) {
        if let Err(e) = os::memory::unmap(self.address, self.count) {
            os::eprintln!("photo-booth: unmap failed {e}");
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Operation {
    Preview,
    Save,
}
struct Packet {
    jpeg: [u8; JPEG_LIMIT],
    rgba: [u8; WIDTH * HEIGHT * 4],
    length: usize,
    sequence: u64,
    freshness: Freshness,
    path: Text<127>,
}
struct Job {
    references: AtomicUsize,
    done: AtomicBool,
    control: os::request::Control,
    operation: Operation,
    endpoint: Endpoint,
    token: Text<64>,
    previous: u64,
    packet: UnsafeCell<Packet>,
    result: UnsafeCell<Result<(), Error>>,
}
struct Shared(NonNull<Job>);
impl Shared {
    fn new(
        operation: Operation,
        endpoint: Endpoint,
        token: &Text<64>,
        previous: u64,
    ) -> Result<Self, Error> {
        let allocation = Pages::new(core::mem::size_of::<Job>())?;
        let p = allocation.address as *mut Job;
        // Avoid placing the raster/JPEG arena on the native 64 KiB task stack.
        unsafe {
            addr_of_mut!((*p).references).write(AtomicUsize::new(1));
            addr_of_mut!((*p).done).write(AtomicBool::new(false));
            addr_of_mut!((*p).control).write(os::request::Control::new());
            addr_of_mut!((*p).operation).write(operation);
            addr_of_mut!((*p).endpoint).write(endpoint);
            addr_of_mut!((*p).token).write(token.clone());
            addr_of_mut!((*p).previous).write(previous);
            let packet = addr_of_mut!((*p).packet).cast::<Packet>();
            addr_of_mut!((*packet).jpeg).write_bytes(0, 1);
            addr_of_mut!((*packet).rgba).write_bytes(0, 1);
            addr_of_mut!((*packet).length).write(0);
            addr_of_mut!((*packet).sequence).write(0);
            addr_of_mut!((*packet).freshness).write(Freshness::default());
            addr_of_mut!((*packet).path).write(Text::default());
            addr_of_mut!((*p).result).write(UnsafeCell::new(Err(Error::Cancelled)));
        }
        core::mem::forget(allocation);
        Ok(Self(NonNull::new(p).ok_or(Error::System(os::NO_MEMORY))?))
    }
    fn job(&self) -> &Job {
        unsafe { self.0.as_ref() }
    }
    fn packet(&self) -> &Packet {
        assert!(self.job().done.load(Ordering::Acquire));
        unsafe { &*self.job().packet.get() }
    }
    fn retired(&self) -> bool {
        self.job().done.load(Ordering::Acquire)
            && self.job().references.load(Ordering::Acquire) == 1
    }
    fn launch(self) -> Result<Self, Error> {
        self.job().references.fetch_add(1, Ordering::Relaxed);
        let argument = self.0.as_ptr() as usize;
        match os::thread::Thread::spawn(run, argument) {
            Ok(thread) => {
                let result = unsafe { os::raw_syscall(os::THREAD_DETACH, thread.id(), 0, 0, 0) };
                if result < 0 {
                    self.job().control.cancel();
                    os::eprintln!("photo-booth: worker detach failed {result}");
                    if let Err(e) = thread.join() {
                        os::eprintln!("photo-booth: reap failed {e}");
                    }
                    return Err(system(result));
                }
                Ok(self)
            }
            Err(e) => {
                drop(Shared(
                    NonNull::new(argument as *mut Job).expect("worker ref"),
                ));
                Err(system(e))
            }
        }
    }
}
impl Drop for Shared {
    fn drop(&mut self) {
        if self.job().references.fetch_sub(1, Ordering::AcqRel) == 1 {
            unsafe {
                // Pairing is deliberately not retained in reusable heap pages.
                let token = addr_of_mut!((*self.0.as_ptr()).token).cast::<u8>();
                for i in 0..core::mem::size_of::<Text<64>>() {
                    core::ptr::write_volatile(token.add(i), 0);
                }
                core::ptr::drop_in_place(self.0.as_ptr());
            }
            drop(Pages {
                address: self.0.as_ptr() as u64,
                count: core::mem::size_of::<Job>().div_ceil(os::PAGE_SIZE),
            });
        }
    }
}
fn tls_error(error: os::http::Error) -> Error {
    os::eprintln!("photo-booth: TLS failure: {error}");
    match error {
        os::http::Error::System(e) | os::http::Error::TlsPlatform(_, e) => system(e),
        _ => Error::Trust,
    }
}
fn preview(job: &Job, packet: &mut Packet) -> Result<(), Error> {
    let _scope = job.control.enter(BUDGET_MS).map_err(system)?;
    let mut ca = [0; CA_LIMIT];
    let ca_len = office_storage::read(CA_PATH, &mut ca).map_err(system)?;
    if ca_len == 0 {
        return Err(Error::Trust);
    }
    let socket = os::Socket::new(os::TCP).map_err(system)?;
    let sent = os::monotonic_ms().map_err(system)?;
    socket
        .connect(
            os::SocketAddress::new(job.endpoint.ip, job.endpoint.port),
            2000,
        )
        .map_err(system)?;
    // App-scoped trust only: never fall back to plaintext or a global trust mutation.
    let mut tls = os::Tls::open_with_ca(
        socket.handle(),
        SERVER_NAME,
        JPEG_LIMIT + WIDTH * HEIGHT * 4,
        &ca[..ca_len],
    )
    .map_err(tls_error)?;
    os::request::check().map_err(system)?;
    let mut request = Text::<256>::default();
    write!(request,
        "GET /frame HTTP/1.1\r\nHost: {SERVER_NAME}:{}\r\nAuthorization: Bearer {}\r\nConnection: close\r\n\r\n",
        job.endpoint.port, job.token.as_str()
    ).map_err(|_| Error::Capacity)?;
    tls.send_all(request.as_str().as_bytes())
        .map_err(tls_error)?;
    let mut bytes = [0; HEADER_LIMIT];
    let mut used = 0;
    let end = loop {
        os::request::check().map_err(system)?;
        if used == bytes.len() {
            return Err(Error::Capacity);
        }
        let n = tls.read(&mut bytes[used..]).map_err(tls_error)?;
        if n == 0 {
            return Err(Error::Protocol);
        }
        used += n;
        if let Some(at) = bytes[..used].windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
    };
    let header = parse_header(&bytes[..end])?;
    if header.sequence <= job.previous {
        return Err(Error::Stale);
    }
    let mut length = used - end;
    if length > header.length {
        return Err(Error::Protocol);
    }
    packet.jpeg[..length].copy_from_slice(&bytes[end..used]);
    while length < header.length {
        os::request::check().map_err(system)?;
        let n = tls
            .read(&mut packet.jpeg[length..header.length])
            .map_err(tls_error)?;
        if n == 0 {
            return Err(Error::Protocol);
        }
        length += n;
    }
    os::request::check().map_err(system)?;
    if !packet.jpeg[..length].starts_with(b"\xff\xd8")
        || !packet.jpeg[..length].ends_with(b"\xff\xd9")
    {
        return Err(Error::Protocol);
    }
    let mut scratch = Pages::new(image::SCRATCH)?;
    let decoded = image::decode(
        &packet.jpeg[..length],
        scratch.bytes(),
        &mut packet.rgba,
        image::Size {
            width: WIDTH as u32,
            height: HEIGHT as u32,
        },
    )
    .map_err(|e| match e {
        image::Error::Capacity => Error::Capacity,
        image::Error::Busy => system(os::BUSY),
        _ => Error::Protocol,
    })?;
    if decoded.natural
        != (image::Size {
            width: WIDTH as u32,
            height: HEIGHT as u32,
        })
    {
        return Err(Error::Capacity);
    }
    os::request::check().map_err(system)?;
    packet
        .freshness
        .accept(&header, sent, os::monotonic_ms().map_err(system)?)?;
    packet.sequence = header.sequence;
    packet.length = length;
    Ok(())
}
struct VfsStore;
impl Store for VfsStore {
    fn save_new(&mut self, path: &str, jpeg: &[u8]) -> Result<(), Error> {
        let unsaved = |code| Error::Save {
            code,
            committed: false,
        };
        match os::create(ROOT, true) {
            Ok(()) => os::control::chmod(ROOT, 0o700).map_err(unsaved)?,
            Err(os::EXISTS) => (),
            Err(e) => return Err(unsaved(e)),
        }
        let limit = os::file_limit(ROOT).map_err(unsaved)?;
        if jpeg.len() > limit {
            return Err(unsaved(os::TOO_LARGE));
        }
        let mut expected = None;
        office_storage::save(path, jpeg, &mut expected, &mut [], 0).map_err(|e| Error::Save {
            code: e.code,
            committed: e.committed,
        })
    }
}
extern "C" fn run(argument: usize) -> i64 {
    let shared = Shared(NonNull::new(argument as *mut Job).expect("worker ref"));
    let job = shared.job();
    let packet = unsafe { &mut *job.packet.get() };
    let result = if job.control.cancelled() {
        Err(Error::Cancelled)
    } else {
        match job.operation {
            Operation::Preview => preview(job, packet),
            // A save already in progress is not reported as cancelled after a commit.
            Operation::Save => os::monotonic_ms().map_err(system).and_then(|now| persist(
                &mut VfsStore,
                packet.path.as_str(),
                &packet.jpeg[..packet.length],
                &packet.freshness,
                now,
            )),
        }
    };
    unsafe {
        *job.result.get() = result;
    }
    job.done.store(true, Ordering::Release);
    drop(shared);
    os::display::notify();
    0
}

pub struct Client {
    pub endpoint: Text<64>,
    pub token: Text<64>,
    pub status: Text<240>,
    current: Option<Shared>,
    worker: Option<Shared>,
    enabled: bool,
    sequence: u64,
    next: u64,
    nonce: u32,
    dirty: bool,
    capture_requested: bool,
}
impl Client {
    pub fn new() -> Self {
        let mut client = Self {
            endpoint: Text::default(),
            token: Text::default(),
            status: Text::default(),
            current: None,
            worker: None,
            enabled: false,
            sequence: 0,
            next: 0,
            nonce: 0,
            dirty: true,
            capture_requested: false,
        };
        client.endpoint.set("127.0.0.1:9841").expect("default");
        client.message(
            "Camera off. Configure local TLS endpoint, CA and pairing token; Start explicitly.",
        );
        client
    }
    fn message(&mut self, text: &str) {
        self.status.set(text).expect("bounded camera status");
        self.dirty = true;
    }
    fn error(&mut self, e: Error) {
        self.status.set("").expect("empty");
        if let Error::System(code) = e {
            write!(
                self.status,
                "{} ({code}); preview unavailable. Retry explicitly.",
                os::error_message(code)
            )
            .expect("bounded error");
        } else {
            write!(self.status, "{e}").expect("bounded error");
        }
        self.dirty = true;
        os::eprintln!("photo-booth: {e}");
    }
    pub fn running(&self) -> bool {
        self.enabled
    }
    pub fn wake_deadline(&self, visible: bool) -> u64 {
        if !visible || !self.enabled {
            return u64::MAX;
        }
        let poll = if self.worker.is_none() && !self.capture_requested {
            self.next
        } else {
            u64::MAX
        };
        let expiry = self.current.as_ref()
            .and_then(|frame| frame.packet().freshness.deadline())
            .unwrap_or(u64::MAX);
        poll.min(expiry)
    }
    pub fn saving(&self) -> bool {
        self.capture_requested
            || self
                .worker
                .as_ref()
                .is_some_and(|job| job.job().operation == Operation::Save)
    }
    pub fn fresh(&self, now: u64) -> bool {
        self.enabled
            && self
                .current
                .as_ref()
                .is_some_and(|f| f.packet().freshness.available(now))
    }
    pub fn rgba(&self, now: u64) -> Option<&[u8]> {
        self.current
            .as_ref()
            .filter(|_| self.fresh(now))
            .map(|job| job.packet().rgba.as_slice())
    }
    pub fn start(&mut self) {
        if self.worker.is_some() {
            self.message("Wait for pending worker/Save before Start.");
            return;
        }
        let result = (|| {
            Endpoint::parse(self.endpoint.as_str())?;
            if !token_valid(self.token.as_str()) {
                return Err(Error::Token);
            }
            Ok(())
        })();
        if let Err(e) = result {
            self.error(e);
            return;
        }
        self.current = None;
        self.sequence = 0;
        self.enabled = true;
        self.next = 0;
        self.message("Connecting over verified TLS; waiting for a real fresh camera frame.");
    }
    pub fn stop(&mut self) {
        self.enabled = false;
        self.capture_requested = false;
        self.current = None;
        if let Some(worker) = &self.worker {
            if worker.job().operation == Operation::Preview {
                worker.job().control.cancel();
            }
        }
        self.message(if self.saving() {
            "Preview stopped. Finishing explicit Save; wait for its result."
        } else {
            "Preview stopped. Companion Stop also releases the Mac camera and revokes pairing."
        });
    }
    pub fn capture(&mut self, now: u64) {
        if self.saving() {
            self.message("Wait for current explicit Save to finish.");
            return;
        }
        if !self.fresh(now) {
            self.error(Error::Stale);
            self.stop_preview_after_save();
            return;
        }
        if let Some(worker) = &self.worker {
            worker.job().control.cancel();
            self.capture_requested = true;
            self.message("Capturing displayed frame; cancelling in-flight preview first.");
            return;
        }
        let result = (|| {
            let current = self.current.as_ref().ok_or(Error::Stale)?.packet();
            let job = Shared::new(
                Operation::Save,
                Endpoint::parse(self.endpoint.as_str())?,
                &Text::default(),
                self.sequence,
            )?;
            let packet = unsafe { &mut *job.job().packet.get() };
            packet.length = current.length;
            packet.jpeg[..current.length].copy_from_slice(&current.jpeg[..current.length]);
            packet.freshness = current.freshness.clone();
            self.nonce = self.nonce.checked_add(1).ok_or(Error::Capacity)?;
            write!(
                packet.path,
                "{ROOT}/Photo-{now}-{}-{}.jpg",
                self.sequence, self.nonce
            )
            .map_err(|_| Error::Capacity)?;
            self.worker = Some(job.launch()?);
            Ok(())
        })();
        match result {
            Ok(()) => self.message("Saving displayed real frame to /data/Camera; no replacement."),
            Err(e) => {
                self.error(e);
                self.stop_preview_after_save();
            }
        }
    }
    pub fn service(&mut self, now: u64, visible: bool) {
        if !visible && self.enabled {
            self.stop();
        }
        if let Some(worker) = &self.worker {
            if worker.retired() {
                let worker = self.worker.take().expect("completed");
                let result = unsafe { *worker.job().result.get() };
                let save = worker.job().operation == Operation::Save;
                if save {
                    match result {
                        Ok(()) => {
                            self.status.set("").unwrap();
                            write!(
                                self.status,
                                "Saved {} (JPEG 320x240).",
                                worker.packet().path.as_str()
                            )
                            .unwrap();
                            self.dirty = true;
                        }
                        Err(Error::Save {
                            code,
                            committed: true,
                        }) => {
                            self.status.set("").unwrap();
                            write!(self.status, "Visible: {}. Durability unconfirmed ({code}); inspect before retry.",
                                worker.packet().path.as_str()).expect("bounded path and error");
                            os::eprintln!("photo-booth: {}", self.status.as_str());
                            self.dirty = true;
                        }
                        Err(e) => self.error(e),
                    }
                    // Keep the save/error report until the next explicit action.
                    self.stop_preview_after_save();
                } else if self.capture_requested && self.enabled {
                    self.capture_requested = false;
                    drop(worker);
                    self.capture(now);
                } else if self.enabled {
                    match result {
                        Ok(()) => {
                            self.sequence = worker.packet().sequence;
                            self.current = Some(worker);
                            self.status.set("").unwrap();
                            write!(
                                self.status,
                                "LIVE real JPEG 320x240 | frame {} | Space capture | S stop",
                                self.sequence
                            )
                            .unwrap();
                            self.dirty = true;
                            self.next = now.saturating_add(POLL_MS);
                        }
                        Err(e) => {
                            self.enabled = false;
                            self.current = None;
                            self.error(e);
                        }
                    }
                }
            }
        }
        if self.enabled && !self.capture_requested && self.worker.is_none() && now >= self.next {
            let result = Endpoint::parse(self.endpoint.as_str())
                .and_then(|endpoint| {
                    Shared::new(Operation::Preview, endpoint, &self.token, self.sequence)
                })
                .and_then(Shared::launch);
            match result {
                Ok(worker) => self.worker = Some(worker),
                Err(e) => {
                    self.enabled = false;
                    self.current = None;
                    self.error(e);
                }
            }
        }
        if self.current.is_some() && self.enabled && !self.fresh(now) {
            self.current = None;
            self.message("Preview expired; capture disabled. S stop; Start retries explicitly.");
        }
    }
    fn stop_preview_after_save(&mut self) {
        self.enabled = false;
        self.current = None;
    }
    pub fn take_dirty(&mut self) -> bool {
        core::mem::replace(&mut self.dirty, false)
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        if let Some(worker) = &self.worker {
            worker.job().control.cancel();
        }
        self.current = None;
        let token = &mut self.token as *mut Text<64> as *mut u8;
        for i in 0..core::mem::size_of::<Text<64>>() {
            unsafe { core::ptr::write_volatile(token.add(i), 0) }
        }
    }
}
