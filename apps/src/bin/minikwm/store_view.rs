use super::{Rect, Row};
use core::fmt::Write;
use minik_apps::{
    desktop::Text,
    store::{self, Entry, LIMIT},
};
use minik_user as os;

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Discover,
    Installed,
    Install,
    Remove,
}

struct Job {
    pid: u64,
    fd: u64,
    action: Action,
    output: Text<2048>,
    overflow: bool,
    eof: bool,
}
impl Drop for Job {
    fn drop(&mut self) {
        if let Err(error) = os::close(self.fd) {
            os::eprintln!("store: close: {} ({})", os::error_message(error), error);
        }
        if self.pid != 0 {
            // Do not interrupt an install transaction when the whole WM exits.
            if let Err(error) = os::wait(self.pid) {
                os::eprintln!("store: reap: {} ({})", os::error_message(error), error);
            }
        }
    }
}

pub struct Store {
    entries: [Entry; LIMIT],
    count: usize,
    selected: usize,
    installed: bool,
    query: Text<24>,
    searching: bool,
    confirm: bool,
    status: Text<192>,
    job: Option<Job>,
    dirty: bool,
}
impl Store {
    pub fn background_job(&self) -> bool {
        self.job.is_some()
    }
    pub fn new() -> os::Result<&'static mut Self> {
        let pages = core::mem::size_of::<Self>().div_ceil(os::PAGE_SIZE);
        let pointer = os::allocate_pages(pages)?.cast::<Self>();
        os::println!(
            "store-ui: process-owned arena={} bytes {} pages; not system RAM usage",
            core::mem::size_of::<Self>(),
            pages
        );
        let mut value = Self {
            entries: core::array::from_fn(|_| Entry::default()),
            count: 0,
            selected: 0,
            installed: false,
            query: Text::default(),
            searching: false,
            confirm: false,
            status: Text::default(),
            job: None,
            dirty: true,
        };
        value.refresh(false);
        // Process-owned pages are retained across close/reopen; exit retires the arena.
        unsafe {
            pointer.write(value);
            Ok(&mut *pointer)
        }
    }
    fn message(&mut self, message: &str) {
        self.status.set("").expect("empty");
        for byte in message.bytes().take(188) {
            self.status
                .push(if byte.is_ascii_graphic() || byte == b' ' {
                    byte
                } else {
                    b' '
                });
        }
        self.dirty = true;
        os::println!("store-ui: {}", self.status.as_str());
    }
    fn start(&mut self, action: Action, command: &str) {
        if self.busy() {
            self.message("Package operation in progress; wait before another action.");
            return;
        }
        let result = (|| {
            let [read, write] = os::pipe()?;
            let spawned = os::spawn_io(command, [0, write, write]);
            if let Err(error) = os::close(write) {
                os::eprintln!(
                    "store: close writer: {} ({})",
                    os::error_message(error),
                    error
                );
            }
            match spawned {
                Ok(pid) => Ok(Job {
                    pid,
                    fd: read,
                    action,
                    output: Text::default(),
                    overflow: false,
                    eof: false,
                }),
                Err(error) => {
                    if let Err(close) = os::close(read) {
                        os::eprintln!(
                            "store: close reader: {} ({})",
                            os::error_message(close),
                            close
                        );
                    }
                    Err(error)
                }
            }
        })();
        match result {
            Ok(job) => {
                self.job = Some(job);
                self.message("Working with the verified Minik package backend...");
            }
            Err(error) => {
                let mut text = Text::<192>::default();
                write!(
                    text,
                    "Cannot start pkg: {} ({}).",
                    os::error_message(error),
                    error
                )
                .expect("bounded");
                self.message(text.as_str());
            }
        }
    }
    fn refresh(&mut self, installed: bool) {
        if self.busy() {
            return;
        }
        self.installed = installed;
        self.count = 0;
        self.selected = 0;
        self.confirm = false;
        self.start(
            if installed {
                Action::Installed
            } else {
                Action::Discover
            },
            if installed { "pkg list" } else { "pkg search" },
        );
    }
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }
    pub fn can_close(&mut self) -> bool {
        if self.busy() {
            self.message("Wait for the package operation before closing. The transaction is not interrupted.");
            false
        } else {
            true
        }
    }
    pub fn reopen(&mut self) {
        self.refresh(self.installed);
    }
    pub fn take_dirty(&mut self) -> bool {
        core::mem::take(&mut self.dirty)
    }
    pub fn service(&mut self) {
        let Some(job) = self.job.as_mut() else {
            return;
        };
        let mut bytes = [0; 512];
        for _ in 0..4 {
            match os::read(job.fd, &mut bytes) {
                Ok(0) => {
                    job.eof = true;
                    break;
                }
                Ok(count) => {
                    for byte in &bytes[..count] {
                        if !byte.is_ascii() || job.output.write_char(*byte as char).is_err() {
                            job.overflow = true;
                        }
                    }
                }
                Err(os::WOULD_BLOCK) => break,
                Err(error) => {
                    job.overflow = true;
                    job.eof = true;
                    os::eprintln!(
                        "store: read backend: {} ({})",
                        os::error_message(error),
                        error
                    );
                    break;
                }
            }
        }
        if !job.eof {
            return;
        }
        let code = match os::runtime::wait_poll(job.pid) {
            Ok(Some(code)) => code,
            Ok(None) => return,
            Err(error) => {
                os::eprintln!("store: wait: {} ({})", os::error_message(error), error);
                return;
            }
        };
        job.pid = 0;
        let job = self.job.take().expect("job");
        os::println!("store-backend: exit={} {}", code, job.output.as_str());
        if job.overflow {
            self.message(
                "Package output exceeded its bound or could not be read. Inspect pkg in Terminal.",
            );
        } else if code != 0 {
            self.message(job.output.as_str());
        } else if matches!(job.action, Action::Discover | Action::Installed) {
            match store::parse(job.output.as_str(), self.installed, &mut self.entries) {
                Ok(count) => {
                    self.count = count;
                    self.message(if count == 0 {
                        "No packages in this verified local view."
                    } else {
                        "Verified local package metadata. No online availability is claimed."
                    });
                    os::println!("store-ui: entries={} installed={}", count, self.installed);
                }
                Err(error) => {
                    self.count = 0;
                    self.message(error);
                }
            }
        } else {
            self.message(job.output.as_str());
            self.count = 0; // Never leave a removed package or stale install result actionable.
        }
    }
    fn activate(&mut self) {
        if self.busy() {
            return;
        }
        let Some(index) = self.filtered(self.selected) else {
            self.message("Select a package first.");
            return;
        };
        if self.installed && !self.confirm {
            self.confirm = true;
            self.message(
                "Remove this package? Enter confirms; Escape cancels. Dependencies are protected.",
            );
            return;
        }
        let mut command = Text::<64>::default();
        write!(
            command,
            "pkg {} {}",
            if self.installed { "remove" } else { "install" },
            self.entries[index].name.as_str()
        )
        .expect("bounded command");
        self.confirm = false;
        self.start(
            if self.installed {
                Action::Remove
            } else {
                Action::Install
            },
            command.as_str(),
        );
    }
    fn filtered(&self, position: usize) -> Option<usize> {
        (0..self.count)
            .filter(|index| {
                self.entries[*index]
                    .name
                    .as_str()
                    .contains(self.query.as_str())
            })
            .nth(position)
    }
    pub fn key(&mut self, key: u16, bytes: &[u8]) {
        if key & 128 != 0 && key < 256 {
            return;
        }
        if bytes == [27] {
            self.confirm = false;
            self.searching = false;
            self.message("Cancelled. No package mutation requested.");
            return;
        }
        if self.confirm {
            if bytes == b"\r" {
                self.activate();
            }
            return;
        }
        if self.searching {
            match bytes {
                b"\r" => self.searching = false,
                b"\x08" | b"\x7f" => {
                    self.query.pop();
                    self.selected = 0;
                }
                _ => {
                    for byte in bytes {
                        if byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-' {
                            self.query.push(*byte);
                            self.selected = 0;
                        }
                    }
                }
            }
            self.dirty = true;
            return;
        }
        match key {
            0x148 => {
                self.selected = self.selected.saturating_sub(1);
                self.dirty = true;
            }
            0x150 if self.filtered(self.selected + 1).is_some() => {
                self.selected += 1;
                self.dirty = true;
            }
            _ => match bytes {
                b"/" => {
                    self.searching = true;
                    self.dirty = true;
                }
                b"r" => self.refresh(self.installed),
                b"d" => self.refresh(false),
                b"l" => self.refresh(true),
                b"\r" => self.activate(),
                _ => {}
            },
        }
    }
    fn card(r: Rect, position: usize) -> Rect {
        Rect {
            x: r.x + 192,
            y: r.y + 232 + position as i32 * 68,
            w: r.w - 212,
            h: 58,
        }
    }
    pub fn click(&mut self, x: i32, y: i32, r: Rect) {
        if self.confirm {
            // While confirming, a click on another card must never remove the old selection.
            self.confirm = false;
            self.message("Removal cancelled. Enter on a selected installed package to confirm.");
            return;
        }
        if x < r.x + 172 {
            if y >= r.y + 76 && y < r.y + 112 {
                self.searching = true;
                self.dirty = true;
            } else if y >= r.y + 132 && y < r.y + 168 {
                self.refresh(false);
            } else if y >= r.y + 176 && y < r.y + 212 {
                self.refresh(true);
            } else if y >= r.y + 228 && y < r.y + 264 {
                self.refresh(self.installed);
            }
            return;
        }
        let first = self
            .selected
            .saturating_sub(Self::visible(r).saturating_sub(1));
        for position in 0..Self::visible(r) {
            if Self::card(r, position).contains(x, y) && self.filtered(first + position).is_some() {
                self.selected = first + position;
                self.dirty = true;
                if x >= r.x + r.w - 100 {
                    self.activate();
                }
                return;
            }
        }
    }
    fn visible(r: Rect) -> usize {
        ((r.h - 322).max(0) / 68).max(1) as usize
    }
    pub fn draw(&self, row: &mut Row<'_>, r: Rect, light: bool) {
        let background = if light { 0xf2f4f8 } else { 0x22272c };
        let sidebar = if light { 0xe4e8ee } else { 0x191d22 };
        let foreground = if light { 0x172536 } else { 0xf0f4fc };
        let muted = if light { 0x4b5d71 } else { 0xa9b5c6 };
        row.rect(
            Rect {
                y: r.y + 36,
                h: r.h - 36,
                ..r
            },
            background,
        );
        row.rect(
            Rect {
                x: r.x,
                y: r.y + 36,
                w: 172,
                h: r.h - 36,
            },
            sidebar,
        );
        row.text(r.x + 18, r.y + 48, "MINIK STORE", foreground);
        for (y, label, active) in [
            (76, "Search /", self.searching),
            (132, "Discover", !self.installed),
            (176, "Installed", self.installed),
            (228, "Refresh R", false),
        ] {
            row.rounded(
                Rect {
                    x: r.x + 12,
                    y: r.y + y,
                    w: 148,
                    h: 36,
                },
                8,
                if active { 0x30455f } else { sidebar },
                255,
            );
            row.text(
                r.x + 22,
                r.y + y + 10,
                label,
                if active { 0x76baff } else { muted },
            );
        }
        row.text(r.x + 18, r.y + 284, self.query.as_str(), foreground);
        row.text(r.x + 18, r.y + r.h - 58, "Local packages", muted);
        row.text(
            r.x + 192,
            r.y + 60,
            if self.installed {
                "Installed"
            } else {
                "Discover"
            },
            foreground,
        );
        let hero = Rect {
            x: r.x + 192,
            y: r.y + 106,
            w: r.w - 212,
            h: 104,
        };
        row.rounded(hero, 12, 0x314b75, 255);
        row.text(
            hero.x + 18,
            hero.y + 16,
            "Native apps. Verified packages.",
            0xffffff,
        );
        row.text(
            hero.x + 18,
            hero.y + 52,
            "Production signatures / bounded ELF / real transactions",
            0xd1e3ff,
        );
        row.text(
            hero.x + 18,
            hero.y + 76,
            "No account, prices or download claims.",
            0xd1e3ff,
        );
        let first = self
            .selected
            .saturating_sub(Self::visible(r).saturating_sub(1));
        for position in 0..Self::visible(r) {
            let Some(index) = self.filtered(first + position) else {
                break;
            };
            let entry = &self.entries[index];
            let card = Self::card(r, position);
            row.rounded(
                card,
                9,
                if self.selected == first + position {
                    if light {
                        0xc7daf5
                    } else {
                        0x334761
                    }
                } else if light {
                    0xdde5f0
                } else {
                    0x2c333c
                },
                255,
            );
            row.rounded(
                Rect {
                    x: card.x + 12,
                    y: card.y + 10,
                    w: 38,
                    h: 38,
                },
                8,
                0x416fba,
                255,
            );
            row.text(card.x + 22, card.y + 22, "M", 0xffffff);
            row.text(card.x + 62, card.y + 10, entry.name.as_str(), foreground);
            let mut metadata = Text::<96>::default();
            write!(metadata, "{} / ", entry.version.as_str()).expect("bounded");
            if let Some(size) = entry.size {
                write!(metadata, "{} bytes / ", size).expect("bounded");
            }
            write!(metadata, "Native ELF").expect("bounded");
            row.text(card.x + 62, card.y + 34, metadata.as_str(), muted);
            row.text(
                card.x + card.w - 76,
                card.y + 22,
                if self.busy() {
                    "Wait"
                } else if self.installed {
                    "Remove"
                } else {
                    "Install"
                },
                0x84bfff,
            );
        }
        if self.filtered(0).is_none() {
            row.text(
                r.x + 206,
                r.y + 254,
                if self.busy() {
                    "Reading verified package view..."
                } else {
                    "No matching packages. Refresh or inspect pkg in Terminal."
                },
                muted,
            );
        }
        let bottom = r.y + r.h - 88;
        row.text(
            r.x + 192,
            bottom,
            "Manifest has no desktop/console classification.",
            muted,
        );
        row.text(
            r.x + 192,
            bottom + 20,
            "Launch: exit WM, then pkg run NAME. One display lease.",
            muted,
        );
        // Two bounded lines keep backend diagnostics inside the client rectangle.
        let chars = ((r.w - 220).max(8) / 8) as usize;
        let status = self.status.as_str();
        let split = status.len().min(chars);
        let status_color = if light { 0x8c4d00 } else { 0xffc986 };
        row.text(r.x + 192, bottom + 40, &status[..split], status_color);
        row.text(
            r.x + 192,
            bottom + 58,
            &status[split..status.len().min(split + chars)],
            status_color,
        );
    }
}
