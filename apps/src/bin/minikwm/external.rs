use super::{os, App, Desktop, NativeModel, Rect, Row};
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

struct ReadBudget {
    calls: usize,
    bytes: usize,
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
            } else if let GuardEvent::Event(Event::Focus(focused)) = event {
                self.view.focused = focused;
            }
        }
        Ok(())
    }
    fn pump(&mut self, now: u64, budget: &mut ReadBudget, trace: bool) -> os::Result<bool> {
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
        while budget.calls != 0 && budget.bytes != 0 {
            budget.calls -= 1;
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
            let end = (self.received + budget.bytes).min(h.length as usize);
            if self.received != h.length as usize {
                match os::read(
                    self.output.0,
                    &mut self.lists.bytes_mut()[self.received..end],
                ) {
                    Ok(0) => return Err(os::BROKEN_PIPE),
                    Ok(n) => {
                        self.received += n;
                        budget.bytes -= n;
                    }
                    Err(os::WOULD_BLOCK) => break,
                    Err(e) => return Err(e),
                }
            }
            if self.received == h.length as usize {
                let b = &self.lists.bytes()[..self.received];
                match h.kind {
                    gui::CAPABILITIES => {
                        if self.sequence != 1 || self.capabilities != 0
                            || b[0] == 0 || b[0] & !gui::KNOWN_CAPABILITIES != 0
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
                        let dimensions = self.surface.as_ref().map(Surface::dimensions).transpose()?;
                        let reference = frame.validate_surface(self.capabilities, dimensions)
                            .map_err(|_| os::INVALID)?;
                        if self.surface.as_ref().is_some_and(|s| s.staging.is_some())
                            && !reference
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
                        let surface_updated = self.surface.as_ref()
                            .is_some_and(|s| s.staging.is_some_and(|staging| staging.complete()));
                        let damage = frame.damage_with_surface_update(previous.as_ref(), surface_updated);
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
                        if trace {
                            os::println!(
                                "wm: commit pid={} generation={} sequence={} surface-new={} damage-count={} damage={}",
                                self.pid, h.generation, h.sequence, surface_updated,
                                self.frame_damage.regions().len(),
                                minik_apps::paint_trace::Regions(self.frame_damage.regions())
                            );
                        }
                        os::println!(
                            "gui: frame pid={} sequence={} bytes={} latency-ms={} repaint={} focused={}",
                            self.pid,
                            self.sequence,
                            len,
                            now.saturating_sub(self.started),
                            changed,
                            self.view.focused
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
            if budget.bytes == 0 {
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

const APPS: [App; REGISTRY.len()] = [
    App::Calculator,
    App::Preview,
    App::Welcome,
    App::Office,
    App::Messages,
    App::TextEditor,
    App::DiskUtility,
    App::AppMonitor,
];

pub struct Host {
    channels: [Option<NativeModel<Channel>>; REGISTRY.len()],
    configured: [Option<View>; REGISTRY.len()],
    baselines: [Option<(os::MemoryInfo, usize)>; REGISTRY.len()],
    generation: u32,
    cursor: usize,
    resizing: Option<usize>,
    probe_command: &'static str,
    pub panel: bool,
    status: os::buffer::Buffer<96>,
    quitting: bool,
    closing: Option<usize>,
}
impl Host {
    pub fn new() -> Self {
        Self {
            channels: core::array::from_fn(|_| None),
            configured: [None; REGISTRY.len()],
            baselines: core::array::from_fn(|_| None),
            generation: 0,
            cursor: 0,
            resizing: None,
            probe_command: "/data/gui-probe",
            panel: false,
            status: os::buffer::Buffer::default(),
            quitting: false,
            closing: None,
        }
    }
    pub fn slot(&self, id: usize) -> Option<usize> {
        APPS.iter()
            .position(|app| app.window_id() == id)
            .filter(|index| self.channels[*index].is_some())
    }
    pub fn trace(&self, desktop: &Desktop) {
        os::println!(
            "windows: desktop-bytes={} host-bytes={} channel-bytes={} channel-pages={} slots={} clients={} read-calls=4 payload-bytes=4096",
            core::mem::size_of::<Desktop>(), core::mem::size_of::<Self>(),
            core::mem::size_of::<Channel>(), core::mem::size_of::<Channel>().div_ceil(os::PAGE_SIZE),
            desktop.apps.len(), self.channels.iter().flatten().count()
        );
        for (z, id) in desktop.order.iter().copied().enumerate() {
            if !desktop.opened[id] {
                continue;
            }
            let r = desktop.windows[id];
            let identity = self
                .slot(id)
                .and_then(|index| self.channels[index].as_ref());
            os::println!(
                "window: z={} id={} app={} space={} hidden={} focused={} rect={},{},{},{} pid={} generation={}",
                z, id, desktop.apps[id].title(), desktop.spaces[id] + 1,
                desktop.hidden[id], desktop.active() == Some(id), r.x, r.y, r.w, r.h,
                identity.map_or(0, |channel| channel.pid),
                identity.map_or(0, |channel| channel.generation)
            );
        }
    }
    fn view(desktop: &Desktop, index: usize, scale: i32, light: bool) -> View {
        let id = APPS[index].window_id();
        let rect = desktop.windows[id];
        View {
            width: (rect.w - 2) as u16,
            height: (rect.h - 41) as u16,
            scale: scale as u8,
            light,
            focused: desktop.active() == Some(id),
        }
    }
    pub fn launch(
        &mut self,
        index: usize,
        scale: i32,
        light: bool,
        desktop: &mut Desktop,
    ) -> os::Result<()> {
        self.launch_command(index, None, scale, light, desktop)
    }
    pub fn open_pdf(
        &mut self,
        path: &str,
        scale: i32,
        light: bool,
        desktop: &mut Desktop,
    ) -> os::Result<()> {
        let command = minik_apps::desktop::preview_command(path).map_err(|_| os::INVALID)?;
        self.launch_command(1, Some(command.as_str()), scale, light, desktop)
    }
    fn launch_command(
        &mut self,
        index: usize,
        command: Option<&str>,
        scale: i32,
        light: bool,
        desktop: &mut Desktop,
    ) -> os::Result<()> {
        let app = *APPS.get(index).ok_or(os::INVALID)?;
        let id = app.window_id();
        if let Some(channel) = &self.channels[index] {
            if channel.closing || command.is_some() {
                return Err(os::BUSY);
            }
            desktop.focus(id);
            self.panel = false;
            return Ok(());
        }
        let rect = if index == 3 {
            Rect {
                x: 160,
                y: 60,
                w: 982,
                h: 681,
            }
        } else if index >= 3 {
            Rect {
                x: 160,
                y: 60,
                w: 802,
                h: 641,
            }
        } else if index == 1 {
            Rect {
                x: 440,
                y: 96,
                w: 482,
                h: 481,
            }
        } else {
            Rect {
                x: 440,
                y: 96,
                w: 362,
                h: 521,
            }
        };
        let generation = self.generation.checked_add(1).ok_or(os::TOO_LARGE)?;
        let baseline = (os::memory_info()?, os::pty::count()?);
        let view = View {
            width: (rect.w - 2) as u16,
            height: (rect.h - 41) as u16,
            scale: scale as u8,
            light,
            focused: true,
        };
        let channel = NativeModel::new(Channel::launch(
            command.unwrap_or(if index == 2 {
                self.probe_command
            } else {
                REGISTRY[index].1
            }),
            generation,
            view,
            os::monotonic_ms()?,
        )?)?;
        self.channels[index] = Some(channel);
        self.configured[index] = Some(view);
        self.baselines[index] = Some(baseline);
        self.generation = generation;
        desktop.windows[id] = rect;
        desktop.open_app(id, app);
        self.panel = false;
        Ok(())
    }
    pub fn startup(&mut self, args: &str, scale: i32, light: bool, desktop: &mut Desktop) {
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
                    self.launch_error(2, os::INVALID);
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
                    self.launch_error(2, os::INVALID);
                    return;
                }
            };
            if let Err(error) = self.launch(index, scale, light, desktop) {
                self.launch_error(index, error);
            }
        }
    }
    fn launch_error(&mut self, index: usize, error: i64) {
        os::eprintln!(
            "gui: {}: {} ({})",
            REGISTRY[index].0,
            os::error_message(error),
            error
        );
        self.status.clear();
        let _ = write!(
            self.status,
            "{}: {} ({})",
            REGISTRY[index].0,
            os::error_message(error),
            error
        );
        self.panel = true;
    }
    fn retire(&mut self, index: usize, desktop: &mut Desktop) {
        self.channels[index] = None;
        self.configured[index] = None;
        desktop.close(APPS[index].window_id());
        if self.resizing == Some(index) {
            self.resizing = None;
        }
        if let Some((before, fds)) = self.baselines[index].take() {
            match (os::memory_info(), os::pty::count()) {
                (Ok(after), Ok(current_fds)) => os::println!(
                    "gui: reclaim baseline-free={} actual-free={} baseline-processes={} actual-processes={} baseline-fds={} actual-fds={}",
                    before.free_pages, after.free_pages, before.processes, after.processes, fds, current_fds),
                (Err(error), _) | (_, Err(error)) => os::eprintln!("gui: reclaim measurement failed ({})", error),
            }
        }
    }
    fn failure(&mut self, index: usize, error: i64, desktop: &mut Desktop) {
        if self.closing == Some(index) {
            self.quitting &= self.channels[index]
                .as_ref()
                .is_some_and(|c| c.guard == gui::CloseGuard::Accepted);
            self.closing = None;
        }
        self.retire(index, desktop);
        self.launch_error(index, error);
    }
    pub fn sync(&mut self, desktop: &mut Desktop, scale: i32, light: bool) -> bool {
        let mut ready = true;
        for index in 0..REGISTRY.len() {
            if self.channels[index].is_none() {
                continue;
            }
            let view = Self::view(desktop, index, scale, light);
            if self.configured[index] == Some(view) {
                continue;
            }
            let channel = self.channels[index].as_mut().expect("live GUI");
            if channel.closing {
                continue;
            }
            if channel.count == QUEUE {
                ready = false;
                continue;
            }
            let previous = self.configured[index].expect("configured GUI");
            let event = if previous.width == view.width
                && previous.height == view.height
                && previous.scale == view.scale
                && previous.light == view.light
            {
                Event::Focus(view.focused)
            } else {
                Event::Configure(view)
            };
            match channel.enqueue(event) {
                Ok(()) => self.configured[index] = Some(view),
                Err(error) => self.failure(index, error, desktop),
            }
        }
        ready
    }
    pub fn theme(&mut self, scale: i32, light: bool, desktop: &mut Desktop) {
        self.sync(desktop, scale, light);
    }
    pub fn damage(&self, width: i32, desktop: &Desktop) -> Rect {
        let mut area = Rect {
            x: 0,
            y: 0,
            w: 1,
            h: 1,
        };
        for (index, app) in APPS.iter().enumerate() {
            if self.channels[index].is_some() && desktop.visible(app.window_id()) {
                area = area.union(desktop.windows[app.window_id()]);
            }
        }
        if self.panel {
            area = area.union(panel_rect(width));
        }
        area
    }
    pub fn visual_state(
        &self,
        desktop: &Desktop,
    ) -> (bool, [(Rect, bool, bool, bool); REGISTRY.len()]) {
        (
            self.panel,
            core::array::from_fn(|index| {
                let id = APPS[index].window_id();
                (
                    desktop.windows[id],
                    desktop.active() == Some(id),
                    desktop.visible(id),
                    self.channels[index].is_some(),
                )
            }),
        )
    }
    pub fn frame_damage<'a>(&'a self, desktop: &'a Desktop) -> impl Iterator<Item = Rect> + 'a {
        self.channels
            .iter()
            .enumerate()
            .filter(move |(index, _)| desktop.visible(APPS[*index].window_id()))
            .flat_map(move |(index, channel)| {
                channel.iter().flat_map(move |channel| {
                    let origin = desktop.windows[APPS[index].window_id()];
                    channel.frame_damage.regions().iter().map(move |area| Rect {
                        x: origin.x + 1 + i32::from(area.x),
                        y: origin.y + 40 + i32::from(area.y),
                        w: i32::from(area.w),
                        h: i32::from(area.h),
                    })
                })
            })
    }
    pub fn owns_input(&self, desktop: &Desktop) -> bool {
        self.panel || desktop.active().and_then(|id| self.slot(id)).is_some()
    }
    pub fn modal(&self) -> bool {
        self.channels
            .iter()
            .flatten()
            .any(|c| !matches!(c.guard, gui::CloseGuard::Legacy | gui::CloseGuard::Ready))
    }
    pub fn request_quit(&mut self, desktop: &mut Desktop) -> bool {
        self.quitting = true;
        if self.closing.is_some() {
            return false;
        }
        let Some(index) = self.channels.iter().position(|c| {
            c.as_ref()
                .is_some_and(|c| c.guard != gui::CloseGuard::Legacy)
        }) else {
            return true;
        };
        self.closing = Some(index);
        desktop.focus(APPS[index].window_id());
        let channel = self.channels[index].as_mut().expect("live GUI");
        let focus = self.configured[index].is_some_and(|view| !view.focused);
        let result = if focus {
            channel.enqueue(Event::Focus(true))
        } else {
            Ok(())
        };
        if result.is_ok() {
            if let Some(view) = &mut self.configured[index] {
                view.focused = true;
            }
        }
        if let Err(error) = result.and_then(|_| channel.close()) {
            self.failure(index, error, desktop);
        }
        false
    }
    pub fn quit_ready(&self) -> bool {
        self.quitting
            && self.closing.is_none()
            && self
                .channels
                .iter()
                .flatten()
                .all(|c| c.guard == gui::CloseGuard::Legacy)
    }
    pub fn begin_credit(&mut self, now: u64, desktop: &mut Desktop) -> bool {
        let mut changed = false;
        for index in 0..REGISTRY.len() {
            if let Some(channel) = &mut self.channels[index] {
                if let Err(error) = channel.begin_credit(now) {
                    self.failure(index, error, desktop);
                    changed = true;
                }
            }
        }
        changed
    }
    pub fn wait_sources(&self, fds: &mut [os::PollFd; 16], now: u64) -> (usize, u64) {
        let mut count = 0;
        let mut deadline = u64::MAX;
        for channel in self.channels.iter().flatten() {
            fds[count] = os::PollFd {
                fd: channel.output.0 as i64, events: os::POLL_READ, revents: 0,
            };
            count += 1;
            if channel.tx_len != 0 {
                fds[count] = os::PollFd {
                    fd: channel.input.0 as i64, events: os::POLL_WRITE, revents: 0,
                };
                count += 1;
            } else if !channel.awaiting && channel.count != 0 {
                deadline = now;
            }
            if channel.awaiting {
                deadline = deadline.min(channel.started.saturating_add(DEADLINE));
            }
            if channel.header_len != 0 || channel.receiving.is_some() {
                deadline = deadline.min(channel.rx_started.saturating_add(DEADLINE));
            }
            if !channel.awaiting && channel.paint_requested {
                deadline = deadline.min(channel.paint_started.saturating_add(250));
            }
            if !channel.awaiting && channel.guard == gui::CloseGuard::Waiting {
                deadline = deadline.min(channel.started.saturating_add(1000));
            }
        }
        (count, deadline)
    }
    pub fn pump(&mut self, now: u64, desktop: &mut Desktop, trace: bool) -> bool {
        let mut changed = false;
        let mut budget = ReadBudget {
            calls: 4,
            bytes: 4096,
        };
        for offset in 0..REGISTRY.len() {
            let index = (self.cursor + offset) % REGISTRY.len();
            let Some(channel) = &mut self.channels[index] else {
                continue;
            };
            channel.frame_damage = gui::Damage::new();
            let requested = matches!(
                channel.guard,
                gui::CloseGuard::Requested | gui::CloseGuard::Waiting
            );
            match channel.pump(now, &mut budget, trace) {
                Ok(repaint) => {
                    changed |= repaint;
                    if requested
                        && self.closing == Some(index)
                        && channel.guard == gui::CloseGuard::Ready
                    {
                        self.quitting = false;
                        self.closing = None;
                    }
                }
                Err(os::BROKEN_PIPE) if channel.closing => {
                    self.retire(index, desktop);
                    if self.closing == Some(index) {
                        self.closing = None;
                    }
                    changed = true;
                }
                Err(error) => {
                    self.failure(index, error, desktop);
                    changed = true;
                }
            }
        }
        self.cursor = (self.cursor + 1) % REGISTRY.len();
        if self.quitting && self.closing.is_none() && !self.quit_ready() {
            self.request_quit(desktop);
            changed = true;
        }
        changed
    }
    pub fn key(
        &mut self,
        scan: u64,
        bytes: &[u8],
        scale: i32,
        light: bool,
        desktop: &mut Desktop,
    ) -> bool {
        if scan == 65 {
            self.panel = !self.panel;
            return true;
        }
        if self.panel {
            if scan & 128 == 0 {
                match bytes {
                    [digit]
                        if (b'1'..=b'9').contains(digit)
                            && usize::from(*digit - b'1') < APPLICATIONS.len() =>
                    {
                        let index = APPLICATIONS[usize::from(*digit - b'1')];
                        if let Err(error) = self.launch(index, scale, light, desktop) {
                            self.launch_error(index, error);
                        }
                    }
                    [27] => self.panel = false,
                    _ => (),
                }
            }
            return true;
        }
        if matches!(scan & 127, 59 | 60 | 64) {
            return false;
        }
        let Some(index) = desktop.active().and_then(|id| self.slot(id)) else {
            return false;
        };
        let mut key = [0; 8];
        key[..bytes.len()].copy_from_slice(bytes);
        if let Err(error) = self.channels[index]
            .as_mut()
            .expect("live GUI")
            .enqueue(Event::Key {
                scan: scan as u32,
                bytes: key,
                length: bytes.len() as u8,
            })
        {
            self.failure(index, error, desktop);
        }
        true
    }
    pub fn captures(&self, x: i32, y: i32, desktop: &Desktop) -> bool {
        self.panel
            || self.resizing.is_some()
            || desktop.drag.and_then(|id| self.slot(id)).is_some()
            || desktop.hit(x, y).and_then(|id| self.slot(id)).is_some()
    }
    pub fn input_ready(&self) -> bool {
        self.channels
            .iter()
            .flatten()
            .all(|c| c.closing || c.count < QUEUE - 1)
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
        desktop: &mut Desktop,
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
                        if let Err(error) = self.launch(index, scale, light, desktop) {
                            self.launch_error(index, error);
                        }
                        break;
                    }
                }
            }
            return;
        }
        let Some(index) = desktop.active().and_then(|id| self.slot(id)) else {
            return;
        };
        self.sync(desktop, scale, light);
        let id = APPS[index].window_id();
        let r = desktop.windows[id];
        if press {
            if y < r.y + 40 {
                if x < r.x + 32 {
                    if let Err(error) = self.channels[index].as_mut().expect("live GUI").close() {
                        self.failure(index, error, desktop);
                    }
                    return;
                } else if x < r.x + 54 {
                    desktop.minimize(id);
                    return;
                }
            } else if x >= r.x + r.w - 16 && y >= r.y + r.h - 16 {
                self.resizing = Some(index);
            }
        }
        if buttons & 1 == 0 {
            self.resizing = None;
        }
        if self.resizing == Some(index) {
            desktop.windows[id].w = (r.w + dx).clamp(322, (width - r.x).min(1282));
            desktop.windows[id].h = (r.h + dy).clamp(281, (height - r.y - 40).min(841));
        } else if desktop.drag.is_none()
            && x > r.x
            && x < r.x + r.w - 1
            && y >= r.y + 40
            && y < r.y + r.h - 1
        {
            if let Err(error) =
                self.channels[index]
                    .as_mut()
                    .expect("live GUI")
                    .enqueue(Event::Pointer {
                        x: (x - r.x - 1) as u16,
                        y: (y - r.y - 40) as u16,
                        buttons: buttons as u8,
                    })
            {
                self.failure(index, error, desktop);
            }
        }
        self.sync(desktop, scale, light);
    }
    pub fn frames(&self) -> [Option<Frame<'_>>; REGISTRY.len()] {
        core::array::from_fn(|index| {
            self.channels[index]
                .as_ref()
                .filter(|c| c.frame_len != 0)
                .map(|c| {
                    Frame::validate(
                        &c.lists.bytes()[gui::MAX_FRAME..gui::MAX_FRAME + c.frame_len],
                        c.committed_view,
                    )
                    .expect("validated retained GUI frame")
                })
        })
    }
    pub fn trace_paint(&self, id: u64, desktop: &Desktop) {
        for (index, channel) in self.channels.iter().enumerate() {
            if let Some(c) = channel.as_ref().filter(|_| desktop.visible(APPS[index].window_id())) {
                os::println!(
                    "wm: paint-context id={} pid={} config-generation={} credit-sequence={} awaiting={} retained={}",
                    id, c.pid, c.generation, c.sequence, c.awaiting, c.frame_len != 0
                );
            }
        }
    }
    pub fn draw(
        &self,
        index: usize,
        row: &mut Row<'_>,
        desktop: &Desktop,
        frame: Option<&Frame<'_>>,
        sample_trace: Option<&minik_apps::paint_trace::Trace>,
    ) {
        if let Some(c) = &self.channels[index] {
            if desktop.visible(APPS[index].window_id()) {
                let r = desktop.windows[APPS[index].window_id()];
                row.rounded(r, 10, 0x363740, 255);
                row.text(r.x + 88, r.y + 9, REGISTRY[index].0, 0xffffff);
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
                            Op::Tile(b, bytes) => tile(row, rect(b), bytes, None),
                            Op::Surface(b) => {
                                let s = c.surface.as_ref().expect("validated GUI surface");
                                tile(
                                    row,
                                    rect(b),
                                    &s.pages.bytes()[s.front * 131072
                                        ..s.front * 131072
                                            + usize::from(b.w) * usize::from(b.h) * 2],
                                    sample_trace,
                                );
                            }
                            Op::ScaledSurface { destination, width, height } => {
                                let s = c.surface.as_ref().expect("validated GUI surface");
                                tile_scaled(row, rect(destination), width, height,
                                    &s.pages.bytes()[s.front * 131072
                                        ..s.front * 131072
                                            + usize::from(width) * usize::from(height) * 2],
                                    sample_trace);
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
    }
    pub fn draw_panel(&self, row: &mut Row<'_>, width: i32) {
        if self.panel {
            let p = panel_rect(width);
            row.rounded(p, 12, 0x292a32, 255);
            row.text(p.x + 16, p.y + 12, "Modular applications / F7", 0xffffff);
            for (position, &index) in APPLICATIONS.iter().enumerate() {
                row.sized_text(
                    p.x + 20,
                    p.y + 56 + position as i32 * 38,
                    REGISTRY[index].0,
                    0xffffff,
                    16,
                );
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
fn tile(row: &mut Row<'_>, r: Rect, bytes: &[u8], trace: Option<&minik_apps::paint_trace::Trace>) {
    tile_scaled(row, r, r.w as u16, r.h as u16, bytes, trace);
}
fn tile_scaled(row: &mut Row<'_>, r: Rect, width: u16, height: u16, bytes: &[u8],
    trace: Option<&minik_apps::paint_trace::Trace>) {
    minik_apps::retained_surface::surface_row_traced(r, (width, height), bytes, row.y,
        row.x..row.x + row.pixels.len() as i32, row.scale, trace,
        |x, color| row.alpha(x, color, 255));
}
