//! Native VFS transaction and bounded socket pump; no framebuffer ownership.
use crate::messages::*;
use crate::messages_view::{Action, Page, State};
use core::{fmt::Write, mem::size_of};
use minik_user as os;

pub fn diagnostic(args: core::fmt::Arguments<'_>) {
    let mut line = crate::desktop::Text::<192>::default();
    os::require(
        line.write_fmt(args).map_err(|_| os::TOO_LARGE),
        "messages diagnostic",
    );
    os::require(
        line.write_str("\n").map_err(|_| os::TOO_LARGE),
        "messages diagnostic",
    );
    os::require(
        os::write_all(2, line.as_str().as_bytes()),
        "messages diagnostic",
    );
}
#[macro_export]
macro_rules! messages_log {
    ($($arg:tt)*) => { $crate::messages_native::diagnostic(core::format_args!($($arg)*)) };
}
const PATH: &str = "/data/messages.history";
const IO_MS: u64 = 100;
const ACK_MS: u64 = 5000;
pub struct StoreError {
    pub code: i64,
    pub committed: bool,
}
fn read(path: &str, bytes: &mut [u8]) -> os::Result<usize> {
    let fd = os::open(path, os::OPEN_READ)?;
    let result = (|| {
        let stat = os::control::fstat(fd)?;
        if stat.kind != 0 {
            return Err(os::INVALID);
        }
        let mut used = 0;
        while used < bytes.len() {
            let n = os::read(fd, &mut bytes[used..])?;
            if n == 0 {
                return Ok(used);
            }
            used += n;
        }
        let mut extra = [0];
        if os::read(fd, &mut extra)? != 0 {
            return Err(os::TOO_LARGE);
        }
        Ok(used)
    })();
    let closed = os::close(fd);
    match result {
        Ok(n) => closed.map(|_| n),
        Err(e) => {
            if let Err(c) = closed {
                messages_log!("messages: read close {}", c);
            }
            Err(e)
        }
    }
}
pub fn staged_save(bytes: &[u8]) -> Result<(), StoreError> {
    let mut committed = false;
    let mut created = false;
    let mut temporary = crate::desktop::Text::<127>::default();
    let result = (|| {
        // Respect an existing read-only destination; rename is not a permission bypass.
        match os::control::stat(PATH) {
            Ok(stat) if stat.kind != 0 => return Err(os::INVALID),
            Ok(stat) if stat.mode & 0o222 == 0 => return Err(os::READ_ONLY),
            Ok(_) | Err(os::NOT_FOUND) => (),
            Err(e) => return Err(e),
        }
        match os::open(PATH, os::OPEN_WRITE) {
            Ok(fd) => os::close(fd)?,
            Err(os::NOT_FOUND) => (),
            Err(e) => return Err(e),
        }
        write!(temporary, "/data/messages-{}.pending", os::monotonic_ms()?)
            .map_err(|_| os::TOO_LARGE)?;
        os::create(temporary.as_str(), false)?;
        created = true;
        let fd = os::open(temporary.as_str(), os::OPEN_WRITE)?;
        let written = os::write_all(fd, bytes);
        let closed = os::close(fd);
        if let Err(e) = written {
            if let Err(c) = closed {
                messages_log!("messages: stage close {}", c);
            }
            return Err(e);
        }
        closed?;
        os::storage_flush()?;
        match os::control::stat(PATH) {
            Ok(_) => os::rename(temporary.as_str(), PATH)?,
            Err(os::NOT_FOUND) => os::rename_no_replace(temporary.as_str(), PATH)?,
            Err(e) => return Err(e),
        }
        committed = true;
        os::storage_flush()
    })();
    if let Err(code) = result {
        if created {
            match os::unlink(temporary.as_str()) {
                Ok(()) | Err(os::NOT_FOUND) => (),
                Err(e) => messages_log!("messages: stage cleanup {}", e),
            }
        }
        return Err(StoreError { code, committed });
    }
    Ok(())
}
struct Link {
    socket: Option<os::Socket>,
    rx: [u8; PACKET],
    used: usize,
    tx: [u8; PACKET],
    length: usize,
    sent: usize,
    deadline: u64,
    outgoing: Option<usize>,
}
impl Link {
    unsafe fn init(ptr: *mut Self) {
        core::ptr::addr_of_mut!((*ptr).socket).write(None);
        core::ptr::addr_of_mut!((*ptr).used).write(0);
        core::ptr::addr_of_mut!((*ptr).length).write(0);
        core::ptr::addr_of_mut!((*ptr).sent).write(0);
        core::ptr::addr_of_mut!((*ptr).deadline).write(0);
        core::ptr::addr_of_mut!((*ptr).outgoing).write(None);
    }
    fn reset(&mut self) {
        self.socket = None;
        self.used = 0;
        self.length = 0;
        self.sent = 0;
        self.outgoing = None;
    }
}
pub struct App {
    pub model: Model,
    candidate: Model,
    snapshot: [u8; SNAPSHOT],
    pub ui: State,
    listener: Option<os::Socket>,
    inbound: Link,
    outbound: Link,
    pub blocked: bool,
    durability: bool,
    next_attempt: u64,
    pub changed: bool,
}
pub struct Owned {
    ptr: *mut App,
}
impl Owned {
    pub fn new() -> os::Result<Self> {
        let pages = (size_of::<App>() + 4095) / 4096;
        let ptr = os::memory::reserve(pages, os::VM_READ | os::VM_WRITE)? as *mut App;
        messages_log!(
            "messages: owned arena bytes={} pages={}",
            size_of::<App>(),
            pages
        );
        unsafe {
            Model::init(core::ptr::addr_of_mut!((*ptr).model));
            Model::init(core::ptr::addr_of_mut!((*ptr).candidate));
            core::ptr::addr_of_mut!((*ptr).ui).write(State::new());
            core::ptr::addr_of_mut!((*ptr).listener).write(None);
            Link::init(core::ptr::addr_of_mut!((*ptr).inbound));
            Link::init(core::ptr::addr_of_mut!((*ptr).outbound));
            core::ptr::addr_of_mut!((*ptr).blocked).write(false);
            core::ptr::addr_of_mut!((*ptr).durability).write(false);
            core::ptr::addr_of_mut!((*ptr).next_attempt).write(0);
            core::ptr::addr_of_mut!((*ptr).changed).write(false);
        }
        Ok(Self { ptr })
    }
    pub fn app(&mut self) -> &mut App {
        unsafe { &mut *self.ptr }
    }
}
impl Drop for Owned {
    fn drop(&mut self) {
        unsafe {
            core::ptr::drop_in_place(self.ptr);
        }
        if let Err(e) = os::memory::unmap(self.ptr as u64, (size_of::<App>() + 4095) / 4096) {
            messages_log!("messages: arena cleanup {}", e);
        }
    }
}
fn invalid(fault: Fault) -> i64 {
    messages_log!("messages: model/protocol fault {:?}", fault);
    os::INVALID
}
impl App {
    pub fn durability_unknown(&self) -> bool {
        self.durability
    }
    /// Runs only on a disposable synthetic proof disk; deliberately damages its history.
    pub fn storage_probe(&mut self) -> os::Result<()> {
        if self.blocked || self.model.count == 0 {
            return Err(os::INVALID);
        }
        self.model
            .draft
            .set("readonly synthetic draft")
            .map_err(invalid)?;
        self.save().map_err(|e| e.code)?;
        let before_used = self.model.used;
        let before_next = self.model.next;
        let before_n = self.model.encode(&mut self.snapshot).map_err(invalid)?;
        let before_hash = checksum(&self.snapshot[..before_n]);
        os::control::chmod(PATH, 0o444)?;
        let failed = self.action(Action::Send);
        os::control::chmod(PATH, 0o644)?;
        if failed != Err(os::READ_ONLY)
            || self.model.used != before_used
            || self.model.next != before_next
            || self.model.draft.as_str() != "readonly synthetic draft"
        {
            return Err(os::INVALID);
        }
        let n = read(PATH, &mut self.snapshot)?;
        self.candidate
            .decode(&self.snapshot[..n])
            .map_err(invalid)?;
        if self.candidate.used != before_used
            || self.candidate.next != before_next
            || self.candidate.draft.as_str() != "readonly synthetic draft"
            || n != before_n
            || checksum(&self.snapshot[..n]) != before_hash
        {
            return Err(os::INVALID);
        }
        messages_log!("messages: storage readonly rollback and retained draft PASS");
        os::write_file(PATH, b"corrupt synthetic history")?;
        os::storage_flush()?;
        self.load();
        if !self.blocked || self.action(Action::Save) != Err(os::READ_ONLY) {
            return Err(os::INVALID);
        }
        let n = read(PATH, &mut self.snapshot)?;
        if &self.snapshot[..n] != b"corrupt synthetic history" {
            return Err(os::INVALID);
        }
        messages_log!("messages: corrupt history preserved and blocked PASS");
        let pages = (SNAPSHOT + 1 + 4095) / 4096;
        let memory = os::memory::reserve(pages, os::VM_READ | os::VM_WRITE)?;
        let bytes = unsafe { core::slice::from_raw_parts(memory as *const u8, SNAPSHOT + 1) };
        let fd = os::open(PATH, os::OPEN_WRITE)?;
        let written = os::write_all(fd, bytes);
        let closed = os::close(fd);
        os::memory::unmap(memory, pages)?;
        written?;
        closed?;
        os::storage_flush()?;
        if read(PATH, &mut self.snapshot) != Err(os::TOO_LARGE) {
            return Err(os::INVALID);
        }
        messages_log!("messages: oversized history bounded rejection PASS");
        Ok(())
    }
    pub fn status(&mut self, s: &str) {
        self.ui.status.set(s).expect("bounded status");
        self.changed = true;
        messages_log!("messages: {}", s);
    }
    pub fn error(&mut self, context: &str, code: i64) {
        let mut s = crate::desktop::Text::<96>::default();
        if write!(
            s,
            "Error {}: {} ({})",
            code,
            context,
            os::error_message(code)
        )
        .is_err()
        {
            self.status("Error text capacity exceeded");
            return;
        }
        self.status(s.as_str());
    }
    pub fn load(&mut self) {
        match read(PATH, &mut self.snapshot) {
            Ok(n) => match self.candidate.decode(&self.snapshot[..n]) {
                Ok(()) => core::mem::swap(&mut self.model, &mut self.candidate),
                Err(f) => {
                    self.blocked = true;
                    self.status("History corrupt: preserved, not overwritten");
                    messages_log!("messages: history decode {:?}", f);
                }
            },
            Err(os::NOT_FOUND) => self.status("Set unique local ID before adding peers"),
            Err(e) => {
                self.blocked = true;
                self.error("History load", e);
            }
        }
    }
    /// False before rename means callers must roll back the proposed durable mutation.
    fn save(&mut self) -> Result<(), StoreError> {
        if self.blocked {
            return Err(StoreError {
                code: os::READ_ONLY,
                committed: false,
            });
        }
        let n = self
            .model
            .encode(&mut self.snapshot)
            .map_err(|_| StoreError {
                code: os::TOO_LARGE,
                committed: false,
            })?;
        match staged_save(&self.snapshot[..n]) {
            Ok(()) => {
                self.durability = false;
                Ok(())
            }
            Err(e) => {
                self.durability |= e.committed;
                if e.committed {
                    self.status("Renamed; flush failed: durability unknown");
                } else {
                    self.error("Save failed; old file intact", e.code);
                }
                Err(e)
            }
        }
    }
    pub fn listen(&mut self) -> os::Result<()> {
        if self.blocked {
            return Ok(());
        }
        let socket = os::Socket::new(os::TCP)?;
        socket.bind(os::SocketAddress::new([0; 4], self.model.port))?;
        socket.listen(2)?;
        self.listener = Some(socket);
        Ok(())
    }
    pub fn action(&mut self, action: Action) -> os::Result<()> {
        if self.blocked && action != Action::None {
            return Err(os::READ_ONLY);
        }
        if self.durability && action != Action::None {
            if action != Action::Retry {
                return Err(os::BUSY);
            }
            os::storage_flush()?;
            self.durability = false;
            self.status("Explicit flush retry succeeded");
        }
        match action {
            Action::None => (),
            Action::Save => {
                self.save().map_err(|e| e.code)?;
            }
            Action::Send => {
                // First make the draft durable; failed queue commits restore the complete draft.
                self.save().map_err(|e| e.code)?;
                let old = self.model.draft;
                let next = self.model.next;
                let at = self.model.queue().map_err(invalid)?;
                if let Err(e) = self.save() {
                    if !e.committed {
                        self.model.used = at;
                        self.model.next = next;
                        self.model.draft = old;
                    }
                    return Err(e.code);
                }
                self.ui.scroll = 0;
                self.status("Queued; not delivered until saved peer ACK");
            }
            Action::Retry => {
                if self.model.count == 0 {
                    return Err(os::INVALID);
                }
                let n = self.model.encode(&mut self.snapshot).map_err(invalid)?;
                self.candidate
                    .decode(&self.snapshot[..n])
                    .map_err(invalid)?;
                if self.model.retry() {
                    if let Err(e) = self.save() {
                        if !e.committed {
                            core::mem::swap(&mut self.model, &mut self.candidate);
                        }
                        return Err(e.code);
                    }
                    self.next_attempt = 0;
                    self.status("Explicit retry queued (max 3 attempts)");
                }
            }
            Action::Local => {
                if self.model.count != 0 || self.model.used != 0 {
                    return Err(os::BUSY);
                }
                let input = self.ui.input;
                let (node, port, name) = local_settings(input.as_str())?;
                let old = (self.model.node, self.model.port, self.model.name);
                self.model.node = node;
                self.model.port = port;
                self.model.name.set(name).map_err(invalid)?;
                if let Err(e) = self.save() {
                    if !e.committed {
                        (self.model.node, self.model.port, self.model.name) = old;
                    }
                    return Err(e.code);
                }
                self.listener = None;
                self.listen()?;
                self.ui.page = Page::Peers;
                self.ui.input.len = 0;
                self.status("Identity saved; add configured peer");
            }
            Action::Peer => {
                let input = self.ui.input;
                let peer = peer_settings(input.as_str())?;
                self.model.add_peer(peer).map_err(invalid)?;
                if let Err(e) = self.save() {
                    if !e.committed {
                        self.model.count -= 1;
                    }
                    return Err(e.code);
                }
                self.ui.page = Page::Peers;
                self.ui.input.len = 0;
                self.status("Peer saved (identity unverified)");
            }
        }
        self.changed = true;
        Ok(())
    }
    pub fn pump(&mut self) -> os::Result<()> {
        if self.blocked {
            return Ok(());
        }
        let now = os::monotonic_ms()?;
        if self.durability {
            return Ok(());
        }
        if self.inbound.socket.is_none() {
            if let Some(listener) = &self.listener {
                match listener.try_accept() {
                    Ok((socket, _)) => {
                        self.inbound.socket = Some(socket);
                        self.inbound.deadline = now + ACK_MS;
                    }
                    Err(os::WOULD_BLOCK) => (),
                    Err(e) => self.error("Accept", e),
                }
            }
        }
        if self.inbound.socket.is_some() {
            if let Err(e) = self.incoming(now) {
                self.inbound.reset();
                if !self.durability {
                    self.error("Receive / persist / ACK", e);
                } else {
                    messages_log!("messages: ACK withheld; flush ambiguity {}", e);
                }
            }
        }
        if self.durability {
            return Ok(());
        }
        if self.outbound.socket.is_some() {
            if let Err(e) = self.outgoing(now) {
                if self.durability {
                    self.outbound.reset();
                    messages_log!("messages: delivery metadata flush ambiguity {}", e);
                } else {
                    self.out_failure(e, now)?;
                }
            }
        } else if now >= self.next_attempt {
            if let Some(at) = self.model.history[..self.model.used]
                .iter()
                .position(|m| m.delivery == Delivery::Pending)
            {
                let previous = self.model.history[at];
                if previous.attempts >= RETRIES {
                    self.model.history[at].delivery = Delivery::Failed;
                    if let Err(e) = self.save() {
                        if !e.committed {
                            self.model.history[at] = previous;
                        }
                        self.next_attempt = now + 1000;
                        return Err(e.code);
                    }
                    self.status("Delivery failed: max attempts; content saved");
                    return Ok(());
                }
                self.model.history[at].attempts += 1;
                if let Err(e) = self.save() {
                    if !e.committed {
                        self.model.history[at] = previous;
                    }
                    self.next_attempt = now + 1000;
                    return Err(e.code);
                }
                self.outbound.outgoing = Some(at);
                let p = self.model.peers[self.model.peer(previous.peer).map_err(invalid)?];
                let socket = os::Socket::new(os::TCP)?;
                if let Err(e) = socket.connect(os::SocketAddress::new(p.ip, p.port), IO_MS) {
                    drop(socket);
                    self.out_failure(e, now)?;
                    return Ok(());
                }
                self.outbound.length = frame(
                    &mut self.outbound.tx,
                    self.model.node,
                    previous.id,
                    self.model.name.as_str(),
                    previous.text.as_str(),
                    false,
                )
                .map_err(invalid)?;
                self.outbound.socket = Some(socket);
                self.outbound.deadline = now + ACK_MS;
                self.status("Connected; awaiting peer persistence ACK");
            }
        }
        Ok(())
    }
    fn out_failure(&mut self, code: i64, now: u64) -> os::Result<()> {
        if let Some(at) = self.outbound.outgoing {
            if self.model.history[at].attempts >= RETRIES
                && self.model.history[at].delivery == Delivery::Pending
            {
                let old = self.model.history[at].delivery;
                self.model.history[at].delivery = Delivery::Failed;
                if let Err(e) = self.save() {
                    if !e.committed {
                        self.model.history[at].delivery = old;
                    }
                    self.outbound.reset();
                    self.next_attempt = now + 1000;
                    return Err(e.code);
                }
            }
        }
        self.outbound.reset();
        self.next_attempt = now + 1000;
        self.error("Delivery attempt failed; saved", code);
        Ok(())
    }
    fn incoming(&mut self, now: u64) -> os::Result<()> {
        if now >= self.inbound.deadline {
            return Err(os::TIMED_OUT);
        }
        if self.inbound.length != 0 {
            if transmit(&mut self.inbound)? {
                self.inbound.reset();
                self.status("Peer message saved; ACK transmitted");
            }
            return Ok(());
        }
        if !receive(&mut self.inbound)? {
            return Ok(());
        }
        let r = parse(&self.inbound.rx[..self.inbound.used]).map_err(invalid)?;
        if r.ack {
            return Err(os::INVALID);
        }
        let node = r.node;
        let id = r.id;
        let old_used = self.model.used;
        self.model.receive(node, id, r.text).map_err(invalid)?;
        if let Err(e) = self.save() {
            if !e.committed {
                self.model.used = old_used;
            }
            return Err(e.code);
        }
        self.inbound.length =
            frame(&mut self.inbound.tx, self.model.node, id, "", "", true).map_err(invalid)?;
        self.changed = true;
        messages_log!(
            "messages: accepted node={} id={} records={}",
            node,
            id,
            self.model.used
        );
        Ok(())
    }
    fn outgoing(&mut self, now: u64) -> os::Result<()> {
        if now >= self.outbound.deadline {
            return Err(os::TIMED_OUT);
        }
        if self.outbound.sent < self.outbound.length {
            transmit(&mut self.outbound)?;
            return Ok(());
        }
        if !receive(&mut self.outbound)? {
            return Ok(());
        }
        let r = parse(&self.outbound.rx[..self.outbound.used]).map_err(invalid)?;
        let at = self.outbound.outgoing.ok_or(os::INVALID)?;
        let m = self.model.history[at];
        if !r.ack || r.node != m.peer || r.id != m.id {
            return Err(os::INVALID);
        }
        self.model.ack(r.node, r.id).map_err(invalid)?;
        if let Err(e) = self.save() {
            if !e.committed {
                self.model.history[at] = m;
            }
            return Err(e.code);
        }
        messages_log!("messages: delivered node={} id={}", m.peer, m.id);
        self.outbound.reset();
        self.status("Delivered: peer accepted and saved");
        Ok(())
    }
}
fn transmit(link: &mut Link) -> os::Result<bool> {
    let end = (link.sent + 512).min(link.length);
    let n = link
        .socket
        .as_ref()
        .ok_or(os::NOT_CONNECTED)?
        .send(&link.tx[link.sent..end], IO_MS)?;
    if n == 0 {
        return Err(os::CONNECTION_RESET);
    }
    link.sent += n;
    Ok(link.sent == link.length)
}
fn receive(link: &mut Link) -> os::Result<bool> {
    // Read exactly one header/payload so coalesced frames never overflow scratch.
    let end = frame_length(&link.rx[..link.used])
        .map_err(invalid)?
        .unwrap_or(HEADER);
    if end == link.used {
        return Ok(true);
    }
    match link
        .socket
        .as_ref()
        .ok_or(os::NOT_CONNECTED)?
        .recv(&mut link.rx[link.used..end], 0)
    {
        Ok(0) => Err(os::CONNECTION_RESET),
        Ok(n) => {
            link.used += n;
            Ok(frame_length(&link.rx[..link.used]).map_err(invalid)? == Some(link.used))
        }
        Err(os::WOULD_BLOCK) => Ok(false),
        Err(e) => Err(e),
    }
}
fn token<'a>(s: &mut &'a str) -> os::Result<&'a str> {
    let value = s.trim_start();
    let (head, tail) = value.split_once(' ').unwrap_or((value, ""));
    if head.is_empty() {
        return Err(os::INVALID);
    }
    *s = tail;
    Ok(head)
}
pub fn local_settings(mut s: &str) -> os::Result<(u32, u16, &str)> {
    let node = token(&mut s)?.parse::<u32>().map_err(|_| os::INVALID)?;
    let port = token(&mut s)?.parse::<u16>().map_err(|_| os::INVALID)?;
    s = s.trim();
    if node == 0 || port == 0 || s.is_empty() || s.len() > NAME {
        return Err(os::INVALID);
    }
    let mut valid = Text::<NAME>::EMPTY;
    valid.set(s).map_err(invalid)?;
    Ok((node, port, s))
}
pub fn peer_settings(mut s: &str) -> os::Result<Peer> {
    let node = token(&mut s)?.parse::<u32>().map_err(|_| os::INVALID)?;
    let ip = os::Ipv4::parse(token(&mut s)?)?.0;
    let port = token(&mut s)?.parse::<u16>().map_err(|_| os::INVALID)?;
    let mut name = Text::EMPTY;
    name.set(s.trim()).map_err(invalid)?;
    if node == 0 || port == 0 || name.len == 0 || ip[0] == 0 || ip[0] >= 224 {
        return Err(os::INVALID);
    }
    Ok(Peer {
        node,
        ip,
        port,
        name,
    })
}
