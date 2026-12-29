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
    pdf: Option<Text<127>>,
    pub status: Text<160>,
    prompt: Text<127>,
    editing: bool,
    confirming: bool,
    trash_action: Option<TrashAction>,
    trash_nonce: u32,
    clipboard: Option<(Text<127>, bool)>,
    icons: bool,
    columns: usize,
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
            pdf: None,
            status: Text::default(),
            prompt: Text::default(),
            editing: false,
            confirming: false,
            trash_action: None,
            trash_nonce: 0,
            clipboard: None,
            icons: false,
            columns: 3,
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
                    .set("Enter opens | I list/icons | File and Edit menus show actions");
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
        if minik_apps::desktop::pdf_path(path.as_str()) {
            self.pdf = Some(path);
            return Ok(());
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
    pub fn take_pdf(&mut self) -> Option<Text<127>> {
        self.pdf.take()
    }
    pub fn pdf_result(&mut self, result: os::Result<()>) {
        match result {
            Ok(()) => self.status.set("Opened read-only PDF in Preview").expect("bounded"),
            Err(e) => error(&mut self.status, "Open PDF in Preview (close active modular app first)", e),
        }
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
    pub fn is_trash(&self) -> bool {
        self.path.as_str() == TRASH_FILES
    }
    pub fn open_trash(&mut self) -> os::Result<()> {
        trash::ensure()?;
        let mut path = Text::default();
        path.set(TRASH_FILES).expect("bounded Trash path");
        self.navigate(path)?;
        self.confirming = false;
        self.trash_action = None;
        self.editing = false;
        self.prompt.set("").expect("empty");
        self.status.set("Trash: U restores without overwrite; E confirms empty; H repairs safe pending metadata")
            .map_err(|_| os::TOO_LARGE)?;
        os::println!("files: Trash opened; no deletion");
        Ok(())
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
                    self.selected =
                        self.selected
                            .saturating_sub(if self.icons { self.columns } else { 1 });
                    Ok(())
                }
                0x150 => {
                    self.selected = (self.selected + if self.icons { self.columns } else { 1 })
                        .min(self.count.saturating_sub(1));
                    Ok(())
                }
                0x14b if self.icons => {
                    self.selected = self.selected.saturating_sub(1);
                    Ok(())
                }
                0x14d if self.icons => {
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
                    b"i" | b"I" => {
                        self.icons = !self.icons;
                        self.preview.set("").expect("empty");
                        self.status
                            .set(if self.icons {
                                "Icon view: arrows select; Enter opens; I switches to list"
                            } else {
                                "List view: arrows select; Enter opens; I switches to icons"
                            })
                            .map_err(|_| os::TOO_LARGE)
                    }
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
                    b"g" | b"G" => self.open_trash(),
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
            } else if x >= r.x + r.w - 50 {
                self.key(0, b"g");
            } else if x >= r.x + r.w - 92 {
                self.key(
                    0,
                    if self.path.as_str() == TRASH_FILES {
                        b"u"
                    } else {
                        b"t"
                    },
                );
            } else if x >= r.x + r.w - 134 {
                self.key(0, b"i");
            } else {
                self.key(0, b"/");
            }
        } else if x >= r.x + 140 && y >= r.y + 112 {
            if let Some(selected) = (0..self.count)
                .find(|index| self.entry_rect(*index, r).contains(x, y))
                .filter(|_| y < r.y + r.h - 66)
            {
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
    pub fn layout(&mut self, r: Rect) {
        self.columns = ((r.w - 156) / 156).clamp(1, 4) as usize;
    }
    pub fn path_entry(&self) -> bool {
        self.editing
    }
    pub fn modal(&self) -> bool {
        self.editing || self.confirming
    }
    fn entry_rect(&self, index: usize, r: Rect) -> Rect {
        if self.icons {
            let step = (r.w - 152) / self.columns as i32;
            Rect {
                x: r.x + 140 + index as i32 % self.columns as i32 * step,
                y: r.y + 112 + index as i32 / self.columns as i32 * 84,
                w: step - 8,
                h: 80,
            }
        } else {
            Rect {
                x: r.x + 140,
                y: r.y + 112 + index as i32 * 24,
                w: r.w - 154,
                h: 24,
            }
        }
    }
    pub fn toolbar_hover(x: i32, y: i32, r: Rect) -> Option<usize> {
        [
            r.x + 12,
            r.x + 54,
            r.x + r.w - 130,
            r.x + r.w - 88,
            r.x + r.w - 46,
        ]
        .iter()
        .position(|left| {
            Rect {
                x: *left,
                y: r.y + 48,
                w: 32,
                h: 32,
            }
            .contains(x, y)
        })
    }
    pub fn draw(&self, row: &mut Row<'_>, r: Rect, prefs: Preferences, pointer: (i32, i32)) {
        let ink = if prefs.light { 0x273044 } else { 0xe3e7e7 };
        let muted = if prefs.light { 0x687185 } else { 0x929c9e };
        let sidebar = if prefs.light { 0xe9edf4 } else { 0x1c2224 };
        row.rect(
            Rect {
                x: r.x + 132,
                y: r.y + 40,
                w: r.w - 133,
                h: r.h - 42,
            },
            if prefs.light { 0xf3f5f9 } else { 0x242b2d },
        );
        row.rect(
            Rect {
                x: r.x + 1,
                y: r.y + 40,
                w: 130,
                h: r.h - 42,
            },
            sidebar,
        );
        row.rect(
            Rect {
                x: r.x + 131,
                y: r.y + 40,
                w: 1,
                h: r.h - 42,
            },
            if prefs.light { 0xd1d7e2 } else { 0x3c484b },
        );
        row.sized_text(r.x + 16, r.y + 94, "LOCATIONS", muted, 8);
        let location = if self.path.as_str() == TRASH_FILES {
            2
        } else if self.path.as_str().starts_with("/data") {
            0
        } else {
            1
        };
        for (index, name) in ["Data", "Computer", "Trash"].iter().enumerate() {
            let y = r.y + 110 + index as i32 * 40;
            if index == location {
                row.rounded(
                    Rect {
                        x: r.x + 8,
                        y,
                        w: 116,
                        h: 32,
                    },
                    7,
                    prefs.accent_color(),
                    255,
                );
            }
            let color = if index == location { 0xffffff } else { muted };
            let x = r.x + 17;
            match index {
                0 => {
                    row.icon_round(
                        Rect {
                            x,
                            y: y + 8,
                            w: 9,
                            h: 6,
                        },
                        2,
                        color,
                        255,
                    );
                    row.icon_round(
                        Rect {
                            x,
                            y: y + 11,
                            w: 18,
                            h: 13,
                        },
                        2,
                        color,
                        255,
                    );
                    row.line((x + 3, y + 13), (x + 15, y + 13), sidebar);
                }
                1 => {
                    row.icon_round(
                        Rect {
                            x,
                            y: y + 8,
                            w: 18,
                            h: 13,
                        },
                        2,
                        color,
                        255,
                    );
                    row.icon_round(
                        Rect {
                            x: x + 2,
                            y: y + 10,
                            w: 14,
                            h: 9,
                        },
                        1,
                        sidebar,
                        255,
                    );
                    row.line((x + 9, y + 21), (x + 9, y + 25), color);
                    row.line((x + 5, y + 25), (x + 13, y + 25), color);
                }
                _ => {
                    row.line((x + 3, y + 10), (x + 15, y + 10), color);
                    row.line((x + 7, y + 7), (x + 11, y + 7), color);
                    row.line((x + 5, y + 12), (x + 6, y + 25), color);
                    row.line((x + 6, y + 25), (x + 13, y + 25), color);
                    row.line((x + 13, y + 25), (x + 14, y + 12), color);
                }
            }
            row.text(
                r.x + 41,
                y + 7,
                name,
                if index == location { 0xffffff } else { ink },
            );
        }
        for (index, left) in [
            r.x + 12,
            r.x + 54,
            r.x + r.w - 130,
            r.x + r.w - 88,
            r.x + r.w - 46,
        ]
        .into_iter()
        .enumerate()
        {
            if Self::toolbar_hover(pointer.0, pointer.1, r) == Some(index) {
                row.rounded(
                    Rect {
                        x: left,
                        y: r.y + 48,
                        w: 32,
                        h: 32,
                    },
                    6,
                    if prefs.light { 0xdce3ee } else { 0x344044 },
                    255,
                );
            }
            if index == 2 {
                for n in 0..if self.icons { 3 } else { 2 } {
                    row.rect(
                        Rect {
                            x: left + 8,
                            y: r.y + 56 + n * 5,
                            w: if self.icons { 16 } else { 6 },
                            h: 3,
                        },
                        ink,
                    );
                    if !self.icons {
                        row.rect(
                            Rect {
                                x: left + 18,
                                y: r.y + 56 + n * 5,
                                w: 6,
                                h: 3,
                            },
                            ink,
                        );
                    }
                }
            } else {
                let back = if Self::toolbar_hover(pointer.0, pointer.1, r) == Some(index) {
                    if prefs.light {
                        0xdce3ee
                    } else {
                        0x344044
                    }
                } else {
                    sidebar
                };
                match index {
                    0 => {
                        row.line((left + 19, r.y + 56), (left + 12, r.y + 64), ink);
                        row.line((left + 12, r.y + 64), (left + 19, r.y + 72), ink);
                    }
                    1 => {
                        row.circle(left + 16, r.y + 64, 7, ink);
                        row.circle(left + 16, r.y + 64, 5, back);
                        row.line((left + 22, r.y + 55), (left + 23, r.y + 62), ink);
                        row.line((left + 23, r.y + 62), (left + 17, r.y + 61), ink);
                    }
                    3 if location == 2 => {
                        row.line((left + 16, r.y + 72), (left + 16, r.y + 56), ink);
                        row.line((left + 11, r.y + 61), (left + 16, r.y + 56), ink);
                        row.line((left + 16, r.y + 56), (left + 21, r.y + 61), ink);
                    }
                    _ => {
                        row.line((left + 10, r.y + 58), (left + 22, r.y + 58), ink);
                        row.line((left + 12, r.y + 59), (left + 13, r.y + 72), ink);
                        row.line((left + 13, r.y + 72), (left + 20, r.y + 72), ink);
                        row.line((left + 20, r.y + 72), (left + 21, r.y + 59), ink);
                        row.line((left + 14, r.y + 55), (left + 18, r.y + 55), ink);
                        if index == 4 {
                            row.line((left + 24, r.y + 64), (left + 27, r.y + 67), ink);
                            row.line((left + 27, r.y + 67), (left + 24, r.y + 70), ink);
                        }
                    }
                }
            }
        }
        row.rounded(
            Rect {
                x: r.x + 104,
                y: r.y + 48,
                w: r.w - 248,
                h: 32,
            },
            7,
            if prefs.light { 0xffffff } else { 0x2b3437 },
            255,
        );
        let path = if self.editing {
            self.prompt.as_str()
        } else {
            self.path.as_str()
        };
        let available = ((r.w - 268) / ui::text_advance(12)).max(1) as usize;
        let mut end = path.len().min(available);
        while !path.is_char_boundary(end) {
            end -= 1;
        }
        row.sized_text(r.x + 114, r.y + 55, &path[..end], ink, 12);
        if !self.icons {
            row.sized_text(r.x + 146, r.y + 90, "Name", muted, 12);
            row.sized_text(r.x + r.w - 92, r.y + 90, "Size", muted, 12);
        }
        row.rect(
            Rect {
                x: r.x + 140,
                y: r.y + 107,
                w: r.w - 154,
                h: 1,
            },
            if prefs.light { 0xdce1ea } else { 0x383c46 },
        );
        for index in 0..self.count {
            if self.icons {
                let card = self.entry_rect(index, r);
                if card.y + card.h > r.y + r.h - 66 {
                    break;
                }
                if row.y < card.y || row.y >= card.y + card.h {
                    continue;
                }
                if index == self.selected {
                    row.icon_round(card, 8, prefs.accent_color(), 190);
                    row.icon_round(
                        Rect {
                            x: card.x + 1,
                            y: card.y + 1,
                            w: card.w - 2,
                            h: card.h - 2,
                        },
                        7,
                        prefs.accent_color(),
                        255,
                    );
                }
                let x = card.x + (card.w - 30) / 2;
                let directory = self.entries[index].kind == 1;
                row.icon_round(
                    Rect {
                        x: x + 1,
                        y: card.y + 10,
                        w: 30,
                        h: 32,
                    },
                    4,
                    0,
                    28,
                );
                row.icon_round(
                    Rect {
                        x,
                        y: card.y + if directory { 12 } else { 8 },
                        w: 30,
                        h: if directory { 26 } else { 32 },
                    },
                    4,
                    if directory { 0x70b9df } else { 0xe1e7e8 },
                    255,
                );
                if directory {
                    row.icon_round(
                        Rect {
                            x,
                            y: card.y + 8,
                            w: 14,
                            h: 8,
                        },
                        2,
                        0x9ad5ee,
                        255,
                    );
                } else {
                    row.icon_triangle(
                        [
                            (x + 22, card.y + 8),
                            (x + 22, card.y + 16),
                            (x + 30, card.y + 16),
                        ],
                        0xb5c9d3,
                    );
                    for line in 0..4 {
                        row.rect(
                            Rect {
                                x: x + 6,
                                y: card.y + 16 + line * 4,
                                w: 18 - line % 2 * 4,
                                h: 1,
                            },
                            0x8d9fa7,
                        );
                    }
                }
                let name = if self.labels[index].as_str().is_empty() {
                    os::name(&self.entries[index].name).unwrap_or("[unsupported filename]")
                } else {
                    self.labels[index].as_str()
                };
                let mut end = 0;
                let mut width = 0;
                for byte in name.bytes() {
                    let advance = ui::ui_advance(byte);
                    if width + advance > card.w - 16 {
                        break;
                    }
                    width += advance;
                    end += 1;
                }
                while !name.is_char_boundary(end) {
                    end -= 1;
                }
                let name = &name[..end];
                let width: i32 = name.bytes().map(ui::ui_advance).sum();
                row.text(
                    card.x + (card.w - width) / 2,
                    card.y + 48,
                    name,
                    if index == self.selected {
                        0xffffff
                    } else {
                        ink
                    },
                );
                continue;
            }
            let y = r.y + 112 + index as i32 * 24;
            if y + 24 > r.y + r.h - 66 {
                break;
            }
            if row.y < y || row.y >= y + 24 {
                continue;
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
            } else if index % 2 == 1 {
                row.rounded(
                    Rect {
                        x: r.x + 140,
                        y,
                        w: r.w - 154,
                        h: 24,
                    },
                    4,
                    if prefs.light { 0xebeff5 } else { 0x262831 },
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
            let directory = self.entries[index].kind == 1;
            row.rounded(
                Rect {
                    x: r.x + 150,
                    y: y + 6,
                    w: 15,
                    h: 13,
                },
                2,
                if directory { 0x8fc9ec } else { 0xe1e8f3 },
                255,
            );
            if directory {
                row.rect(
                    Rect {
                        x: r.x + 150,
                        y: y + 4,
                        w: 7,
                        h: 3,
                    },
                    0xb6dff5,
                );
            } else {
                row.rect(
                    Rect {
                        x: r.x + 153,
                        y: y + 10,
                        w: 8,
                        h: 1,
                    },
                    0x9aa8bc,
                );
                row.rect(
                    Rect {
                        x: r.x + 153,
                        y: y + 13,
                        w: 6,
                        h: 1,
                    },
                    0x9aa8bc,
                );
            }
            let name = if self.labels[index].as_str().is_empty() {
                name
            } else {
                self.labels[index].as_str()
            };
            let mut end = 0;
            let mut used = 0;
            for byte in name.bytes() {
                used += ui::ui_advance(byte);
                if used > r.w - 292 {
                    break;
                }
                end += 1;
            }
            while !name.is_char_boundary(end) {
                end -= 1;
            }
            row.text(r.x + 176, y + 2, &name[..end], color);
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
        row.rect(
            Rect {
                x: r.x + 140,
                y: r.y + r.h - 64,
                w: r.w - 154,
                h: 1,
            },
            if prefs.light { 0xdce1ea } else { 0x383c46 },
        );
        let mut details = Text::<48>::default();
        let _ = write!(
            details,
            "{} items{}",
            self.count,
            if self.more { " on this page" } else { "" }
        );
        row.sized_text(r.x + r.w - 160, r.y + r.h - 58, details.as_str(), muted, 12);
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
    pub background_request: Option<(u8, u8)>,
    pub thumbnails: Option<minik_apps::world::Thumbnails>,
    pub need_thumbnails: bool,
    pub status: Text<160>,
    query: Text<32>,
    section: usize,
    info: [Text<96>; 6],
}
impl Settings {
    pub fn photo_rect(r: Rect, index: usize) -> Rect {
        let stride = (r.w - 216) / 3;
        Rect {
            x: r.x + 198 + index as i32 % 3 * stride,
            y: r.y + 448 + index as i32 / 3 * 74,
            w: (stride - 6).min(180),
            h: 72,
        }
    }
    pub fn new(width: u64, height: u64, scale: i32) -> Self {
        let mut s = Self {
            prefs: Preferences::default(),
            background_request: None,
            thumbnails: None,
            need_thumbnails: false,
            status: Text::default(),
            query: Text::default(),
            section: 0,
            info: core::array::from_fn(|_| Text::default()),
        };
        match os::text::Input::open(Some(PREFS)) {
            Ok(input) => {
                let mut bytes = [0; 13];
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
    pub fn save(&mut self, previous: Preferences) -> bool {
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
                os::println!("preferences: saved backgrounds={:?}", self.prefs.backgrounds);
                let _ = self.status.set(
                    "Preferences saved and flushed (in-place, not a power-failure transaction)",
                );
                true
            }
            Err(e) => {
                self.prefs = previous;
                error(&mut self.status, "Save failed; appearance restored", e);
                false
            }
        }
    }
    pub fn toggle_appearance(&mut self) {
        let previous = self.prefs;
        self.prefs.light = !self.prefs.light;
        self.save(previous);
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
    pub fn click(&mut self, x: i32, y: i32, r: Rect, workspace: u8) {
        if self.section == 1 && x >= r.x + 198 && y >= r.y + 420 && y < r.y + 448 {
            let previous = self.prefs;
            self.prefs.motion = !self.prefs.motion;
            self.save(previous);
            return;
        }
        if self.section == 1 && x >= r.x + 198 && y >= r.y + 448 {
            for index in 0..6 {
                if Self::photo_rect(r, index).contains(x, y) {
                    self.background_request = Some((workspace, index as u8 + 3));
                    return;
                }
            }
        }
        if x < r.x + 180 && y >= r.y + 124 {
            let index = ((y - r.y - 124) / 36) as usize;
            if index < 5 {
                self.section = index;
                self.need_thumbnails = index == 1 && self.thumbnails.is_none();
                self.refresh();
            }
        } else if self.section == 1 && y >= r.y + 224 && y < r.y + 416 {
            if y < r.y + 272 {
                self.toggle_appearance();
                return;
            }
            let previous = self.prefs;
            match (y - r.y - 224) / 48 {
                1 => self.prefs.accent = (self.prefs.accent + 1) % 3,
                2 => self.prefs.footer = !self.prefs.footer,
                3 => {
                    self.background_request = Some((
                        workspace,
                        (self.prefs.backgrounds[workspace as usize] + 1) % 3,
                    ));
                    return;
                }
                _ => return,
            }
            self.save(previous);
        }
    }
    pub fn draw(&self, row: &mut Row<'_>, r: Rect, workspace: u8) {
        let ink = if self.prefs.light { 0x273044 } else { 0xdce1ec };
        let muted = if self.prefs.light { 0x687185 } else { 0x929bad };
        let card = if self.prefs.light { 0xffffff } else { 0x2b303b };
        if self.section == 1 {
            row.sized_text(
                r.x + 218,
                r.y + 423,
                if self.prefs.motion && self.prefs.backgrounds[workspace as usize] < 3 {
                    "Photo motion: on (choose a photo)"
                } else if self.prefs.motion {
                    "Photo motion: on (pauses during input)"
                } else {
                    "Photo motion: off - static (click)"
                },
                ink,
                12,
            );
            for (index, item) in minik_apps::world::PHOTOS.iter().enumerate() {
                let b = Self::photo_rect(r, index);
                row.rect(
                    b,
                    if self.prefs.backgrounds[workspace as usize] == index as u8 + 3 {
                        self.prefs.accent_color()
                    } else {
                        card
                    },
                );
                if let Some(thumbs) = &self.thumbnails {
                    for px in 0..96 {
                        let py = row.y - b.y - 2;
                        if (0..60).contains(&py) {
                            row.rect(
                                Rect {
                                    x: b.x + 2 + px,
                                    y: b.y + 2 + py,
                                    w: 1,
                                    h: 1,
                                },
                                thumbs.pixel(index, px as u32, py as u32),
                            );
                        }
                    }
                }
                row.sized_text(b.x + 2, b.y + 64, item.name, ink, 8);
            }
        }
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
            let badge = Rect {
                x: r.x + 20,
                y: y + 6,
                w: 20,
                h: 20,
            };
            let tint = [0x788a9d, 0x8c65d1, 0x398adb, 0x24a284, 0xc78743][index];
            row.icon_round(badge, 5, tint, 255);
            let bx = badge.x;
            let by = badge.y;
            match index {
                0 => {
                    for n in 0..3 {
                        row.line(
                            (bx + 4, by + 5 + n * 5),
                            (bx + 16, by + 5 + n * 5),
                            0xffffff,
                        );
                        row.icon_round(
                            Rect {
                                x: bx + 6 + n * 3,
                                y: by + 3 + n * 5,
                                w: 3,
                                h: 4,
                            },
                            1,
                            0xffffff,
                            255,
                        );
                    }
                }
                1 => {
                    row.icon_round(
                        Rect {
                            x: bx + 4,
                            y: by + 4,
                            w: 12,
                            h: 12,
                        },
                        6,
                        0xffffff,
                        255,
                    );
                    row.icon_round(
                        Rect {
                            x: bx + 9,
                            y: by + 3,
                            w: 8,
                            h: 11,
                        },
                        5,
                        tint,
                        255,
                    );
                }
                2 => {
                    row.icon_round(
                        Rect {
                            x: bx + 3,
                            y: by + 4,
                            w: 14,
                            h: 10,
                        },
                        2,
                        0xffffff,
                        255,
                    );
                    row.rect(
                        Rect {
                            x: bx + 5,
                            y: by + 6,
                            w: 10,
                            h: 6,
                        },
                        tint,
                    );
                    row.line((bx + 10, by + 14), (bx + 10, by + 17), 0xffffff);
                    row.line((bx + 7, by + 17), (bx + 13, by + 17), 0xffffff);
                }
                3 => {
                    row.line((bx + 10, by + 6), (bx + 10, by + 11), 0xffffff);
                    row.line((bx + 5, by + 11), (bx + 15, by + 11), 0xffffff);
                    for (x, y) in [(8, 3), (3, 12), (13, 12)] {
                        row.icon_round(
                            Rect {
                                x: bx + x,
                                y: by + y,
                                w: 4,
                                h: 5,
                            },
                            1,
                            0xffffff,
                            255,
                        );
                    }
                }
                _ => {
                    row.icon_round(
                        Rect {
                            x: bx + 3,
                            y: by + 5,
                            w: 14,
                            h: 11,
                        },
                        3,
                        0xffffff,
                        255,
                    );
                    row.icon_round(
                        Rect {
                            x: bx + 5,
                            y: by + 7,
                            w: 10,
                            h: 7,
                        },
                        2,
                        tint,
                        255,
                    );
                    row.rect(
                        Rect {
                            x: bx + 12,
                            y: by + 11,
                            w: 2,
                            h: 2,
                        },
                        0xffffff,
                    );
                }
            }
            row.text(
                r.x + 48,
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
        row.text(
            x + 20,
            r.y + 84,
            if self.section == 1 {
                [
                    "Appearance - Workspace 1",
                    "Appearance - Workspace 2",
                    "Appearance - Workspace 3",
                    "Appearance - Workspace 4",
                ][workspace as usize]
            } else {
                labels[self.section]
            },
            ink,
        );
        row.sized_text(
            x + 20,
            r.y + 124,
            if self.section == 1 {
                "Background changes only this workspace"
            } else {
                "Real native state and saved preferences"
            },
            muted,
            12,
        );
        row.sized_text(
            x + 20,
            r.y + 150,
            if self.section == 1 {
                "Theme, accent and photo motion are shared"
            } else {
                "Enter refreshes system information"
            },
            muted,
            12,
        );
        let lines: [&str; 4] = match self.section {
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
                match self.prefs.backgrounds[workspace as usize] {
                    1 => "Built-in background: Sunset (click)",
                    2 => "Built-in background: Graphite (click)",
                    0 => "Built-in background: Aurora (click)",
                    _ => "Photograph selected (click for original backgrounds)",
                },
            ],
            2 => [
                self.info[0].as_str(),
                "Scale is set at launch: --scale 2",
                "HiDPI needs a physical 2560x1600 boot mode",
                "",
            ],
            3 => [
                self.info[3].as_str(),
                self.info[4].as_str(),
                self.info[5].as_str(),
                "",
            ],
            4 => [
                self.info[2].as_str(),
                "MinikFS native persistent /data volume",
                "No invented storage usage or capacity",
                "",
            ],
            _ => [
                self.info[0].as_str(),
                self.info[1].as_str(),
                self.info[2].as_str(),
                "",
            ],
        };
        row.icon_round(
            Rect {
                x,
                y: r.y + 224,
                w,
                h: if self.section == 1 { 188 } else { 140 },
            },
            12,
            card,
            255,
        );
        for (index, line) in lines.iter().enumerate() {
            if index == 3 && self.section != 1 {
                continue;
            }
            let y = r.y + 224 + index as i32 * 48;
            if index != 0 {
                row.rect(
                    Rect {
                        x: x + 14,
                        y: y - 2,
                        w: w - 28,
                        h: 1,
                    },
                    if self.prefs.light { 0xe4e8ee } else { 0x3b414c },
                );
            }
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
