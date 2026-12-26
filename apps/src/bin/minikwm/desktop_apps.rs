use super::{os, trash, ui, Rect, Row};
use core::fmt::Write;
use minik_apps::desktop::{
    child_path, parent_path, valid_path, Preferences, Text, TRASH_FILES, TRASH_ROOT,
};

const PREFS: &str = "/data/desktop.prefs";
const PAGE: usize = 12;
#[derive(Clone, Copy)]
enum TrashAction {
    Move,
    Empty,
}

fn error(status: &mut Text<160>, operation: &str, error: i64) {
    status.set("").expect("empty");
    let _ = write!(status, "{}: {}", operation, os::error_message(error));
    os::eprintln!("desktop: {}", status.as_str());
}

pub struct Files {
    path: Text<127>,
    entries: [os::DirectoryEntry; PAGE],
    labels: [Text<127>; PAGE],
    count: usize,
    offset: usize,
    selected: usize,
    more: bool,
    preview: Text<1024>,
    pub status: Text<160>,
    prompt: Text<127>,
    editing: bool,
    confirming: bool,
    trash_action: Option<TrashAction>,
    trash_nonce: u32,
    clipboard: Option<(Text<127>, bool)>,
}
impl Files {
    pub fn new() -> Self {
        let mut files = Self {
            path: Text::default(),
            entries: [os::DirectoryEntry::EMPTY; PAGE],
            labels: core::array::from_fn(|_| Text::default()),
            count: 0,
            offset: 0,
            selected: 0,
            more: false,
            preview: Text::default(),
            status: Text::default(),
            prompt: Text::default(),
            editing: false,
            confirming: false,
            trash_action: None,
            trash_nonce: 0,
            clipboard: None,
        };
        files.path.set("/data").expect("path");
        files.refresh();
        files
    }
    fn refresh_result(&mut self) -> os::Result<()> {
        self.count = 0;
        self.preview.set("").expect("empty");
        let mut metadata_error = None;
        for index in 0..PAGE {
            let Some(entry) = os::read_dir(self.path.as_str(), self.offset + index)? else {
                break;
            };
            self.entries[index] = entry;
            self.count += 1;
            self.labels[index].set("").expect("empty");
            if self.path.as_str() == TRASH_FILES {
                match os::name(&entry.name).and_then(trash::original) {
                    Ok(path) => {
                        self.labels[index]
                            .set(path.as_str().rsplit('/').next().ok_or(os::INVALID)?)
                            .map_err(|_| os::TOO_LARGE)?;
                    }
                    Err(error) => metadata_error = Some(error),
                }
            }
        }
        self.more = os::read_dir(self.path.as_str(), self.offset + PAGE)?.is_some();
        self.selected = self.selected.min(self.count.saturating_sub(1));
        match metadata_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
    pub fn refresh(&mut self) {
        match self.refresh_result() {
            Ok(()) => {
                let _ = self
                    .status
                    .set("Enter open | C copy | X move | V paste | T Trash | G view Trash | U restore | E empty | H recover");
            }
            Err(e) => error(&mut self.status, "List directory", e),
        }
    }
    fn selected_path(&self) -> os::Result<Text<127>> {
        if self.count == 0 {
            return Err(os::NOT_FOUND);
        }
        let name = os::name(&self.entries[self.selected].name)?;
        child_path(self.path.as_str(), name).map_err(|_| os::INVALID)
    }
    fn navigate(&mut self, path: Text<127>) -> os::Result<()> {
        let stat = os::control::stat(path.as_str())?;
        if stat.kind != 1 {
            return Err(os::NOT_DIR);
        }
        self.path = path;
        self.offset = 0;
        self.selected = 0;
        self.refresh_result()
    }
    fn open(&mut self) -> os::Result<()> {
        let path = self.selected_path()?;
        if self.entries[self.selected].kind == 1 {
            return self.navigate(path);
        }
        let input = os::text::Input::open(Some(path.as_str()))?;
        let mut data = [0u8; 1024];
        let mut count = 0;
        while count < data.len() {
            let n = input.read(&mut data[count..])?;
            if n == 0 {
                break;
            }
            count += n;
        }
        self.preview.set("").expect("empty");
        for &byte in &data[..count] {
            self.preview
                .push(if byte.is_ascii_graphic() || byte == b' ' {
                    byte
                } else {
                    b' '
                });
        }
        self.status
            .set("Read-only ASCII preview, first 1024 bytes; binary/control bytes replaced")
            .map_err(|_| os::TOO_LARGE)?;
        Ok(())
    }
    fn copy(source: &str, destination: &str) -> os::Result<()> {
        if os::control::stat(source)?.kind == 1 {
            return Err(os::IS_DIR);
        }
        // CREATE_FILE rejects an existing destination; never truncate user data.
        os::create(destination, false)?;
        let input = os::text::Input::open(Some(source))?;
        let fd = os::open(destination, os::OPEN_WRITE)?;
        let result = (|| {
            let mut data = [0u8; 4096];
            loop {
                let count = input.read(&mut data)?;
                if count == 0 {
                    break;
                }
                os::write_all(fd, &data[..count])?;
            }
            os::storage_flush()
        })();
        let closed = os::close(fd);
        result.and(closed)
    }
    fn destination(&mut self) -> os::Result<()> {
        if !valid_path(self.prompt.as_str()) {
            return Err(os::INVALID);
        }
        if self.prompt.as_str() == TRASH_ROOT
            || self.prompt.as_str().starts_with("/data/.minik-trash/")
        {
            return Err(os::PERMISSION);
        }
        let Some((source, moving)) = &self.clipboard else {
            return Err(os::INVALID);
        };
        if *moving {
            if source.as_str() == TRASH_ROOT || source.as_str().starts_with("/data/.minik-trash/") {
                return Err(os::PERMISSION);
            }
            os::rename_no_replace(source.as_str(), self.prompt.as_str())?;
            os::storage_flush()?;
            self.clipboard = None;
        } else {
            Self::copy(source.as_str(), self.prompt.as_str())?;
        }
        self.refresh_result()?;
        self.status
            .set("Operation saved. Copy failure may leave a partial NEW destination.")
            .map_err(|_| os::TOO_LARGE)
    }
    pub fn key(&mut self, key: u16, bytes: &[u8]) {
        if key & 128 != 0 && key < 256 {
            return;
        }
        let result = if self.confirming {
            if bytes == b"\r" || bytes == b"\n" {
                self.confirming = false;
                (|| {
                    if let Some(action) = self.trash_action.take() {
                        match action {
                            TrashAction::Move => trash::move_selected(
                                self.selected_path()?.as_str(),
                                &mut self.trash_nonce,
                            )?,
                            TrashAction::Empty => trash::empty()?,
                        }
                        self.refresh_result()?;
                        self.status.set(match action {
                            TrashAction::Move => "Moved to Trash and flushed. G opens Trash; U restores without overwrites.",
                            TrashAction::Empty => "Trash emptied and flushed.",
                        }).map_err(|_| os::TOO_LARGE)?;
                        return Ok(());
                    }
                    let path = self.selected_path()?;
                    if self.path.as_str() == TRASH_FILES {
                        trash::delete_selected(os::name(&self.entries[self.selected].name)?)?;
                    } else if self.path.as_str() == TRASH_ROOT
                        || self.path.as_str().starts_with("/data/.minik-trash/")
                    {
                        return Err(os::PERMISSION);
                    } else {
                        os::unlink(path.as_str())?;
                    }
                    os::storage_flush()?;
                    self.refresh_result()?;
                    self.status
                        .set("Deleted and flushed")
                        .map_err(|_| os::TOO_LARGE)
                })()
            } else {
                if key == 1 {
                    self.confirming = false;
                    self.trash_action = None;
                    self.refresh();
                }
                Ok(())
            }
        } else if self.editing {
            if bytes == b"\r" || bytes == b"\n" {
                self.editing = false;
                if self.clipboard.is_some() {
                    self.destination()
                } else {
                    self.navigate(self.prompt.clone())
                }
            } else {
                if key == 1 {
                    self.editing = false;
                } else if bytes == b"\x08" || bytes == b"\x7f" {
                    self.prompt.pop();
                } else {
                    if bytes.iter().all(|b| (32..127).contains(b)) {
                        for &b in bytes {
                            if !self.prompt.push(b) {
                                self.status
                                    .set("Path entry is full (127 bytes); Backspace edits.")
                                    .expect("bounded");
                            }
                        }
                    } else if !bytes.is_empty() {
                        self.status.set("Path entry supports printable ASCII and Backspace, not cursor escape sequences.").expect("bounded");
                    }
                }
                Ok(())
            }
        } else {
            match key {
                0x148 => {
                    self.selected = self.selected.saturating_sub(1);
                    Ok(())
                }
                0x150 => {
                    self.selected = (self.selected + 1).min(self.count.saturating_sub(1));
                    Ok(())
                }
                0x149 => {
                    self.offset = self.offset.saturating_sub(PAGE);
                    self.refresh_result()
                }
                0x151 if self.more => {
                    self.offset += PAGE;
                    self.refresh_result()
                }
                0x153 => {
                    self.confirming = self.count != 0;
                    self.status
                        .set("Delete selected item permanently? Enter confirms; Esc cancels")
                        .map_err(|_| os::TOO_LARGE)
                }
                _ => match bytes {
                    b"t" | b"T" => {
                        if self.count == 0 {
                            Err(os::NOT_FOUND)
                        } else {
                            self.trash_action = Some(TrashAction::Move);
                            self.confirming = true;
                            self.status
                                .set("Move selected item to Trash? Enter confirms; Esc cancels")
                                .map_err(|_| os::TOO_LARGE)
                        }
                    }
                    b"g" | b"G" => (|| {
                        trash::ensure()?;
                        let mut path = Text::default();
                        path.set(TRASH_FILES).expect("bounded");
                        self.navigate(path)?;
                        self.status.set("Trash: U restores without overwrite; E confirms empty; H repairs safe pending metadata").map_err(|_| os::TOO_LARGE)
                    })(),
                    b"u" | b"U" if self.path.as_str() == TRASH_FILES => (|| {
                        if self.count == 0 {
                            return Err(os::NOT_FOUND);
                        }
                        trash::restore(os::name(&self.entries[self.selected].name)?)?;
                        self.refresh_result()?;
                        self.status
                            .set("Restored and flushed without overwriting any destination")
                            .map_err(|_| os::TOO_LARGE)
                    })(),
                    b"e" | b"E" => {
                        self.trash_action = Some(TrashAction::Empty);
                        self.confirming = true;
                        self.status.set("Empty ALL Trash permanently? Enter confirms; Esc cancels. Errors can leave a partial empty.").map_err(|_| os::TOO_LARGE)
                    }
                    b"h" | b"H" => (|| {
                        trash::recover()?;
                        self.refresh_result()?;
                        self.status
                            .set("Safe pending metadata repaired; no payload files deleted")
                            .map_err(|_| os::TOO_LARGE)
                    })(),
                    b"\r" | b"\n" => self.open(),
                    b"\x08" | b"\x7f" => {
                        let mut path = Text::default();
                        path.set(parent_path(self.path.as_str())).expect("parent");
                        self.navigate(path)
                    }
                    b"c" | b"C" | b"\x03" | b"x" | b"X" | b"\x18" => {
                        self.selected_path().map(|path| {
                            self.clipboard = Some((path, matches!(bytes, b"x" | b"X" | b"\x18")));
                            let _ = self.status.set(
                                "Clipboard ready: V opens absolute destination; no overwrites",
                            );
                        })
                    }
                    b"v" | b"V" | b"\x16" if self.clipboard.is_some() => {
                        self.prompt.set("").expect("empty");
                        self.editing = true;
                        Ok(())
                    }
                    b"/" => {
                        self.clipboard = None;
                        self.prompt.set("").expect("empty");
                        self.editing = true;
                        self.status
                            .set("Location: type an absolute path; Enter opens; Esc cancels")
                            .map_err(|_| os::TOO_LARGE)
                    }
                    b"r" | b"R" => {
                        self.refresh();
                        Ok(())
                    }
                    _ => Ok(()),
                },
            }
        };
        if let Err(e) = result {
            error(
                &mut self.status,
                "Files operation (pending Trash metadata/partial new copy may remain)",
                e,
            );
        }
    }
    pub fn click(&mut self, x: i32, y: i32, r: Rect) {
        if self.editing || self.confirming {
            return;
        }
        if y >= r.y + 48 && y < r.y + 80 {
            if x < r.x + 50 {
                self.key(14, b"\x08");
            } else if x < r.x + 100 {
                self.refresh();
            } else {
                self.key(0, b"/");
            }
        } else if x >= r.x + 140 && y >= r.y + 112 {
            let selected = ((y - r.y - 112) / 24) as usize;
            if selected < self.count && y < r.y + r.h - 66 {
                if selected == self.selected {
                    self.key(28, b"\r");
                } else {
                    self.selected = selected;
                    self.preview.set("").expect("empty");
                }
            }
        } else if x < r.x + 132 && y >= r.y + 190 && y < r.y + 230 {
            self.key(0, b"g");
        } else if x < r.x + 132 && y >= r.y + 110 && y < r.y + 190 {
            let mut path = Text::default();
            path.set(if y < r.y + 150 { "/data" } else { "/" })
                .expect("sidebar");
            if let Err(e) = self.navigate(path) {
                error(&mut self.status, "Navigate", e);
            }
        }
    }
    pub fn draw(&self, row: &mut Row<'_>, r: Rect, prefs: Preferences) {
        let ink = if prefs.light { 0x273044 } else { 0xdce1ec };
        let muted = if prefs.light { 0x687185 } else { 0x929bad };
        row.rect(
            Rect {
                x: r.x + 1,
                y: r.y + 40,
                w: 130,
                h: r.h - 42,
            },
            if prefs.light { 0xe9edf4 } else { 0x262a34 },
        );
        row.text(r.x + 18, r.y + 94, "Locations", muted);
        row.text(r.x + 18, r.y + 122, "Data", ink);
        row.text(r.x + 18, r.y + 162, "Computer", ink);
        row.text(r.x + 18, r.y + 202, "Trash", ink);
        row.text(r.x + 16, r.y + 52, "<   R", ink);
        row.rounded(
            Rect {
                x: r.x + 104,
                y: r.y + 48,
                w: r.w - 120,
                h: 32,
            },
            8,
            if prefs.light { 0xffffff } else { 0x343946 },
            255,
        );
        row.sized_text(
            r.x + 114,
            r.y + 55,
            if self.editing {
                self.prompt.as_str()
            } else {
                self.path.as_str()
            },
            ink,
            12,
        );
        row.sized_text(
            r.x + 146,
            r.y + 90,
            "Name                             Size",
            muted,
            12,
        );
        for index in 0..self.count {
            let y = r.y + 112 + index as i32 * 24;
            if y + 24 > r.y + r.h - 66 {
                break;
            }
            if index == self.selected {
                row.rounded(
                    Rect {
                        x: r.x + 140,
                        y,
                        w: r.w - 154,
                        h: 24,
                    },
                    5,
                    prefs.accent_color(),
                    255,
                );
            }
            let name = match os::name(&self.entries[index].name) {
                Ok(name) if name.bytes().all(|b| b.is_ascii_graphic() || b == b' ') => name,
                _ => "[unsupported filename]",
            };
            let color = if index == self.selected {
                0xffffff
            } else {
                ink
            };
            row.sized_text(
                r.x + 148,
                y + 3,
                if self.entries[index].kind == 1 {
                    "DIR"
                } else {
                    "FILE"
                },
                color,
                12,
            );
            row.sized_text(
                r.x + 184,
                y + 3,
                if self.labels[index].as_str().is_empty() {
                    name
                } else {
                    self.labels[index].as_str()
                },
                color,
                12,
            );
            let mut size = Text::<24>::default();
            let _ = write!(size, "{}", self.entries[index].size);
            row.sized_text(r.x + r.w - 92, y + 3, size.as_str(), color, 12);
        }
        if self.count == 0 {
            row.text(r.x + 150, r.y + 128, "No entries", muted);
        }
        if !self.preview.as_str().is_empty() {
            row.rounded(
                Rect {
                    x: r.x + 140,
                    y: r.y + 112,
                    w: r.w - 154,
                    h: r.h - 182,
                },
                8,
                if prefs.light { 0xffffff } else { 0x181d27 },
                255,
            );
            let width = ((r.w - 178) / 8).max(1) as usize;
            for (index, line) in self.preview.as_str().as_bytes().chunks(width).enumerate() {
                let y = r.y + 122 + index as i32 * 18;
                if y + 18 > r.y + r.h - 76 {
                    break;
                }
                row.sized_text(
                    r.x + 150,
                    y,
                    core::str::from_utf8(line).expect("ASCII"),
                    ink,
                    12,
                );
            }
        }
        row.sized_text(
            r.x + 142,
            r.y + r.h - 58,
            if self.more {
                "PageDown: next page"
            } else {
                "PageUp: previous | R refresh"
            },
            muted,
            12,
        );
        // Status is wrapped, including native filesystem error text.
        let width = ((r.w - 32) / 8).max(1) as usize;
        for (i, line) in self
            .status
            .as_str()
            .as_bytes()
            .chunks(width)
            .take(2)
            .enumerate()
        {
            row.sized_text(
                r.x + 16,
                r.y + r.h - 38 + i as i32 * 16,
                core::str::from_utf8(line).expect("ASCII"),
                ink,
                12,
            );
        }
    }
}

pub struct Settings {
    pub prefs: Preferences,
    pub status: Text<160>,
    query: Text<32>,
    section: usize,
    info: [Text<96>; 6],
}
impl Settings {
    pub fn new(width: u64, height: u64, scale: i32) -> Self {
        let mut s = Self {
            prefs: Preferences::default(),
            status: Text::default(),
            query: Text::default(),
            section: 0,
            info: core::array::from_fn(|_| Text::default()),
        };
        match os::text::Input::open(Some(PREFS)) {
            Ok(input) => {
                let mut bytes = [0; 9];
                match input.read(&mut bytes) {
                    Ok(n) => match Preferences::decode(&bytes[..n]) {
                        Some(p) => {
                            s.prefs = p;
                            let _ = s.status.set("Preferences loaded from /data/desktop.prefs");
                        }
                        None => error(&mut s.status, "Invalid desktop preferences", os::INVALID),
                    },
                    Err(e) => error(&mut s.status, "Load preferences", e),
                }
            }
            Err(os::NOT_FOUND) => {
                let _ = s
                    .status
                    .set("Defaults active; changes save to /data/desktop.prefs");
            }
            Err(e) => error(&mut s.status, "Load preferences", e),
        }
        let _ = write!(
            s.info[0],
            "Native x86_64 | {}x{} physical | scale {}",
            width, height, scale
        );
        s.refresh();
        s
    }
    pub fn refresh(&mut self) {
        let result = (|| -> os::Result<()> {
            let mem = os::memory_info()?;
            self.info[1].set("").expect("empty");
            write!(
                self.info[1],
                "Memory: {} / {} physical pages free",
                mem.free_pages, mem.total_pages
            )
            .map_err(|_| os::TOO_LARGE)?;
            let storage = os::storage_info()?;
            self.info[2].set("").expect("empty");
            write!(
                self.info[2],
                "Storage: mounted={} readonly={} nodes={}/{}",
                storage.mounted, storage.readonly, storage.used_nodes, storage.total_nodes
            )
            .map_err(|_| os::TOO_LARGE)?;
            self.info[3].set("").expect("empty");
            match os::network_info() {
                Ok(net) => {
                    write!(
                        self.info[3],
                        "Ethernet IPv4: {}.{}.{}.{}",
                        net.address[0], net.address[1], net.address[2], net.address[3]
                    )
                    .map_err(|_| os::TOO_LARGE)?;
                }
                Err(os::NETWORK_DOWN) | Err(os::UNAVAILABLE) => {
                    self.info[3]
                        .set("Ethernet interface unavailable")
                        .map_err(|_| os::TOO_LARGE)?;
                }
                Err(e) => return Err(e),
            }
            self.info[4]
                .set("Wi-Fi: no native wireless driver; no scanning or connection support")
                .map_err(|_| os::TOO_LARGE)?;
            self.info[5]
                .set("Bluetooth: unsupported. Updates/accounts/cloud: not implemented")
                .map_err(|_| os::TOO_LARGE)?;
            Ok(())
        })();
        if let Err(e) = result {
            error(&mut self.status, "Read system state", e);
        }
    }
    fn save(&mut self, previous: Preferences) {
        let result = (|| {
            match os::create(PREFS, false) {
                Ok(()) | Err(os::EXISTS) => {}
                Err(e) => return Err(e),
            }
            let fd = os::open(PREFS, os::OPEN_WRITE | os::OPEN_TRUNCATE)?;
            let result = os::write_all(fd, &self.prefs.encode());
            let closed = os::close(fd);
            result.and(closed)?;
            os::storage_flush()
        })();
        match result {
            Ok(()) => {
                let _ = self.status.set(
                    "Preferences saved and flushed (in-place, not a power-failure transaction)",
                );
            }
            Err(e) => {
                self.prefs = previous;
                error(&mut self.status, "Save failed; appearance restored", e);
            }
        }
    }
    pub fn key(&mut self, key: u16, bytes: &[u8]) {
        if key & 128 != 0 && key < 256 {
            return;
        }
        if bytes == b"\x08" || bytes == b"\x7f" {
            self.query.pop();
        } else if bytes == b"\r" || bytes == b"\n" {
            self.refresh();
        } else {
            if bytes.iter().all(|b| (32..127).contains(b)) {
                for &b in bytes {
                    if !self.query.push(b) {
                        self.status
                            .set("Settings search is full (32 bytes); Backspace edits.")
                            .expect("bounded");
                    }
                }
            }
        }
    }
    pub fn click(&mut self, x: i32, y: i32, r: Rect) {
        if x < r.x + 180 && y >= r.y + 124 {
            let index = ((y - r.y - 124) / 36) as usize;
            if index < 5 {
                self.section = index;
                self.refresh();
            }
        } else if self.section == 1 && y >= r.y + 224 && y < r.y + 368 {
            let previous = self.prefs;
            match (y - r.y - 224) / 48 {
                0 => self.prefs.light = !self.prefs.light,
                1 => self.prefs.accent = (self.prefs.accent + 1) % 3,
                2 => self.prefs.footer = !self.prefs.footer,
                _ => return,
            }
            self.save(previous);
        }
    }
    pub fn draw(&self, row: &mut Row<'_>, r: Rect) {
        let ink = if self.prefs.light { 0x273044 } else { 0xdce1ec };
        let muted = if self.prefs.light { 0x687185 } else { 0x929bad };
        let card = if self.prefs.light { 0xffffff } else { 0x2b303b };
        row.rect(
            Rect {
                x: r.x + 1,
                y: r.y + 40,
                w: 178,
                h: r.h - 42,
            },
            if self.prefs.light { 0xe9edf4 } else { 0x262a34 },
        );
        row.rounded(
            Rect {
                x: r.x + 12,
                y: r.y + 64,
                w: 154,
                h: 36,
            },
            9,
            card,
            255,
        );
        row.sized_text(
            r.x + 24,
            r.y + 73,
            if self.query.as_str().is_empty() {
                "Search settings"
            } else {
                self.query.as_str()
            },
            muted,
            12,
        );
        let labels = ["General", "Appearance", "Displays", "Network", "Storage"];
        for (index, label) in labels.iter().enumerate() {
            let y = r.y + 124 + index as i32 * 36;
            if !self.query.as_str().is_empty() && !contains_ignore_case(label, self.query.as_str())
            {
                continue;
            }
            if self.section == index {
                row.rounded(
                    Rect {
                        x: r.x + 12,
                        y,
                        w: 154,
                        h: 32,
                    },
                    8,
                    self.prefs.accent_color(),
                    255,
                );
            }
            row.text(
                r.x + 24,
                y + 5,
                label,
                if self.section == index { 0xffffff } else { ink },
            );
        }
        let x = r.x + 198;
        let w = r.w - 216;
        row.rounded(
            Rect {
                x,
                y: r.y + 64,
                w,
                h: 134,
            },
            12,
            card,
            255,
        );
        row.sized_text(x + 20, r.y + 84, labels[self.section], ink, 24);
        row.sized_text(
            x + 20,
            r.y + 124,
            "Real native state and saved preferences",
            muted,
            12,
        );
        row.sized_text(
            x + 20,
            r.y + 150,
            "Enter refreshes system information",
            muted,
            12,
        );
        let lines: [&str; 3] = match self.section {
            1 => [
                if self.prefs.light {
                    "Theme: Light (click to change)"
                } else {
                    "Theme: Dark (click to change)"
                },
                "Accent: click to cycle blue / violet / teal",
                if self.prefs.footer {
                    "Desktop status bar: shown"
                } else {
                    "Desktop status bar: hidden"
                },
            ],
            2 => [
                self.info[0].as_str(),
                "Scale is set at launch: --scale 2",
                "HiDPI needs a physical 2560x1600 boot mode",
            ],
            3 => [
                self.info[3].as_str(),
                self.info[4].as_str(),
                self.info[5].as_str(),
            ],
            4 => [
                self.info[2].as_str(),
                "MinikFS native persistent /data volume",
                "No invented storage usage or capacity",
            ],
            _ => [
                self.info[0].as_str(),
                self.info[1].as_str(),
                self.info[2].as_str(),
            ],
        };
        for (index, line) in lines.iter().enumerate() {
            let y = r.y + 224 + index as i32 * 48;
            row.rounded(Rect { x, y, w, h: 44 }, 8, card, 255);
            let width = ((w - 28) / 8).max(1) as usize;
            for (n, part) in line.as_bytes().chunks(width).take(2).enumerate() {
                row.sized_text(
                    x + 14,
                    y + 6 + n as i32 * 16,
                    core::str::from_utf8(part).expect("ASCII"),
                    ink,
                    12,
                );
            }
        }
        let width = ((r.w - 32) / 8).max(1) as usize;
        for (i, line) in self
            .status
            .as_str()
            .as_bytes()
            .chunks(width)
            .take(2)
            .enumerate()
        {
            row.sized_text(
                r.x + 16,
                r.y + r.h - 42 + i as i32 * 16,
                core::str::from_utf8(line).expect("ASCII"),
                muted,
                12,
            );
        }
        let _ = ui::TITLE;
    }
}
fn contains_ignore_case(text: &str, query: &str) -> bool {
    text.as_bytes()
        .windows(query.len())
        .any(|part| part.eq_ignore_ascii_case(query.as_bytes()))
}
