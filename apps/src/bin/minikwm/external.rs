use super::{os, ui, Rect, Row};
use core::fmt::Write;
use minik_gui::{self as gui, Event, Frame, GuardEvent, Header, Op, View};

const QUEUE: usize = 32;
const DEADLINE: u64 = 3000;
const REGISTRY: [(&str, &str); 8] = [
    ("Calculator", "/data/calculator"),
    ("Preview", "/data/preview"),
    ("GUI protocol probe", "/data/gui-probe"),
    ("Office", "/data/office"),
    ("Messages", "/data/messages"),
    ("Text Editor", "/data/text-editor"),
    ("Disk Utility", "/data/disk-utility"),
    ("App Monitor", "/data/app-monitor"),
];
const APPLICATIONS: [usize; 7] = [0, 3, 4, 5, 6, 7, 1];

struct Pages {
    address: u64,
    count: usize,
}
impl Pages {
    fn new(count: usize) -> os::Result<Self> {
        let address = os::memory::reserve(count, os::VM_READ | os::VM_WRITE)?;
        Ok(Self { address, count })
    }
    fn bytes(&self) -> &[u8] {
        unsafe { core::slice::from_raw_parts(self.address as *const u8, self.count * 4096) }
    }
    fn bytes_mut(&mut self) -> &mut [u8] {
        unsafe { core::slice::from_raw_parts_mut(self.address as *mut u8, self.count * 4096) }
    }
}
impl Drop for Pages {
    fn drop(&mut self) {
        os::require(os::memory::unmap(self.address, self.count), "GUI unmap");
    }
}
struct Fd(u64);
impl Drop for Fd {
    fn drop(&mut self) {
        os::require(os::close(self.0), "GUI close descriptor");
    }
}
struct Surface {
    pages: Pages,
    front: usize,
    committed: Option<(u16, u16)>,
    staging: Option<gui::SurfaceTransfer>,
}
impl Surface {
    fn begin(&mut self, b: &[u8]) -> os::Result<()> {
        if self.staging.is_some() {
            return Err(os::INVALID);
        }
        self.staging =
            Some(gui::SurfaceTransfer::new(get16(b, 0), get16(b, 2)).map_err(|_| os::INVALID)?);
        Ok(())
    }
    fn rows(&mut self, b: &[u8]) -> os::Result<()> {
        let (offset, pixels) =
            self.staging
                .as_mut()
                .ok_or(os::INVALID)?
                .rows(b)
                .map_err(|fault| {
                    os::eprintln!("gui: rejected surface rows {:?}", fault);
                    os::INVALID
                })?;
        let offset = (1 - self.front) * 131072 + offset;
        self.pages.bytes_mut()[offset..offset + pixels.len()].copy_from_slice(pixels);
        Ok(())
    }
    fn dimensions(&self) -> os::Result<(u16, u16)> {
        match self.staging {
            Some(s) if s.complete() => Ok(s.dimensions()),
            Some(_) => Err(os::INVALID),
            None => self.committed.ok_or(os::INVALID),
        }
    }
    fn commit(&mut self) {
        if let Some(s) = self.staging.take() {
            self.front = 1 - self.front;
            self.committed = Some(s.dimensions());
        }
    }
}
fn get16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

struct Channel {
    pid: u64,
    input: Fd,
    output: Fd,
    lists: Pages,
    surface: Option<Surface>,
    frame_len: usize,
    frame_damage: gui::Damage,
    header: [u8; gui::HEADER],
    header_len: usize,
    receiving: Option<Header>,
    received: usize,
    generation: u32,
    sequence: u32,
    awaiting: bool,
    started: u64,
    tx: [u8; gui::HEADER + gui::EVENT_SIZE],
    tx_at: usize,
    tx_len: usize,
    queue: [GuardEvent; QUEUE],
    head: usize,
    count: usize,
    view: View,
    committed_view: View,
    closing: bool,
    close_sent: bool,
    reaped: bool,
    guard: gui::CloseGuard,
    ping: bool,
    decision: bool,
    app_exit: bool,
    capabilities: u8,
    paint_requested: bool,
    paint_started: u64,
    rx_started: u64,
}
impl Channel {
    fn launch(command: &str, generation: u32, view: View, now: u64) -> os::Result<Self> {
        let [r, w] = os::pipe()?;
        let child_in = Fd(r);
        let input = Fd(w);
        let [r, w] = os::pipe()?;
        let output = Fd(r);
        let child_out = Fd(w);
        let lists = Pages::new(4)?;
        os::pty::flags(input.0, Some(os::FD_NONBLOCK))?;
        os::pty::flags(output.0, Some(os::FD_NONBLOCK))?;
        // Child descriptors share descriptions: use blocking ends only in the child.
        let pid = os::spawn_io(command, [child_in.0, child_out.0, 2])?;
        drop(child_in);
        drop(child_out);
        os::println!(
            "gui: spawned pid={} generation={} command={}",
            pid,
            generation,
            command
        );
        let mut c = Self {
            pid,
            input,
            output,
            lists,
            surface: None,
            frame_len: 0,
            frame_damage: gui::Damage::new(),
            header: [0; gui::HEADER],
            header_len: 0,
            receiving: None,
            received: 0,
            generation,
            sequence: 0,
            awaiting: false,
            started: now,
            tx: [0; gui::HEADER + gui::EVENT_SIZE],
            tx_at: 0,
            tx_len: 0,
            queue: [GuardEvent::Event(Event::Close); QUEUE],
            head: 0,
            count: 0,
            view,
            committed_view: view,
            closing: false,
            close_sent: false,
            reaped: false,
            guard: gui::CloseGuard::Legacy,
            ping: false,
            decision: false,
            app_exit: false,
            capabilities: 0,
            paint_requested: false,
            paint_started: 0,
            rx_started: 0,
        };
        c.enqueue(Event::Configure(view))?;
        Ok(c)
    }
    fn enqueue(&mut self, event: Event) -> os::Result<()> {
        self.enqueue_guard(GuardEvent::Event(event))
    }
    fn enqueue_guard(&mut self, event: GuardEvent) -> os::Result<()> {
        if self.closing {
            return Ok(());
        }
        if self.count != 0 {
            let last = (self.head + self.count - 1) % QUEUE;
            if matches!(
                (self.queue[last], event),
                (
                    GuardEvent::Event(Event::Pointer { buttons: 0, .. }),
                    GuardEvent::Event(Event::Pointer { buttons: 0, .. })
                )
            ) {
                self.queue[last] = event;
                return Ok(());
            }
            if matches!(
                (self.queue[last], event),
                (
                    GuardEvent::Event(Event::Configure(_)),
                    GuardEvent::Event(Event::Configure(_))
                )
            ) {
                self.queue[last] = event;
                return Ok(());
            }
        }
        if self.count == QUEUE {
            return Err(os::TOO_LARGE);
        }
        self.queue[(self.head + self.count) % QUEUE] = event;
        self.count += 1;
        Ok(())
    }
    fn close(&mut self) -> os::Result<()> {
        if self.guard == gui::CloseGuard::Ready {
            self.enqueue_guard(GuardEvent::CloseRequest)?;
            self.guard = gui::CloseGuard::Queued;
            return Ok(());
        }
        if self.guard != gui::CloseGuard::Legacy {
            return Ok(());
        }
        self.terminal_close()
    }
    fn terminal_close(&mut self) -> os::Result<()> {
        if !self.closing {
            self.enqueue(Event::Close)?;
            self.closing = true;
        }
        Ok(())
    }
    fn begin_credit(&mut self, now: u64) -> os::Result<()> {
        if !self.awaiting
            && self.count == 0
            && self.paint_requested
            && now.saturating_sub(self.paint_started) >= 250
        {
            self.enqueue_guard(GuardEvent::Paint)?;
            self.paint_requested = false;
        }
        if !self.awaiting
            && self.count == 0
            && self.guard == gui::CloseGuard::Waiting
            && now.saturating_sub(self.started) >= 1000
        {
            self.enqueue_guard(GuardEvent::Ping)?;
        }
        if !self.awaiting && self.tx_len == 0 && self.count != 0 {
            let event = self.queue[self.head];
            self.close_sent = matches!(event, GuardEvent::Event(Event::Close));
            self.ping = matches!(event, GuardEvent::Ping);
            if matches!(event, GuardEvent::Paint) {
                self.paint_started = now;
            }
            self.decision = false;
            self.app_exit = matches!(
                event,
                GuardEvent::Event(Event::Key { .. } | Event::Pointer { .. })
            );
            if matches!(event, GuardEvent::CloseRequest) {
                self.guard = gui::CloseGuard::Requested;
            }
            self.head = (self.head + 1) % QUEUE;
            self.count -= 1;
            let (kind, b) = event.encode().map_err(|_| os::INVALID)?;
            self.sequence = self.sequence.checked_add(1).ok_or(os::TOO_LARGE)?;
            let h = Header {
                kind,
                length: gui::EVENT_SIZE as u16,
                generation: self.generation,
                sequence: self.sequence,
            };
            self.tx[..gui::HEADER].copy_from_slice(&h.encode());
            self.tx[gui::HEADER..].copy_from_slice(&b);
            self.tx_len = self.tx.len();
            self.tx_at = 0;
            self.started = now;
            self.awaiting = true;
            if let GuardEvent::Event(Event::Configure(v)) = event {
                self.view = v;
            }
        }
        Ok(())
    }
    fn pump(&mut self, now: u64) -> os::Result<bool> {
        if let Some(status) = os::runtime::wait_poll(self.pid)? {
            self.reaped = true;
            os::println!(
                "gui: reaped pid={} status={} closing={}",
                self.pid,
                status,
                self.closing
            );
            return Err(if self.closing && status == 0 {
                os::BROKEN_PIPE
            } else {
                os::UNAVAILABLE
            });
        }
        if self.tx_len != 0 {
            match os::write_fd(self.input.0, &self.tx[self.tx_at..self.tx_len]) {
                Ok(0) => return Err(os::BROKEN_PIPE),
                Ok(n) => {
                    self.tx_at += n;
                    if self.tx_at == self.tx_len {
                        self.tx_len = 0;
                    }
                }
                Err(os::WOULD_BLOCK) => (),
                Err(e) => return Err(e),
            }
        }
        // At most four read syscalls and 4096 payload bytes per desktop iteration.
        let mut budget = 4096;
        for _ in 0..4 {
            if self.receiving.is_none() {
                match os::read(self.output.0, &mut self.header[self.header_len..]) {
                    Ok(0) => return Err(os::BROKEN_PIPE),
                    Ok(n) => {
                        if self.header_len == 0 {
                            self.rx_started = now;
                        }
                        self.header_len += n;
                    }
                    Err(os::WOULD_BLOCK) => break,
                    Err(e) => return Err(e),
                }
                if self.header_len != gui::HEADER {
                    continue;
                }
                let h = Header::decode(&self.header).map_err(|fault| {
                    os::eprintln!("gui: rejected header pid={} {:?}", self.pid, fault);
                    os::INVALID
                })?;
                if h.kind == gui::INVALIDATE {
                    if self.capabilities & gui::CAP_ASYNC_PAINT == 0
                        || self.closing
                        || h.generation != self.generation
                        || !(h.sequence == self.sequence
                            || (self.awaiting && h.sequence.checked_add(1) == Some(self.sequence)))
                    {
                        return Err(os::INVALID);
                    }
                } else {
                    if !self.awaiting || self.tx_len != 0 || self.close_sent {
                        return Err(os::INVALID);
                    }
                    h.reply(self.generation, self.sequence).map_err(|fault| {
                        os::eprintln!("gui: rejected ownership pid={} {:?}", self.pid, fault);
                        os::INVALID
                    })?;
                }
                self.receiving = Some(h);
                self.received = 0;
                continue;
            }
            let h = self.receiving.ok_or(os::INVALID)?;
            let end = (self.received + budget).min(h.length as usize);
            if self.received != h.length as usize {
                match os::read(
                    self.output.0,
                    &mut self.lists.bytes_mut()[self.received..end],
                ) {
                    Ok(0) => return Err(os::BROKEN_PIPE),
                    Ok(n) => {
                        self.received += n;
                        budget -= n;
                    }
                    Err(os::WOULD_BLOCK) => break,
                    Err(e) => return Err(e),
                }
            }
            if self.received == h.length as usize {
                let b = &self.lists.bytes()[..self.received];
                match h.kind {
                    gui::CAPABILITIES => {
                        if self.sequence != 1 || self.capabilities != 0 || !(1..=3).contains(&b[0])
                        {
                            return Err(os::INVALID);
                        }
                        self.capabilities = b[0];
                        if self.capabilities & gui::CAP_CLOSE_GUARD != 0 {
                            self.guard = gui::CloseGuard::Ready;
                        }
                        self.enqueue_guard(GuardEvent::Ping)?;
                        os::println!("gui: close guard pid={}", self.pid);
                    }
                    gui::CLOSE_DECISION => {
                        if self.decision || self.ping {
                            return Err(os::INVALID);
                        }
                        let decision = gui::CloseDecision::decode(b[0]).map_err(|_| os::INVALID)?;
                        if self.guard == gui::CloseGuard::Ready
                            && self.app_exit
                            && decision == gui::CloseDecision::Accept
                        {
                            self.guard = gui::CloseGuard::Requested;
                        }
                        self.guard.decide(decision).map_err(|_| os::INVALID)?;
                        self.decision = true;
                        os::println!("gui: close decision pid={} {:?}", self.pid, decision);
                        if decision == gui::CloseDecision::Accept {
                            self.head = 0;
                            self.count = 0;
                            self.terminal_close()?;
                            self.awaiting = false;
                        }
                    }
                    gui::ALIVE => {
                        if !self.ping || b != [1] {
                            return Err(os::INVALID);
                        }
                        self.awaiting = false;
                        os::println!("gui: alive pid={}", self.pid);
                    }
                    gui::INVALIDATE => {
                        if b != [1] {
                            return Err(os::INVALID);
                        }
                        self.paint_requested = true;
                    }
                    gui::SURFACE_BEGIN => {
                        let w = get16(b, 0);
                        let h = get16(b, 2);
                        if w == 0 || h == 0 || w > gui::MAX_SURFACE || h > gui::MAX_SURFACE {
                            return Err(os::INVALID);
                        }
                        if self.surface.is_none() {
                            self.surface = Some(Surface {
                                pages: Pages::new(64)?,
                                front: 0,
                                committed: None,
                                staging: None,
                            });
                        }
                        self.surface.as_mut().ok_or(os::INVALID)?.begin(b)?;
                    }
                    gui::SURFACE_ROWS => self.surface.as_mut().ok_or(os::INVALID)?.rows(b)?,
                    gui::FRAME => {
                        if self.guard == gui::CloseGuard::Requested {
                            return Err(os::INVALID);
                        }
                        let frame = Frame::validate(b, self.view).map_err(|fault| {
                            os::eprintln!("gui: rejected frame pid={} {:?}", self.pid, fault);
                            os::INVALID
                        })?;
                        let mut references = 0;
                        for op in frame.ops() {
                            if let Op::Surface(r) = op.map_err(|_| os::INVALID)? {
                                references += 1;
                                if references > 1
                                    || self.surface.as_ref().ok_or(os::INVALID)?.dimensions()?
                                        != (r.w, r.h)
                                {
                                    return Err(os::INVALID);
                                }
                            }
                        }
                        if self.surface.as_ref().is_some_and(|s| s.staging.is_some())
                            && references != 1
                        {
                            return Err(os::INVALID);
                        }
                        let previous = if self.frame_len == 0 {
                            None
                        } else {
                            Some(
                                Frame::validate(
                                    &self.lists.bytes()
                                        [gui::MAX_FRAME..gui::MAX_FRAME + self.frame_len],
                                    self.committed_view,
                                )
                                .expect("validated retained GUI frame"),
                            )
                        };
                        let damage = frame.damage(previous.as_ref());
                        let changed = !damage.regions().is_empty();
                        self.frame_damage = damage;
                        if let Some(surface) = &mut self.surface {
                            surface.commit();
                        }
                        let len = self.received;
                        self.lists.bytes_mut().copy_within(0..len, gui::MAX_FRAME);
                        self.frame_len = len;
                        self.committed_view = self.view;
                        self.awaiting = false;
                        self.receiving = None;
                        self.header_len = 0;
                        os::println!(
                            "gui: frame pid={} sequence={} bytes={} latency-ms={} repaint={}",
                            self.pid,
                            self.sequence,
                            len,
                            now.saturating_sub(self.started),
                            changed
                        );
                        return Ok(changed);
                    }
                    gui::ERROR => {
                        if !b.iter().all(|c| (32..=126).contains(c)) {
                            return Err(os::INVALID);
                        }
                        os::eprintln!(
                            "gui: client error pid={} {}",
                            self.pid,
                            core::str::from_utf8(b).map_err(|_| os::INVALID)?
                        );
                        return Err(os::UNAVAILABLE);
                    }
                    _ => return Err(os::INVALID),
                }
                self.receiving = None;
                self.header_len = 0;
            }
            if budget == 0 {
                break;
            }
        }
        // A complete queued reply must survive time spent painting the desktop.
        if (self.awaiting || self.close_sent) && now.saturating_sub(self.started) > DEADLINE {
            return Err(os::TIMED_OUT);
        }
        if !self.awaiting && self.header_len != 0 && now.saturating_sub(self.rx_started) > DEADLINE
        {
            return Err(os::TIMED_OUT);
        }
        Ok(false)
    }
}
impl Drop for Channel {
    fn drop(&mut self) {
        if !self.reaped {
            match os::runtime::kill(self.pid) {
                Ok(()) => (),
                Err(os::NO_PROCESS) => os::eprintln!("gui: exited before kill pid={}", self.pid),
                Err(error) => os::require(Err::<(), _>(error), "GUI kill"),
            }
            let status = os::require(os::wait(self.pid), "GUI reap");
            self.reaped = true;
            os::println!(
                "gui: reaped pid={} status={} closing={}",
                self.pid,
                status,
                self.closing
            );
        }
    }
}

pub struct Host {
    channel: Option<Channel>,
    rect: Rect,
    focused: bool,
    light: bool,
    hidden: bool,
    dragging: bool,
    resizing: bool,
    index: usize,
    probe_command: &'static str,
    generation: u32,
    pub panel: bool,
    status: os::buffer::Buffer<96>,
    baseline: Option<(os::MemoryInfo, usize)>,
    quit_pending: bool,
}
impl Host {
    pub fn new() -> Self {
        Self {
            channel: None,
            rect: Rect {
                x: 440,
                y: 96,
                w: 362,
                h: 521,
            },
            focused: false,
            light: false,
            hidden: false,
            dragging: false,
            resizing: false,
            index: 0,
            probe_command: "/data/gui-probe",
            generation: 0,
            panel: false,
            status: os::buffer::Buffer::default(),
            baseline: None,
            quit_pending: false,
        }
    }
    fn view(&self, scale: i32, light: bool) -> View {
        View {
            width: (self.rect.w - 2) as u16,
            height: (self.rect.h - 41) as u16,
            scale: scale as u8,
            light,
            focused: self.focused,
        }
    }
    pub fn launch(&mut self, index: usize, scale: i32, light: bool) -> os::Result<()> {
        self.launch_command(index, None, scale, light)
    }
    pub fn open_pdf(&mut self, path: &str, scale: i32, light: bool) -> os::Result<()> {
        let command = minik_apps::desktop::preview_command(path).map_err(|_| os::INVALID)?;
        self.launch_command(1, Some(command.as_str()), scale, light)
    }
    fn launch_command(
        &mut self,
        index: usize,
        command: Option<&str>,
        scale: i32,
        light: bool,
    ) -> os::Result<()> {
        if index >= REGISTRY.len() {
            return Err(os::INVALID);
        }
        if self.channel.is_some() {
            if self.channel.as_ref().is_some_and(|c| c.closing) {
                return Err(os::BUSY);
            }
            if self.index != index || command.is_some() {
                return Err(os::BUSY);
            }
            self.hidden = false;
            self.focused = true;
            return self.configure(scale, light);
        }
        self.index = index;
        self.rect.w = if index == 1 { 482 } else { 362 };
        self.rect.h = if index == 1 { 481 } else { 521 };
        if index >= 3 {
            self.rect = Rect {
                x: 160,
                y: 60,
                w: 802,
                h: 641,
            };
        }
        if index == 3 {
            self.rect.w = 982;
            self.rect.h = 681;
        }
        self.focused = true;
        self.hidden = false;
        self.generation = self.generation.checked_add(1).ok_or(os::TOO_LARGE)?;
        self.baseline = Some((os::memory_info()?, os::pty::count()?));
        self.channel = Some(Channel::launch(
            if let Some(command) = command {
                command
            } else if index == 2 {
                self.probe_command
            } else {
                REGISTRY[index].1
            },
            self.generation,
            self.view(scale, light),
            os::monotonic_ms()?,
        )?);
        self.panel = false;
        Ok(())
    }
    pub fn startup(&mut self, args: &str, scale: i32, light: bool) {
        if let Some(mode) = args
            .split_whitespace()
            .skip_while(|s| *s != "--probe-mode")
            .nth(1)
        {
            self.probe_command = match mode {
                "oversized" => "/data/gui-probe --oversized",
                "truncated" => "/data/gui-probe --truncated",
                "malformed" => "/data/gui-probe --malformed",
                "fault" => "/data/gui-probe --fault",
                "stale" => "/data/gui-probe --stale",
                "version" => "/data/gui-probe --version",
                "surface" => "/data/gui-probe --surface",
                "guard" => "/data/gui-probe --close-guard",
                "guard-post-accept" => "/data/gui-probe --close-guard --post-accept",
                "async" => "/data/gui-probe --close-guard --async",
                "legacy" => "/data/legacy-probe",
                "guard-fault" => "/data/gui-probe --close-guard --close-fault",
                "guard-hang" => "/data/gui-probe --close-guard --close-hang",
                "guard-bad" => "/data/gui-probe --close-guard --close-bad",
                "guard-ping-hang" => "/data/gui-probe --close-guard --ping-hang",
                _ => {
                    self.failure(os::INVALID);
                    return;
                }
            };
        }
        if let Some(name) = args.split_whitespace().skip_while(|s| *s != "--gui").nth(1) {
            let index = match name {
                "calculator" => 0,
                "preview" => 1,
                "probe" => 2,
                "office" => 3,
                "messages" => 4,
                "text-editor" => 5,
                "disk-utility" => 6,
                "app-monitor" => 7,
                _ => {
                    self.failure(os::INVALID);
                    return;
                }
            };
            if let Err(e) = self.launch(index, scale, light) {
                self.failure(e);
            }
        }
    }
    fn failure(&mut self, error: i64) {
        self.quit_pending = self.quit_pending
            && self
                .channel
                .as_ref()
                .is_some_and(|c| c.closing && c.guard == gui::CloseGuard::Accepted);
        os::eprintln!("gui: {} ({})", os::error_message(error), error);
        self.channel = None;
        self.reclaim();
        self.status.clear();
        let _ = write!(
            self.status,
            "{}: {} ({})",
            REGISTRY[self.index].0,
            os::error_message(error),
            error
        );
        self.panel = true;
        self.focused = false;
    }
    fn reclaim(&mut self) {
        if let Some((before, fds)) = self.baseline.take() {
            match (os::memory_info(), os::pty::count()) {
                (Ok(after), Ok(current_fds)) => os::println!(
                    "gui: reclaim baseline-free={} actual-free={} baseline-processes={} actual-processes={} baseline-fds={} actual-fds={}",
                    before.free_pages, after.free_pages, before.processes, after.processes, fds, current_fds),
                (Err(e), _) | (_, Err(e)) => os::eprintln!("gui: reclaim measurement failed ({})", e),
            }
        }
    }
    pub fn configure(&mut self, scale: i32, light: bool) -> os::Result<()> {
        self.light = light;
        let view = self.view(scale, light);
        if let Some(c) = &mut self.channel {
            c.enqueue(Event::Configure(view))?;
        }
        Ok(())
    }
    pub fn theme(&mut self, scale: i32, light: bool) {
        if self.light != light {
            if let Err(e) = self.configure(scale, light) {
                self.failure(e);
            }
        }
    }
    pub fn damage(&self, width: i32) -> Rect {
        let window = if self.channel.is_some() && !self.hidden {
            self.rect
        } else {
            Rect {
                x: 0,
                y: 0,
                w: 1,
                h: 1,
            }
        };
        if self.panel {
            window.union(panel_rect(width))
        } else {
            window
        }
    }
    pub fn visual_state(&self) -> (Rect, bool, bool, bool, bool) {
        (
            self.rect,
            self.focused,
            self.hidden,
            self.panel,
            self.channel.is_some(),
        )
    }
    pub fn frame_damage(&self) -> impl Iterator<Item = Rect> + '_ {
        self.channel
            .iter()
            .filter(|_| !self.hidden)
            .flat_map(|channel| {
                channel.frame_damage.regions().iter().map(|area| Rect {
                    x: self.rect.x + 1 + i32::from(area.x),
                    y: self.rect.y + 40 + i32::from(area.y),
                    w: i32::from(area.w),
                    h: i32::from(area.h),
                })
            })
    }
    pub fn owns_input(&self) -> bool {
        self.panel || (self.channel.is_some() && self.focused && !self.hidden)
    }
    pub fn modal(&self) -> bool {
        self.channel.as_ref().is_some_and(|channel| {
            !matches!(
                channel.guard,
                gui::CloseGuard::Legacy | gui::CloseGuard::Ready
            )
        })
    }
    pub fn request_quit(&mut self) -> bool {
        let Some(c) = &mut self.channel else {
            return true;
        };
        if c.guard == gui::CloseGuard::Legacy {
            return true;
        }
        self.quit_pending = true;
        let focus = !self.focused || self.hidden;
        self.hidden = false;
        self.focused = true;
        if let Err(e) = (if focus {
            c.enqueue(Event::Focus(true))
        } else {
            Ok(())
        })
        .and_then(|_| c.close())
        {
            self.failure(e);
        }
        false
    }
    pub fn quit_ready(&self) -> bool {
        self.quit_pending && self.channel.is_none()
    }
    pub fn begin_credit(&mut self, now: u64) -> bool {
        if let Some(c) = &mut self.channel {
            if let Err(error) = c.begin_credit(now) {
                self.failure(error);
                return true;
            }
        }
        false
    }
    pub fn pump(&mut self, now: u64) -> bool {
        let Some(c) = &mut self.channel else {
            return false;
        };
        match c.pump(now) {
            Ok(changed) => {
                if c.guard == gui::CloseGuard::Ready {
                    self.quit_pending = false;
                }
                changed
            }
            Err(os::BROKEN_PIPE) if c.closing => {
                self.channel = None;
                self.reclaim();
                self.focused = false;
                true
            }
            Err(e) => {
                self.failure(e);
                true
            }
        }
    }
    pub fn key(&mut self, scan: u64, bytes: &[u8], scale: i32, light: bool) -> bool {
        if scan == 65 {
            self.panel = !self.panel;
            return true;
        }
        if scan == 64 && self.channel.is_some() {
            self.focused = !self.focused || self.hidden;
            self.hidden = false;
            let value = self.focused;
            if let Some(c) = &mut self.channel {
                if let Err(e) = c.enqueue(Event::Focus(value)) {
                    self.failure(e);
                }
            }
            return true;
        }
        if self.panel {
            if scan & 128 == 0 {
                match bytes {
                    [digit] if (b'1'..=b'9').contains(digit)
                        && usize::from(*digit - b'1') < APPLICATIONS.len() => {
                        let index = APPLICATIONS[(bytes[0] - b'1') as usize];
                        if let Err(e) = self.launch(index, scale, light) {
                            self.failure(e);
                        }
                    }
                    [27] => self.panel = false,
                    _ => (),
                }
            }
            return true;
        }
        if self.focused && !self.hidden {
            if let Some(c) = &mut self.channel {
                let mut key = [0; 8];
                key[..bytes.len()].copy_from_slice(bytes);
                if let Err(e) = c.enqueue(Event::Key {
                    scan: scan as u32,
                    bytes: key,
                    length: bytes.len() as u8,
                }) {
                    self.failure(e);
                }
                return true;
            }
        }
        false
    }
    pub fn captures(&self, x: i32, y: i32) -> bool {
        self.panel
            || self.dragging
            || self.resizing
            || (self.channel.is_some() && !self.hidden && self.rect.contains(x, y))
    }
    pub fn input_ready(&self) -> bool {
        !self.focused
            || self.hidden
            || self.panel
            || self
                .channel
                .as_ref()
                .is_none_or(|c| c.closing || c.count < QUEUE)
    }
    pub fn unfocus(&mut self) {
        if self.focused {
            self.focused = false;
            if let Some(c) = &mut self.channel {
                if let Err(e) = c.enqueue(Event::Focus(false)) {
                    self.failure(e);
                }
            }
        }
    }
    pub fn pointer(
        &mut self,
        x: i32,
        y: i32,
        dx: i32,
        dy: i32,
        buttons: u64,
        previous: u64,
        width: i32,
        height: i32,
        scale: i32,
        light: bool,
    ) {
        let press = buttons & 1 != 0 && previous & 1 == 0;
        if self.panel {
            if press {
                let p = panel_rect(width);
                for (position, &index) in APPLICATIONS.iter().enumerate() {
                    if (Rect {
                        x: p.x + 16,
                        y: p.y + 48 + position as i32 * 38,
                        w: p.w - 32,
                        h: 32,
                    })
                    .contains(x, y)
                    {
                        if let Err(e) = self.launch(index, scale, light) {
                            self.failure(e);
                        }
                        break;
                    }
                }
            }
            return;
        }
        if press {
            if !self.focused {
                if let Some(c) = &mut self.channel {
                    if let Err(e) = c.enqueue(Event::Focus(true)) {
                        self.failure(e);
                        return;
                    }
                }
            }
            self.focused = true;
            if y < self.rect.y + 40 {
                if x < self.rect.x + 32 {
                    if let Some(c) = &mut self.channel {
                        if let Err(e) = c.close() {
                            self.failure(e);
                        }
                    }
                    return;
                } else if x < self.rect.x + 54 {
                    self.hidden = true;
                    self.unfocus();
                    return;
                }
                self.dragging = true;
            } else if x >= self.rect.x + self.rect.w - 16 && y >= self.rect.y + self.rect.h - 16 {
                self.resizing = true;
            }
        }
        if buttons & 1 == 0 {
            self.dragging = false;
            self.resizing = false;
        }
        if self.dragging {
            self.rect.x = (self.rect.x + dx).clamp(0, width - self.rect.w);
            self.rect.y = (self.rect.y + dy).clamp(40, height - self.rect.h - 40);
        } else if self.resizing {
            self.rect.w = (self.rect.w + dx).clamp(322, (width - self.rect.x).min(1282));
            self.rect.h = (self.rect.h + dy).clamp(281, (height - self.rect.y - 40).min(841));
            if let Err(e) = self.configure(scale, light) {
                self.failure(e);
            }
        } else {
            let r = self.rect;
            if x > r.x && x < r.x + r.w - 1 && y >= r.y + 40 && y < r.y + r.h - 1 {
                if let Some(c) = &mut self.channel {
                    if let Err(e) = c.enqueue(Event::Pointer {
                        x: (x - r.x - 1) as u16,
                        y: (y - r.y - 40) as u16,
                        buttons: buttons as u8,
                    }) {
                        self.failure(e);
                    }
                }
            }
        }
    }
    pub fn frame(&self) -> Option<Frame<'_>> {
        self.channel
            .as_ref()
            .filter(|c| !self.hidden && c.frame_len != 0)
            .map(|c| {
                Frame::validate(
                    &c.lists.bytes()[gui::MAX_FRAME..gui::MAX_FRAME + c.frame_len],
                    c.committed_view,
                )
                .expect("validated retained GUI frame")
            })
    }
    pub fn draw(&self, row: &mut Row<'_>, width: i32, frame: Option<&Frame<'_>>) {
        if let Some(c) = &self.channel {
            if !self.hidden {
                let r = self.rect;
                row.rounded(r, 10, 0x363740, 255);
                row.text(r.x + 88, r.y + 9, REGISTRY[self.index].0, 0xffffff);
                row.circle(r.x + 20, r.y + 20, 6, 0xff665d);
                row.circle(r.x + 42, r.y + 20, 6, 0xeeb94b);
                row.client(r, |row| {
                    let origin = (r.x + 1, r.y + 40);
                    let rect = |b: gui::Box2| Rect {
                        x: origin.0 + i32::from(b.x),
                        y: origin.1 + i32::from(b.y),
                        w: i32::from(b.w),
                        h: i32::from(b.h),
                    };
                    if c.frame_len == 0 {
                        row.rect(
                            Rect {
                                x: origin.0,
                                y: origin.1,
                                w: r.w - 2,
                                h: r.h - 41,
                            },
                            0x202127,
                        );
                        row.sized_text(
                            origin.0 + 12,
                            origin.1 + 20,
                            "Waiting for native client",
                            0xffffff,
                            12,
                        );
                        return;
                    }
                    let frame = frame.expect("validated GUI frame for this repaint");
                    row.rect(
                        Rect {
                            x: origin.0,
                            y: origin.1,
                            w: r.w - 2,
                            h: r.h - 41,
                        },
                        frame.background,
                    );
                    for op in frame.ops() {
                        match op.expect("validated GUI operation") {
                            Op::Rect(b, color) => row.rect(rect(b), color),
                            Op::Rounded(b, color, radius) => {
                                row.rounded(rect(b), i32::from(radius), color, 255)
                            }
                            Op::Line {
                                x0,
                                y0,
                                x1,
                                y1,
                                color,
                            } => row.line(
                                (origin.0 + i32::from(x0), origin.1 + i32::from(y0)),
                                (origin.0 + i32::from(x1), origin.1 + i32::from(y1)),
                                color,
                            ),
                            Op::Text {
                                x,
                                y,
                                color,
                                size,
                                text,
                            } => row.sized_text(
                                origin.0 + i32::from(x),
                                origin.1 + i32::from(y),
                                text,
                                color,
                                u16::from(size),
                            ),
                            Op::Tile(b, bytes) => tile(row, rect(b), bytes),
                            Op::Surface(b) => {
                                let s = c.surface.as_ref().expect("validated GUI surface");
                                tile(
                                    row,
                                    rect(b),
                                    &s.pages.bytes()[s.front * 131072
                                        ..s.front * 131072
                                            + usize::from(b.w) * usize::from(b.h) * 2],
                                );
                            }
                        }
                    }
                });
                row.rect(
                    Rect {
                        x: r.x + r.w - 12,
                        y: r.y + r.h - 12,
                        w: 8,
                        h: 8,
                    },
                    0x8793ae,
                );
            }
        }
        if self.panel {
            let p = panel_rect(width);
            row.rounded(p, 12, 0x292a32, 255);
            row.text(p.x + 16, p.y + 12, "Modular applications / F7", 0xffffff);
            for (position, &index) in APPLICATIONS.iter().enumerate() {
                row.sized_text(p.x + 20, p.y + 56 + position as i32 * 38, REGISTRY[index].0, 0xffffff, 16);
            }
            row.sized_text(p.x + 16, p.y + p.h - 28, self.status.text(), 0xffa891, 8);
        }
    }
}
fn panel_rect(width: i32) -> Rect {
    Rect {
        x: width / 2 - 180,
        y: 140,
        w: 360,
        h: 94 + APPLICATIONS.len() as i32 * 38,
    }
}
fn tile(row: &mut Row<'_>, r: Rect, bytes: &[u8]) {
    if row.y < r.y || row.y >= r.y + r.h {
        return;
    }
    let y = (row.y - r.y) as usize;
    for x in r.x.max(row.x / row.scale)
        ..(r.x + r.w).min((row.x + row.pixels.len() as i32 + row.scale - 1) / row.scale)
    {
        let at = (y * r.w as usize + (x - r.x) as usize) * 2;
        row.alpha(x, ui::rgb565(get16(bytes, at)), 255);
    }
}
