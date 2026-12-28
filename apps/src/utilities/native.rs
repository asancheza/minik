use super::{editor::Editor, monitor::Monitor, view, Mode};
use crate::desktop::Text;
use core::{fmt::Write, mem::size_of, ptr::addr_of_mut};
use minik_gui::{self as gui, client::Client, CloseDecision, Event, GuardEvent};
use minik_user as os;

pub(super) fn trace(arguments: core::fmt::Arguments<'_>) {
    let mut record = Text::<224>::default();
    record.write_fmt(arguments).expect("bounded utility trace");
    record.write_char('\n').expect("trace newline");
    os::require(
        os::write_all(2, record.as_str().as_bytes()),
        "utility trace",
    );
}

pub struct State {
    pub mode: Mode,
    pub editor: Editor,
    pub monitor: Monitor,
    pub storage: Option<os::StorageInfo>,
    pub status: Text<192>,
    pub confirmation: bool,
    host_close: bool,
    pub previous: u8,
    pub frame: [u8; gui::MAX_FRAME],
}
struct Arena {
    address: u64,
    pages: usize,
}
impl Arena {
    fn new(mode: Mode) -> os::Result<Self> {
        let pages = (size_of::<State>() + 4095) / 4096;
        let address = os::memory::reserve(pages, os::VM_READ | os::VM_WRITE)?;
        let pointer = address as *mut State;
        unsafe {
            addr_of_mut!((*pointer).mode).write(mode);
            Editor::initialize(addr_of_mut!((*pointer).editor));
            addr_of_mut!((*pointer).monitor).write(Monitor::new());
            addr_of_mut!((*pointer).storage).write(None);
            addr_of_mut!((*pointer).status).write(Text::default());
            addr_of_mut!((*pointer).confirmation).write(false);
            addr_of_mut!((*pointer).host_close).write(false);
            addr_of_mut!((*pointer).previous).write(0);
            addr_of_mut!((*pointer).frame).write([0; gui::MAX_FRAME]);
        }
        Ok(Self { address, pages })
    }
    fn state(&mut self) -> &mut State {
        unsafe { &mut *(self.address as *mut State) }
    }
}
impl Drop for Arena {
    fn drop(&mut self) {
        unsafe { core::ptr::drop_in_place(self.address as *mut State) };
        os::require(
            os::memory::unmap(self.address, self.pages),
            "utility arena unmap",
        );
    }
}
impl State {
    fn sample(&mut self) -> bool {
        match self.mode {
            Mode::Disk => {
                self.status.set("").expect("empty");
                match os::storage_info() {
                    Ok(info) => {
                        let changed = self.storage.is_none_or(|old| {
                            (
                                old.sectors,
                                old.mounted,
                                old.readonly,
                                old.used_nodes,
                                old.total_nodes,
                                old.file_capacity,
                                old.generation,
                                old.error,
                            ) != (
                                info.sectors,
                                info.mounted,
                                info.readonly,
                                info.used_nodes,
                                info.total_nodes,
                                info.file_capacity,
                                info.generation,
                                info.error,
                            )
                        });
                        self.storage = Some(info);
                        if info.error != 0 {
                            write!(
                                self.status,
                                "Backend reports: {} ({})",
                                os::error_message(info.error),
                                info.error
                            )
                            .expect("bounded storage error");
                        }
                        os::eprintln!(
                            "disk-utility: sectors={} mounted={} readonly={} entries={}/{} file-cap={} error={}",
                            info.sectors, info.mounted, info.readonly,
                            info.used_nodes, info.total_nodes, info.file_capacity, info.error
                        );
                        return changed;
                    }
                    Err(error) => {
                        self.storage = None;
                        write!(
                            self.status,
                            "Storage unavailable: {} ({})",
                            os::error_message(error),
                            error
                        )
                        .expect("bounded error");
                        os::eprintln!("disk-utility: {}", self.status.as_str());
                        return true;
                    }
                }
            }
            Mode::Monitor => {
                self.monitor.sample();
                return true;
            }
            Mode::Editor => (),
        }
        false
    }
    fn request_exit(&mut self, client: &mut Client, from_host: bool) -> os::Result<bool> {
        if self.mode == Mode::Editor && self.editor.document.dirty {
            self.confirmation = true;
            self.host_close |= from_host;
            if from_host {
                client.close_decision(CloseDecision::Wait)?;
            }
            os::eprintln!("text-editor: close waiting; draft retained");
            Ok(false)
        } else {
            client.close_decision(CloseDecision::Accept)?;
            Ok(true)
        }
    }
    fn decide(&mut self, action: u8, client: &mut Client) -> os::Result<bool> {
        match action {
            b's' if self.editor.save() => {
                client.close_decision(CloseDecision::Accept)?;
                return Ok(true);
            }
            b'd' => {
                client.close_decision(CloseDecision::Accept)?;
                return Ok(true);
            }
            b'c' | 27 => {
                if self.host_close {
                    client.close_decision(CloseDecision::Cancel)?;
                }
                self.confirmation = false;
                self.host_close = false;
                os::eprintln!("text-editor: close cancelled; draft retained");
            }
            _ => (),
        }
        Ok(false)
    }
    fn key(
        &mut self,
        scan: u32,
        bytes: &[u8],
        client: &mut Client,
        configured: gui::View,
    ) -> os::Result<bool> {
        if scan < 256 && scan & 128 != 0 {
            return Ok(false);
        }
        if self.confirmation {
            return match bytes.first() {
                Some(&action) => self.decide(action, client),
                None => Ok(false),
            };
        }
        if bytes == [17] {
            return self.request_exit(client, false);
        }
        match self.mode {
            Mode::Disk if bytes == b"r" || bytes == b"R" => {
                self.sample();
            }
            Mode::Editor => {
                self.editor
                    .key(scan, bytes, view::editor_rows(&self.editor, configured))
            }
            Mode::Monitor => self.monitor.key(scan, bytes),
            _ => (),
        }
        Ok(false)
    }
    fn pointer(
        &mut self,
        x: u16,
        y: u16,
        buttons: u8,
        client: &mut Client,
        configured: gui::View,
    ) -> os::Result<bool> {
        let pressed = buttons & 1 != 0 && self.previous & 1 == 0;
        self.previous = buttons;
        if !pressed {
            return Ok(false);
        }
        if self.confirmation {
            let (left, top, width) = view::dialog(configured);
            if (top + 100..top + 136).contains(&y) {
                let action = if x >= left + width * 2 / 3 {
                    b's'
                } else if x >= left + width / 3 {
                    b'd'
                } else {
                    b'c'
                };
                return self.decide(action, client);
            }
            return Ok(false);
        }
        match self.mode {
            Mode::Disk if x >= configured.width.saturating_sub(112) && y < 70 => {
                self.sample();
            }
            Mode::Editor if y < 64 && x >= configured.width.saturating_sub(196) => {
                if x < configured.width.saturating_sub(104) {
                    if self.editor.opening {
                        let requested = self.editor.requested.clone();
                        self.editor.open(requested.as_str());
                    } else {
                        self.editor.prompt();
                    }
                } else {
                    self.editor.save();
                }
            }
            Mode::Editor
                if !self.editor.opening
                    && y >= 108
                    && y < view::editor_bottom(&self.editor, configured) =>
            {
                let rows = usize::from((y - 108) / 22);
                let left = view::editor_left(&self.editor, configured);
                self.editor.point(
                    self.editor.scroll + rows,
                    usize::from(x.saturating_sub(60) / 10) + left,
                );
            }
            Mode::Monitor => {
                let sidebar = view::sidebar(configured);
                if sidebar != 0 && x < sidebar && (80..280).contains(&y) {
                    self.monitor.section = usize::from((y - 80) / 40).min(4);
                } else if sidebar == 0 && (52..80).contains(&y) {
                    self.monitor.section = usize::from(x.saturating_sub(12) / 66).min(4);
                } else {
                    let table = view::table_top(configured);
                    if (table..table + 28).contains(&y) {
                        let start = sidebar + 20;
                        let available = configured.width.saturating_sub(start + 20);
                        let column = if x < start + available * 42 / 100 {
                            0
                        } else if x < start + available * 57 / 100 {
                            1
                        } else if x < start + available * 77 / 100 {
                            2
                        } else {
                            3
                        };
                        self.monitor.sort_by(column);
                    }
                }
            }
            _ => (),
        }
        Ok(false)
    }
}

pub fn run(mode: Mode) -> os::Result<()> {
    let mut args = [0; os::MAX_ARGS];
    let args = os::args(&mut args)?;
    let mut parts = args.split_whitespace();
    parts.next();
    let path = parts.next();
    if parts.next().is_some() || (mode != Mode::Editor && path.is_some()) {
        os::eprintln!(
            "{}: requires Minik GUI pipes; text-editor accepts one absolute file path",
            mode.title()
        );
        return Err(os::INVALID);
    }
    if os::is_console(0)? || os::is_console(1)? {
        os::eprintln!(
            "{}: launch from the native modular desktop, not a console",
            mode.title()
        );
        return Err(os::INVALID);
    }
    let mut arena = Arena::new(mode)?;
    let state = arena.state();
    let mut client = Client::new();
    let mut configured = gui::View {
        width: 360,
        height: 480,
        scale: 1,
        light: false,
        focused: true,
    };
    let mut registered = false;
    let mut terminal = false;
    let mut next_sample = 0;
    let mut reported_owners = false;
    loop {
        let mut report = false;
        if registered && client.capabilities_confirmed() && mode != Mode::Editor && !terminal {
            loop {
                let mut poll = [os::PollFd {
                    fd: 0,
                    events: os::POLL_READ,
                    revents: 0,
                }];
                if os::pty::poll(&mut poll, 50)? != 0 {
                    break;
                }
                let now = os::monotonic_ms()?;
                if configured.focused && now >= next_sample {
                    if state.sample() {
                        client.invalidate()?;
                    }
                    next_sample = now.saturating_add(if mode == Mode::Disk { 2000 } else { 1000 });
                }
            }
        }
        match client.guard_event()? {
            GuardEvent::Event(Event::Configure(view)) => {
                report = true;
                configured = view;
                if !registered {
                    client.enable_capabilities(if mode == Mode::Editor { 1 } else { 3 })?;
                    registered = true;
                    if mode == Mode::Editor {
                        state.editor.open(path.unwrap_or("/data/document.txt"));
                    } else {
                        state.sample();
                        next_sample = os::monotonic_ms()?.saturating_add(1000);
                    }
                }
            }
            GuardEvent::Event(Event::Focus(focused)) => configured.focused = focused,
            GuardEvent::Event(Event::Key {
                scan,
                bytes,
                length,
            }) if configured.focused => {
                terminal =
                    state.key(scan, &bytes[..usize::from(length)], &mut client, configured)?;
            }
            GuardEvent::Event(Event::Pointer { x, y, buttons }) if configured.focused => {
                terminal = state.pointer(x, y, buttons, &mut client, configured)?;
            }
            GuardEvent::CloseRequest => terminal = state.request_exit(&mut client, true)?,
            GuardEvent::Ping => {
                client.alive()?;
                continue;
            }
            GuardEvent::Event(Event::Close) => return Ok(()),
            _ => (),
        }
        if terminal {
            continue;
        }
        let length = view::render(state, configured).map_err(|error| {
            os::eprintln!("{}: frame rejected {:?}", mode.title(), error);
            os::INVALID
        })?;
        if report {
            let mut record = Text::<192>::default();
            writeln!(
                record,
                "utilities: {} view={}x{} scale={} light={} dirty={}",
                mode.title(),
                configured.width,
                configured.height,
                configured.scale,
                configured.light,
                state.editor.document.dirty
            )
            .expect("bounded configure trace");
            os::write_all(2, record.as_str().as_bytes())?;
            if !reported_owners {
                for index in 0..16 {
                    let Some(process) = os::runtime::process_info(index)? else {
                        break;
                    };
                    record.set("").expect("empty");
                    writeln!(
                        record,
                        "utilities: process193 pid={} owned={} name={}",
                        process.pid,
                        process.owned_frames,
                        super::preview(Monitor::name(&process), 0, 32).as_str()
                    )
                    .expect("bounded process trace");
                    os::write_all(2, record.as_str().as_bytes())?;
                }
                reported_owners = true;
            }
        }
        client.frame(&state.frame[..length], configured)?;
    }
}
