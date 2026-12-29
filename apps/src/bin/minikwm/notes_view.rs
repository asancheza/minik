use super::{os, Rect, Row};
use core::fmt::Write;
use minik_apps::{
    desktop::{CalendarDate, Text},
    notes::{fingerprint, matches, Note, RECORD_BYTES},
    ui,
};

const ROOT: &str = "/data/desktop-notes";
const LIMIT: usize = 32;
#[derive(Default)]
struct Header {
    path: Text<127>,
    title: Text<64>,
    preview: Text<96>,
    folder: u8,
    pinned: bool,
    modified: u64,
    matches: bool,
}
pub struct State {
    headers: [Header; LIMIT],
    count: usize,
    selected: Option<usize>,
    note: Note,
    record: [u8; RECORD_BYTES],
    path: Text<127>,
    saved_hash: Option<u64>,
    active: bool,
    folder: Option<u8>,
    query: Text<64>,
    field: u8,
    top: usize,
    list_top: usize,
    modified: bool,
    last_edit: u64,
    search_pending: bool,
    nonce: u64,
    confirming: u8,
    status: Text<160>,
    dirty: bool,
    columns: usize,
    rows: usize,
    list_rows: usize,
}
pub struct Notes(&'static mut State);
impl core::ops::Deref for Notes {
    type Target = State;
    fn deref(&self) -> &State {
        self.0
    }
}
impl core::ops::DerefMut for Notes {
    fn deref_mut(&mut self) -> &mut State {
        self.0
    }
}
impl Drop for Notes {
    fn drop(&mut self) {
        if let Err(error) = os::memory::unmap(
            self.0 as *mut State as u64,
            core::mem::size_of::<State>().div_ceil(os::PAGE_SIZE),
        ) {
            os::eprintln!("notes: cleanup failed {}", error);
        }
    }
}
impl Notes {
    #[inline(never)]
    pub fn new() -> os::Result<Self> {
        let pointer = os::memory::reserve(
            core::mem::size_of::<State>().div_ceil(os::PAGE_SIZE),
            os::VM_READ | os::VM_WRITE,
        )? as *mut State;
        let mut notes = unsafe {
            // Keep bounded note data in the mapping, not on the 64 KiB stack.
            for index in 0..LIMIT {
                core::ptr::addr_of_mut!((*pointer).headers)
                    .cast::<Header>()
                    .add(index)
                    .write(Header::default());
            }
            core::ptr::addr_of_mut!((*pointer).count).write(0);
            core::ptr::addr_of_mut!((*pointer).selected).write(None);
            core::ptr::addr_of_mut!((*pointer).note).write(Note::default());
            core::ptr::addr_of_mut!((*pointer).record).write_bytes(0, 1);
            core::ptr::addr_of_mut!((*pointer).path).write(Text::default());
            core::ptr::addr_of_mut!((*pointer).saved_hash).write(None);
            core::ptr::addr_of_mut!((*pointer).active).write(false);
            core::ptr::addr_of_mut!((*pointer).folder).write(None);
            core::ptr::addr_of_mut!((*pointer).query).write(Text::default());
            core::ptr::addr_of_mut!((*pointer).field).write(2);
            core::ptr::addr_of_mut!((*pointer).top).write(0);
            core::ptr::addr_of_mut!((*pointer).list_top).write(0);
            core::ptr::addr_of_mut!((*pointer).modified).write(false);
            core::ptr::addr_of_mut!((*pointer).last_edit).write(0);
            core::ptr::addr_of_mut!((*pointer).search_pending).write(false);
            core::ptr::addr_of_mut!((*pointer).nonce).write(0);
            core::ptr::addr_of_mut!((*pointer).confirming).write(0);
            core::ptr::addr_of_mut!((*pointer).status).write(Text::default());
            core::ptr::addr_of_mut!((*pointer).dirty).write(true);
            core::ptr::addr_of_mut!((*pointer).columns).write(64);
            core::ptr::addr_of_mut!((*pointer).rows).write(17);
            core::ptr::addr_of_mut!((*pointer).list_rows).write(4);
            Self(&mut *pointer)
        };
        let result = (|| {
            match os::create(ROOT, true) {
                Ok(()) => (),
                Err(os::EXISTS) if os::control::stat(ROOT)?.kind == 1 => (),
                Err(e) => return Err(e),
            }
            notes.refresh()?;
            notes
                .status
                .set("Local notes / Ctrl-N new / Ctrl-S save / Ctrl-F search")
                .expect("bounded");
            Ok(())
        })();
        notes.report(result);
        Ok(notes)
    }
    fn report(&mut self, result: os::Result<()>) {
        if let Err(error) = result {
            self.status.set("").expect("empty");
            write!(
                self.status,
                "Notes: {} ({}). Draft retained; retry Save or Revert.",
                os::error_message(error),
                error
            )
            .expect("bounded");
            os::eprintln!("notes: operation failed {}", error);
        }
        self.dirty = true;
        self.trace();
    }
    #[inline(never)]
    fn read<'a>(path: &str, bytes: &'a mut [u8; RECORD_BYTES]) -> os::Result<&'a str> {
        let input = os::text::Input::open(Some(path))?;
        let mut size = 0;
        while size < bytes.len() {
            let count = input.read(&mut bytes[size..])?;
            if count == 0 {
                break;
            }
            size += count;
        }
        let mut extra = [0];
        if input.read(&mut extra)? != 0 {
            return Err(os::TOO_LARGE);
        }
        core::str::from_utf8(&bytes[..size]).map_err(|_| os::INVALID)
    }
    fn refresh(&mut self) -> os::Result<()> {
        self.count = 0;
        for index in 0..256 {
            let Some(entry) = os::read_dir(ROOT, index)? else {
                break;
            };
            let name = os::name(&entry.name)?;
            if entry.kind == 1 || !name.ends_with(".mnote") {
                continue;
            }
            if self.count == LIMIT {
                return Err(os::TOO_LARGE);
            }
            let path = minik_apps::desktop::child_path(ROOT, name).map_err(|_| os::INVALID)?;
            let value = Self::read(path.as_str(), &mut self.0.record)?;
            let (title, body, folder, pinned, modified) =
                Note::metadata(value).ok_or(os::INVALID)?;
            let mut header = Header::default();
            header.path = path;
            header.title.set(title).map_err(|_| os::INVALID)?;
            for byte in body.bytes().take(96) {
                header.preview.push(if byte == b'\n' || byte == b'\t' {
                    b' '
                } else {
                    byte
                });
            }
            header.folder = folder;
            header.pinned = pinned;
            header.modified = modified;
            header.matches = matches(title, body, self.0.query.as_str());
            let index = self.count;
            self.headers[index] = header;
            self.count += 1;
        }
        let count = self.count;
        self.headers[..count].sort_unstable_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then(b.modified.cmp(&a.modified))
                .then(a.path.as_str().cmp(b.path.as_str()))
        });
        self.selected =
            (0..self.count).find(|&i| self.headers[i].path.as_str() == self.path.as_str());
        Ok(())
    }
    fn visible(&self, index: usize) -> bool {
        let header = &self.headers[index];
        header.matches
            && match self.folder {
                Some(folder) => header.folder == folder,
                None => header.folder != 2,
            }
    }
    fn visible_index(&self, position: usize) -> Option<usize> {
        (0..self.count)
            .filter(|&index| self.visible(index))
            .nth(position)
    }
    fn save(&mut self) -> os::Result<()> {
        if !self.active || !self.modified {
            return Ok(());
        }
        if let Some(expected) = self.saved_hash {
            if fingerprint(Self::read(self.0.path.as_str(), &mut self.0.record)?.as_bytes())
                != expected
            {
                return Err(os::BUSY);
            }
        } else {
            match os::control::stat(self.path.as_str()) {
                Err(os::NOT_FOUND) => (),
                Ok(_) => return Err(os::EXISTS),
                Err(error) => return Err(error),
            }
        }
        let time_error = match os::unix_time() {
            Ok(seconds) => {
                self.note.modified = seconds;
                None
            }
            Err(error) => {
                self.note.modified = 0;
                os::eprintln!("notes: RTC unavailable {}", error);
                Some(error)
            }
        };
        let state = &mut *self.0;
        let encoded_len = state
            .note
            .encode_into(&mut state.record)
            .map_err(|_| os::TOO_LARGE)?;
        self.nonce += 1;
        let mut temporary = Text::<127>::default();
        write!(
            temporary,
            "{}/save-{}-{}.pending",
            ROOT,
            os::monotonic_ms()?,
            self.nonce
        )
        .map_err(|_| os::TOO_LARGE)?;
        os::create(temporary.as_str(), false)?;
        let result = (|| {
            let fd = os::open(temporary.as_str(), os::OPEN_WRITE)?;
            let written = os::write_all(fd, &self.record[..encoded_len]);
            let closed = os::close(fd);
            written.and(closed)?;
            os::storage_flush()?;
            os::rename(temporary.as_str(), self.path.as_str())?;
            self.saved_hash = Some(fingerprint(&self.record[..encoded_len]));
            os::storage_flush()
        })();
        if let Err(error) = result {
            match os::unlink(temporary.as_str()) {
                Ok(()) | Err(os::NOT_FOUND) => (),
                Err(cleanup) => os::eprintln!("notes: pending-file cleanup failed {}", cleanup),
            }
            return Err(error);
        }
        self.saved_hash = Some(fingerprint(&self.record[..encoded_len]));
        self.modified = false;
        self.note.body.dirty = false;
        self.refresh()?;
        self.status
            .set(if time_error.is_some() {
                "Saved locally; RTC unavailable, no timestamp."
            } else {
                "Saved locally"
            })
            .expect("bounded");
        os::println!(
            "notes-ui: saved bytes={} folder={}",
            self.note.body.len,
            self.note.folder
        );
        Ok(())
    }
    fn select(&mut self, index: usize) -> os::Result<()> {
        self.save()?;
        let path = self.headers[index].path.clone();
        let value = Self::read(path.as_str(), &mut self.0.record)?;
        let note = Note::parse(value).ok_or(os::INVALID)?;
        let hash = fingerprint(value.as_bytes());
        self.note = note;
        self.path = path;
        self.saved_hash = Some(hash);
        self.selected = Some(index);
        self.active = true;
        self.modified = false;
        self.top = 0;
        self.field = 1;
        self.status
            .set("Local note / Tab switches title and body / Ctrl-S saves")
            .expect("bounded");
        Ok(())
    }
    fn create(&mut self) -> os::Result<()> {
        self.save()?;
        if self.count == LIMIT {
            return Err(os::TOO_LARGE);
        }
        let now = os::monotonic_ms()?;
        let mut path = Text::<127>::default();
        for _ in 0..=LIMIT {
            self.nonce += 1;
            path.set("").expect("empty");
            write!(path, "{}/note-{}-{}.mnote", ROOT, now, self.nonce)
                .map_err(|_| os::TOO_LARGE)?;
            match os::control::stat(path.as_str()) {
                Err(os::NOT_FOUND) => break,
                Ok(_) => continue,
                Err(error) => return Err(error),
            }
        }
        match os::control::stat(path.as_str()) {
            Err(os::NOT_FOUND) => (),
            Ok(_) => return Err(os::EXISTS),
            Err(error) => return Err(error),
        }
        self.path = path;
        self.query.set("").expect("empty");
        self.search_pending = false;
        if self.folder == Some(2) {
            self.folder = Some(0);
        }
        self.note = Note::default();
        self.note.folder = if self.folder == Some(1) { 1 } else { 0 };
        self.saved_hash = None;
        self.active = true;
        self.selected = None;
        self.field = 0;
        self.top = 0;
        self.changed();
        self.status
            .set("New local note / title up to64 bytes / body up to8192 ASCII bytes")
            .expect("bounded");
        Ok(())
    }
    fn changed(&mut self) {
        self.modified = true;
        self.status
            .set("Editing / unsaved local draft / autosave after a pause")
            .expect("bounded");
        match os::monotonic_ms() {
            Ok(now) => self.last_edit = now,
            Err(error) => {
                self.last_edit = u64::MAX;
                os::eprintln!("notes: edit clock unavailable {}", error);
            }
        }
        self.dirty = true;
    }
    pub fn close(&mut self) -> bool {
        let result = self.save();
        let saved = result.is_ok();
        self.report(result);
        saved
    }
    pub fn modal(&self) -> bool {
        self.confirming != 0
    }
    pub fn service(&mut self, now: u64) {
        if self.modified && self.last_edit != u64::MAX && now.saturating_sub(self.last_edit) >= 900
        {
            self.last_edit = u64::MAX;
            let result = self.save();
            self.report(result);
        }
        if self.search_pending && now.saturating_sub(self.last_edit) >= 350 {
            self.search_pending = false;
            let result = self.refresh();
            self.report(result);
        }
    }
    pub fn wake_deadline(&self) -> u64 {
        let save = if self.modified && self.last_edit != u64::MAX {
            self.last_edit.saturating_add(900)
        } else {
            u64::MAX
        };
        let search = if self.search_pending {
            self.last_edit.saturating_add(350)
        } else {
            u64::MAX
        };
        save.min(search)
    }
    pub fn take_dirty(&mut self) -> bool {
        core::mem::replace(&mut self.dirty, false)
    }
    pub fn layout(&mut self, r: Rect) {
        self.columns = (r.w - 464).max(20) as usize;
        self.rows = ((r.h - 220) / 22).max(1) as usize;
        self.list_rows = ((r.h - 180) / 84).max(1) as usize;
    }
    fn visual_line(&self, cursor: usize) -> usize {
        let mut line = 0;
        let bytes = &self.note.body.bytes[..self.note.body.len];
        let mut start = 0;
        while start < cursor {
            let end = self.line_end(bytes, start, self.columns);
            if end > cursor
                || end == cursor && (bytes.get(end) == Some(&b'\n') || end == bytes.len())
            {
                break;
            }
            start = if bytes.get(end) == Some(&b'\n') {
                end + 1
            } else {
                end
            };
            line += 1;
        }
        line
    }
    fn line_end(&self, bytes: &[u8], start: usize, width: usize) -> usize {
        let mut pixels = 0;
        let mut end = start;
        while end < bytes.len() && bytes[end] != b'\n' {
            let advance = ui::ui_advance(if bytes[end] == b'\t' {
                b' '
            } else {
                bytes[end]
            }) as usize;
            if end > start && pixels + advance > width {
                break;
            }
            pixels += advance;
            end += 1;
        }
        end
    }
    pub fn trace(&self) {
        os::println!("notes-ui: count={} active={} field={} folder={:?} modified={} bytes={} query={} confirm={} visible={}",
            self.count,self.active,self.field,self.folder,self.modified,self.note.body.len,self.query.as_str().len(),self.confirming,
            (0..self.count).filter(|&i|self.visible(i)).count());
    }
    fn confirmed(&mut self) -> os::Result<()> {
        match self.confirming {
            1 => {
                self.note.folder = 2;
                self.changed();
                self.save()?;
            }
            2 => {
                if self.saved_hash.is_some() {
                    let value = Self::read(self.0.path.as_str(), &mut self.0.record)?;
                    let note = Note::parse(value).ok_or(os::INVALID)?;
                    let hash = fingerprint(value.as_bytes());
                    self.note = note;
                    self.saved_hash = Some(hash);
                } else {
                    self.active = false;
                    self.note = Note::default();
                }
                self.modified = false;
                self.status
                    .set("Draft reverted; saved file unchanged")
                    .expect("bounded");
            }
            _ => (),
        }
        self.confirming = 0;
        Ok(())
    }
    pub fn key(&mut self, code: u16, bytes: &[u8]) {
        if code & 128 != 0 {
            return;
        }
        if bytes.is_empty()
            && !matches!(
                code,
                0x148 | 0x150 | 0x14b | 0x14d | 0x147 | 0x14f | 0x149 | 0x151 | 0x153
            )
        {
            return;
        }
        if self.confirming != 0 {
            let result = match bytes {
                b"\r" | b"\n" => self.confirmed(),
                b"\x1b" => {
                    self.confirming = 0;
                    Ok(())
                }
                _ => return,
            };
            self.report(result);
            return;
        }
        let result = match bytes {
            [14] => self.create(),
            [19] => self.save(),
            [6] => self.save().map(|_| {
                self.field = 2;
            }),
            [12] => {
                self.field = 3;
                Ok(())
            }
            [9] => {
                self.field = if self.field == 0 { 1 } else { 0 };
                Ok(())
            }
            [27] => {
                self.field = 1;
                Ok(())
            }
            _ if self.field == 2 => {
                for &byte in bytes {
                    if byte == 8 || byte == 127 {
                        self.query.pop();
                    } else if (32..127).contains(&byte) && !self.query.push(byte) {
                        self.report(Err(os::TOO_LARGE));
                        return;
                    }
                }
                self.search_pending = true;
                match os::monotonic_ms() {
                    Ok(now) => self.last_edit = now,
                    Err(error) => {
                        self.search_pending = false;
                        self.report(Err(error));
                        return;
                    }
                }
                self.status
                    .set("Searching full local titles and bodies...")
                    .expect("bounded");
                Ok(())
            }
            _ if self.field == 3 => {
                let position = (0..self.count)
                    .filter(|&i| self.visible(i))
                    .position(|i| Some(i) == self.selected)
                    .unwrap_or(0);
                let next = if code == 0x148 {
                    position.saturating_sub(1)
                } else if code == 0x150 {
                    position + 1
                } else {
                    position
                };
                if let Some(index) = self.visible_index(next) {
                    let result = self.select(index);
                    self.field = 3;
                    if next < self.list_top {
                        self.list_top = next;
                    }
                    if next >= self.list_top + self.list_rows {
                        self.list_top = next + 1 - self.list_rows;
                    }
                    result
                } else {
                    Ok(())
                }
            }
            _ if self.active && self.note.folder != 2 && self.field == 0 => {
                for &byte in bytes {
                    if byte == 8 || byte == 127 {
                        self.note.title.pop();
                        self.changed();
                    } else if byte == 13 {
                        self.field = 1;
                    } else if (32..127).contains(&byte) {
                        if !self.note.title.push(byte) {
                            self.report(Err(os::TOO_LARGE));
                            return;
                        }
                        self.changed();
                    }
                }
                Ok(())
            }
            _ if self.active && self.note.folder != 2 => {
                let before = self.note.body.cursor;
                let old_len = self.note.body.len;
                let mut edited = false;
                match code {
                    0x14b => self.note.body.cursor = before.saturating_sub(1),
                    0x14d => self.note.body.cursor = (before + 1).min(self.note.body.len),
                    0x148 => self.note.body.vertical(false),
                    0x150 => self.note.body.vertical(true),
                    0x147 => self.note.body.cursor = self.note.body.line_start(),
                    0x14f => {
                        self.note.body.cursor = self.note.body.bytes[before..self.note.body.len]
                            .iter()
                            .position(|&b| b == b'\n')
                            .map_or(self.note.body.len, |p| before + p)
                    }
                    0x153 => self.note.body.delete(),
                    0x149 => self.top = self.top.saturating_sub(12),
                    0x151 => {
                        self.top = self.top.saturating_add(12).min(
                            self.visual_line(self.note.body.len)
                                .saturating_sub(self.rows - 1),
                        )
                    }
                    _ => {
                        for &byte in bytes {
                            if byte == 8 || byte == 127 {
                                self.note.body.backspace();
                            } else if (32..127).contains(&byte) || byte == 13 {
                                if !self.note.body.insert(if byte == 13 { b'\n' } else { byte }) {
                                    self.report(Err(os::TOO_LARGE));
                                    return;
                                }
                                edited = true;
                            }
                        }
                    }
                }
                if edited || self.note.body.len != old_len {
                    self.changed();
                }
                if !matches!(code, 0x149 | 0x151) {
                    let line = self.visual_line(self.note.body.cursor);
                    if line < self.top {
                        self.top = line;
                    }
                    if line >= self.top + self.rows {
                        self.top = line + 1 - self.rows;
                    }
                }
                Ok(())
            }
            _ => Ok(()),
        };
        self.report(result);
    }
    pub fn click(&mut self, x: i32, y: i32, r: Rect) {
        if self.confirming != 0 {
            self.confirming = 0;
            self.dirty = true;
            return;
        }
        let result = (|| {
            if y >= r.y + 48 && y < r.y + 82 {
                let button = (x - (r.x + 180)) / 76;
                if x < r.x + 180 {
                    self.save()?;
                    self.field = 2;
                } else {
                    match button {
                        0 => self.create()?,
                        1 => self.save()?,
                        2 if self.active => {
                            self.note.pinned = !self.note.pinned;
                            self.changed();
                            self.save()?;
                        }
                        3 if self.active && self.note.folder == 2 => {
                            self.note.folder = 0;
                            self.changed();
                            self.save()?;
                        }
                        3 if self.active => self.confirming = 1,
                        4 if self.active => self.confirming = 2,
                        _ => (),
                    }
                }
            } else if x >= r.x + 350 && x < r.x + 420 && y >= r.y + 96 && y < r.y + 130 {
                let count = (0..self.count).filter(|&i| self.visible(i)).count();
                self.list_top = if x < r.x + 384 {
                    self.list_top.saturating_sub(1)
                } else {
                    (self.list_top + 1).min(count.saturating_sub(self.list_rows))
                };
            } else if x < r.x + 170 && y >= r.y + 126 && y < r.y + 350 {
                self.save()?;
                let item = ((y - r.y - 126) / 56) as u8;
                self.folder = if item == 0 { None } else { Some(item - 1) };
                self.list_top = 0;
                if let Some(index) = self.visible_index(0) {
                    self.select(index)?;
                } else {
                    self.active = false;
                }
            } else if x >= r.x + 170 && x < r.x + 420 && y >= r.y + 130 {
                if let Some(index) =
                    self.visible_index(self.list_top + ((y - r.y - 130) / 84) as usize)
                {
                    self.select(index)?;
                }
            } else if x >= r.x + 442 && self.active {
                self.field = if y < r.y + 155 { 0 } else { 1 };
                if self.field == 1 && y >= r.y + 176 && y < r.y + r.h - 30 {
                    let target = self.top + ((y - r.y - 176) / 22) as usize;
                    let bytes = &self.note.body.bytes[..self.note.body.len];
                    let mut start = 0;
                    let mut visual = 0;
                    let mut caret = bytes.len();
                    loop {
                        let end = self.line_end(bytes, start, self.columns);
                        if visual == target {
                            let mut px = r.x + 444;
                            caret = start;
                            for &b in &bytes[start..end] {
                                let width = ui::ui_advance(if b == b'\t' { b' ' } else { b });
                                if x < px + width / 2 {
                                    break;
                                }
                                px += width;
                                caret += 1;
                            }
                            break;
                        }
                        if end == bytes.len() {
                            break;
                        }
                        start = if bytes[end] == b'\n' { end + 1 } else { end };
                        visual += 1;
                    }
                    self.note.body.cursor = caret;
                }
            }
            Ok(())
        })();
        self.report(result);
    }
    pub fn draw(&self, row: &mut Row<'_>, r: Rect, light: bool) {
        let (body, side, list, fg, muted, line, selection) = if light {
            (
                0xfafaf8, 0xe9eae7, 0xf2f3f0, 0x202522, 0x657069, 0xd3d7d1, 0xe7d28e,
            )
        } else {
            (
                0x202322, 0x1a201f, 0x242a29, 0xeeeae1, 0x929c99, 0x39413e, 0x4b4638,
            )
        };
        row.rect(
            Rect {
                x: r.x,
                y: r.y + 40,
                w: r.w,
                h: r.h - 40,
            },
            body,
        );
        row.rect(
            Rect {
                x: r.x,
                y: r.y + 40,
                w: 170,
                h: r.h - 40,
            },
            side,
        );
        row.rect(
            Rect {
                x: r.x + 170,
                y: r.y + 40,
                w: 250,
                h: r.h - 40,
            },
            list,
        );
        for x in [r.x + 169, r.x + 419] {
            row.rect(
                Rect {
                    x,
                    y: r.y + 40,
                    w: 1,
                    h: r.h - 40,
                },
                line,
            );
        }
        row.icon_round(
            Rect {
                x: r.x + 12,
                y: r.y + 50,
                w: 146,
                h: 30,
            },
            10,
            line,
            255,
        );
        row.text(
            r.x + 22,
            r.y + 56,
            if self.query.as_str().is_empty() {
                "Search"
            } else {
                self.query.as_str()
            },
            muted,
        );
        for (i, label) in [
            "New",
            "Save",
            if self.note.pinned { "Unpin" } else { "Pin" },
            if self.note.folder == 2 {
                "Restore"
            } else {
                "Trash"
            },
            "Revert",
        ]
        .iter()
        .enumerate()
        {
            row.icon_round(
                Rect {
                    x: r.x + 180 + i as i32 * 76,
                    y: r.y + 48,
                    w: 68,
                    h: 34,
                },
                10,
                line,
                255,
            );
            row.text(r.x + 189 + i as i32 * 76, r.y + 57, label, fg);
        }
        row.text(r.x + 18, r.y + 99, "On Minik", muted);
        for (i, label) in ["All Notes", "Notes", "Quick Notes", "Deleted"]
            .iter()
            .enumerate()
        {
            let chosen = if i == 0 {
                self.folder.is_none()
            } else {
                self.folder == Some(i as u8 - 1)
            };
            if chosen {
                row.icon_round(
                    Rect {
                        x: r.x + 10,
                        y: r.y + 126 + i as i32 * 56,
                        w: 150,
                        h: 44,
                    },
                    10,
                    selection,
                    255,
                );
            }
            row.rect(
                Rect {
                    x: r.x + 20,
                    y: r.y + 139 + i as i32 * 56,
                    w: 20,
                    h: 16,
                },
                if chosen { 0xedc14e } else { muted },
            );
            row.rect(
                Rect {
                    x: r.x + 20,
                    y: r.y + 135 + i as i32 * 56,
                    w: 10,
                    h: 5,
                },
                if chosen { 0xedc14e } else { muted },
            );
            row.text(
                r.x + 48,
                r.y + 137 + i as i32 * 56,
                label,
                if chosen { 0xffd157 } else { fg },
            );
        }
        row.text(
            r.x + 184,
            r.y + 99,
            if self.folder == Some(2) {
                "Recently Deleted"
            } else {
                "Local Notes"
            },
            fg,
        );
        let mut count = Text::<32>::default();
        write!(
            count,
            "{} notes",
            (0..self.count).filter(|&i| self.visible(i)).count()
        )
        .expect("bounded");
        row.sized_text(r.x + 184, r.y + 118, count.as_str(), muted, 12);
        row.text(r.x + 355, r.y + 99, "^", fg);
        row.text(r.x + 390, r.y + 99, "v", fg);
        for position in 0..((r.h - 180) / 84).max(0) as usize {
            let Some(index) = self.visible_index(self.list_top + position) else {
                break;
            };
            let header = &self.headers[index];
            let y = r.y + 138 + position as i32 * 84;
            if self.selected == Some(index) {
                row.icon_round(
                    Rect {
                        x: r.x + 182,
                        y,
                        w: 226,
                        h: 76,
                    },
                    12,
                    selection,
                    255,
                );
            }
            let title = if header.title.as_str().is_empty() {
                "Untitled Note"
            } else {
                header.title.as_str()
            };
            let mut short = Text::<64>::default();
            short.set(&title[..title.len().min(23)]).expect("ascii");
            row.text(r.x + 194, y + 10, short.as_str(), fg);
            row.sized_text(
                r.x + 194,
                y + 34,
                &header.preview.as_str()[..header.preview.as_str().len().min(26)],
                muted,
                12,
            );
            row.sized_text(
                r.x + 194,
                y + 55,
                if header.pinned {
                    "Pinned / Local"
                } else {
                    "Local note"
                },
                muted,
                12,
            );
        }
        if self.active {
            let mut date = Text::<64>::default();
            if let Some(d) = CalendarDate::from_unix(self.note.modified) {
                write!(
                    date,
                    "{:04}-{:02}-{:02} {:02}:{:02} UTC",
                    d.year, d.month, d.day, d.hour, d.minute
                )
                .expect("bounded");
            } else {
                date.set("Local draft / timestamp unavailable")
                    .expect("bounded");
            }
            row.sized_text(r.x + 444, r.y + 101, date.as_str(), muted, 12);
            row.text(
                r.x + 444,
                r.y + 132,
                if self.note.title.as_str().is_empty() {
                    "Untitled Note"
                } else {
                    self.note.title.as_str()
                },
                fg,
            );
            if self.field == 0 {
                row.rect(
                    Rect {
                        x: r.x + 444,
                        y: r.y + 155,
                        w: (r.w - 464).max(1),
                        h: 2,
                    },
                    0xe6bb45,
                );
            }
            let width = (r.w - 464).max(20) as usize;
            let bytes = &self.note.body.bytes[..self.note.body.len];
            let mut start = 0;
            let mut visual = 0;
            while start <= bytes.len() {
                let newline = bytes[start..]
                    .iter()
                    .position(|&b| b == b'\n')
                    .map_or(bytes.len(), |n| start + n);
                let end = self.line_end(bytes, start, width);
                if visual >= self.top && visual < self.top + ((r.h - 220) / 22).max(0) as usize {
                    let y = r.y + 176 + (visual - self.top) as i32 * 22;
                    let mut text = Text::<1024>::default();
                    for &b in &bytes[start..end] {
                        text.push(if b == b'\t' { b' ' } else { b });
                    }
                    row.text(r.x + 444, y, text.as_str(), fg);
                    if self.field == 1
                        && self.note.body.cursor >= start
                        && (self.note.body.cursor < end
                            || self.note.body.cursor == end
                                && (end == newline || end == bytes.len()))
                    {
                        row.rect(
                            Rect {
                                x: r.x
                                    + 444
                                    + bytes[start..self.note.body.cursor]
                                        .iter()
                                        .map(|&b| ui::ui_advance(if b == b'\t' { b' ' } else { b }))
                                        .sum::<i32>(),
                                y,
                                w: 2,
                                h: 20,
                            },
                            0xe6bb45,
                        );
                    }
                }
                visual += 1;
                if end == bytes.len() {
                    break;
                }
                start = if end == newline { end + 1 } else { end };
            }
        } else {
            row.text(r.x + 460, r.y + 185, "Your ideas, saved locally", fg);
            row.sized_text(
                r.x + 460,
                r.y + 220,
                "Create a note or select one from the list.",
                muted,
                12,
            );
        }
        row.rect(
            Rect {
                x: r.x,
                y: r.y + r.h - 30,
                w: r.w,
                h: 30,
            },
            side,
        );
        row.sized_text(r.x + 14, r.y + r.h - 23, self.status.as_str(), muted, 12);
        if self.confirming != 0 {
            let card = Rect {
                x: r.x + 190,
                y: r.y + 210,
                w: (r.w - 220).min(580),
                h: 116,
            };
            row.icon_round(card, 14, line, 255);
            row.text(
                card.x + 16,
                card.y + 18,
                if self.confirming == 1 {
                    "Move note to Recently Deleted?"
                } else {
                    "Discard unsaved changes?"
                },
                fg,
            );
            row.text(
                card.x + 16,
                card.y + 58,
                "Enter confirms / Escape cancels",
                0xffd157,
            );
        }
    }
}
