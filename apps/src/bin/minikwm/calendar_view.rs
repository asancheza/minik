use super::{Rect, Row};
use core::fmt::Write;
use minik_apps::{
    calendar::{self, Calendar, FILE_LIMIT},
    desktop::{CalendarDate, Text},
};
use minik_user as os;

const PATH: &str = "/data/calendar.events";
const TEMP: &str = "/data/calendar.events.tmp";
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

pub struct CalendarView {
    model: Calendar,
    title: Text<64>,
    status: Text<192>,
    editing: bool,
    writable: bool,
    confirm_delete: bool,
}
impl CalendarView {
    #[inline(never)]
    pub fn new() -> os::Result<Self> {
        let today = CalendarDate::from_unix(os::unix_time()?).ok_or(os::UNAVAILABLE)?;
        Ok(Self {
            model: Calendar::new(today),
            title: Text::default(),
            status: Text::default(),
            editing: false,
            writable: true,
            confirm_delete: false,
        })
    }
    #[inline(never)]
    pub fn load(&mut self) {
        let today = self.model.selected;
        match os::text::Input::open(Some(PATH)) {
            Ok(input) => {
                let mut bytes = [0; FILE_LIMIT + 1];
                let result = (|| {
                    let mut n = 0;
                    while n < bytes.len() {
                        let read = input.read(&mut bytes[n..])?;
                        if read == 0 {
                            break;
                        }
                        n += read;
                    }
                    Ok::<_, i64>(n)
                })();
                match result {
                    Ok(n) => match Calendar::decode(today, &bytes[..n]) {
                        Ok(model) => {
                            self.model = model;
                            self.message("Local events loaded");
                        }
                        Err(error) => {
                            self.writable = false;
                            self.message(error);
                            os::eprintln!("calendar: {}", error);
                        }
                    },
                    Err(error) => {
                        self.writable = false;
                        self.error("Read events", error);
                    }
                }
            }
            Err(os::NOT_FOUND) => self.message("Local only / all-day events / one event per date"),
            Err(error) => {
                self.writable = false;
                self.error("Open events", error);
            }
        }
        self.trace();
    }
    fn message(&mut self, text: &str) {
        self.status.set(text).expect("bounded status");
    }
    fn error(&mut self, action: &str, error: i64) {
        self.status.set("").expect("empty");
        write!(
            self.status,
            "{}: {} ({})",
            action,
            os::error_message(error),
            error
        )
        .expect("bounded error");
        os::eprintln!("calendar: {}", self.status.as_str());
    }
    fn edit(&mut self) {
        self.title
            .set(
                self.model
                    .event(self.model.selected)
                    .map_or("", |e| e.title.as_str()),
            )
            .expect("bounded");
        self.editing = true;
        self.message("Title: Enter saves / Esc cancels / empty title cannot be saved");
    }
    fn save(&mut self, remove: bool) {
        if !self.writable {
            self.message("File unreadable: saving disabled to protect existing events");
            return;
        }
        let previous = self.model.encode();
        if remove {
            self.model.remove();
        } else if let Err(error) = self.model.set(self.title.as_str()) {
            self.message(error);
            return;
        }
        let encoded = self.model.encode();
        let result = (|| {
            match os::create(TEMP, false) {
                Ok(()) | Err(os::EXISTS) => {}
                Err(e) => return Err(e),
            }
            let fd = os::open(TEMP, os::OPEN_WRITE | os::OPEN_TRUNCATE)?;
            let written = os::write_all(fd, encoded.as_str().as_bytes());
            let closed = os::close(fd);
            written.and(closed)?;
            os::storage_flush()?;
            os::rename(TEMP, PATH)?;
            os::storage_flush()
        })();
        match result {
            Ok(()) => {
                self.editing = false;
                self.message("Saved locally and flushed / no cloud account");
            }
            Err(error) => {
                self.model = Calendar::decode(self.model.selected, previous.as_str().as_bytes())
                    .expect("own encoding");
                self.error(
                    "Save failed; reload before retry if rename completed",
                    error,
                );
            }
        }
        self.trace();
    }
    fn today(&mut self) {
        match os::unix_time().and_then(|n| CalendarDate::from_unix(n).ok_or(os::UNAVAILABLE)) {
            Ok(date) => self.model.selected = date,
            Err(error) => self.error("RTC unavailable", error),
        }
    }
    pub fn key(&mut self, key: u16, bytes: &[u8]) {
        if key & 128 != 0 && key < 256 {
            return;
        }
        if !self.editing && (bytes == b"d" || bytes == b"D") {
            if self.model.event(self.model.selected).is_some() {
                if self.confirm_delete {
                    self.save(true);
                    self.confirm_delete = false;
                } else {
                    self.confirm_delete = true;
                    self.message(
                        "Press D again to delete this local event / any other key cancels",
                    );
                }
            }
            self.trace();
            return;
        }
        self.confirm_delete = false;
        if self.editing {
            match bytes {
                b"\r" | b"\n" => self.save(false),
                b"\x1b" => self.editing = false,
                b"\x08" | b"\x7f" => self.title.pop(),
                _ => {
                    for &byte in bytes {
                        if !self.title.push(byte) {
                            self.message("Title limit: 64 printable ASCII characters");
                        }
                    }
                }
            }
        } else {
            match key {
                0x149 => self.model.month(-1),
                0x151 => self.model.month(1),
                0x14b => self.model.day(-1),
                0x14d => self.model.day(1),
                0x148 => self.model.day(-7),
                0x150 => self.model.day(7),
                _ => match bytes {
                    b"n" | b"N" | b"\r" => self.edit(),
                    b"t" | b"T" => self.today(),
                    _ => {}
                },
            }
        }
        self.trace();
    }
    fn grid(r: Rect) -> Rect {
        Rect {
            x: r.x + 16,
            y: r.y + 140,
            w: r.w - 32,
            h: r.h - 274,
        }
    }
    fn button(r: Rect, index: i32) -> Rect {
        Rect {
            x: r.x + r.w - 212 + index * 64,
            y: r.y + 56,
            w: 58,
            h: 32,
        }
    }
    pub fn click(&mut self, x: i32, y: i32, r: Rect) {
        self.confirm_delete = false;
        if self.editing {
            if (Rect {
                x: r.x + r.w - 92,
                y: r.y + r.h - 105,
                w: 76,
                h: 32,
            })
            .contains(x, y)
            {
                self.save(false);
            }
            return;
        }
        for i in 0..3 {
            if Self::button(r, i).contains(x, y) {
                match i {
                    0 => self.model.month(-1),
                    1 => self.today(),
                    _ => self.model.month(1),
                }
                self.trace();
                return;
            }
        }
        let grid = Self::grid(r);
        if grid.contains(x, y) {
            let col = (x - grid.x) * 7 / grid.w;
            let line = (y - grid.y) * 6 / grid.h;
            let day = line * 7 + col + 1 - i32::from(self.model.selected.first_weekday());
            if let Some(date) = calendar::date(
                self.model.selected.year,
                self.model.selected.month,
                day as u8,
            ) {
                self.model.selected = date;
            }
        }
        if (Rect {
            x: r.x + 16,
            y: r.y + r.h - 110,
            w: r.w - 32,
            h: 40,
        })
        .contains(x, y)
        {
            self.edit();
        }
        self.trace();
    }
    pub fn trace(&self) {
        let d = self.model.selected;
        os::println!("calendar-ui: date={:04}-{:02}-{:02} weekday={} events={} editing={} draft={} title={} status={}",
            d.year, d.month, d.day, d.weekday, self.model.count(), self.editing,
            self.title.as_str(),
            self.model.event(d).map_or("", |e| e.title.as_str()), self.status.as_str());
    }
    pub fn draw(&self, row: &mut Row<'_>, r: Rect, light: bool) {
        let bg = if light { 0xf5f6fa } else { 0x20252b };
        let card = if light { 0xffffff } else { 0x2b3139 };
        let fg = if light { 0x222a36 } else { 0xf0f2f5 };
        let muted = if light { 0x596574 } else { 0xa9b5c4 };
        row.rect(r, bg);
        let d = self.model.selected;
        let mut heading: Text<40> = Text::default();
        write!(heading, "{} {}", MONTHS[d.month as usize - 1], d.year).expect("bounded");
        row.text(r.x + 20, r.y + 60, heading.as_str(), fg);
        row.text(r.x + 20, r.y + 90, "LOCAL CALENDAR", muted);
        for (i, label) in ["<", "Today", ">"].iter().enumerate() {
            let b = Self::button(r, i as i32);
            row.rounded(b, 12, card, 255);
            row.text(b.x + 8, b.y + 6, label, fg);
        }
        let grid = Self::grid(r);
        for (col, label) in ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
            .iter()
            .enumerate()
        {
            row.text(
                grid.x + col as i32 * grid.w / 7 + 8,
                grid.y - 26,
                label,
                muted,
            );
        }
        for index in 0..42 {
            let col = index % 7;
            let line = index / 7;
            let cell = Rect {
                x: grid.x + col * grid.w / 7,
                y: grid.y + line * grid.h / 6,
                w: (col + 1) * grid.w / 7 - col * grid.w / 7 - 2,
                h: (line + 1) * grid.h / 6 - line * grid.h / 6 - 2,
            };
            if row.y < cell.y || row.y >= cell.y + cell.h {
                continue;
            }
            let day = index + 1 - i32::from(d.first_weekday());
            row.rounded(cell, 6, card, 255);
            if day > 0 && day <= i32::from(d.month_days()) {
                let date = CalendarDate {
                    day: day as u8,
                    ..d
                };
                let selected = date.day == d.day;
                if selected {
                    row.rounded(
                        Rect {
                            x: cell.x + 5,
                            y: cell.y + 4,
                            w: 32,
                            h: 25,
                        },
                        9,
                        0x677be8,
                        255,
                    );
                }
                let mut label: Text<3> = Text::default();
                write!(label, "{}", day).expect("day");
                row.text(
                    cell.x + 10,
                    cell.y + 6,
                    label.as_str(),
                    if selected { 0xffffff } else { fg },
                );
                if let Some(event) = self.model.event(date) {
                    row.circle(cell.x + cell.w - 10, cell.y + 14, 3, 0xf0b759);
                    let mut width = 0;
                    let end = event
                        .title
                        .as_str()
                        .bytes()
                        .enumerate()
                        .find_map(|(index, byte)| {
                            width += minik_apps::ui::ui_advance(byte);
                            (width > cell.w - 14).then_some(index)
                        })
                        .unwrap_or(event.title.as_str().len());
                    row.text(cell.x + 7, cell.y + 30, &event.title.as_str()[..end], muted);
                }
            }
        }
        let mut label: Text<100> = Text::default();
        write!(label, "{:04}-{:02}-{:02} / all day", d.year, d.month, d.day).expect("date");
        row.text(r.x + 20, r.y + r.h - 132, label.as_str(), muted);
        let field = Rect {
            x: r.x + 16,
            y: r.y + r.h - 110,
            w: r.w - 32,
            h: 40,
        };
        row.rounded(field, 10, card, 255);
        let title = if self.editing {
            self.title.as_str()
        } else {
            self.model
                .event(d)
                .map_or("No event / click to add / N or Enter to edit", |e| {
                    e.title.as_str()
                })
        };
        row.text(field.x + 10, field.y + 10, title, fg);
        if self.editing {
            let b = Rect {
                x: r.x + r.w - 92,
                y: r.y + r.h - 105,
                w: 76,
                h: 32,
            };
            row.rounded(b, 8, 0x677be8, 255);
            row.text(b.x + 12, b.y + 6, "Save", 0xffffff);
        }
        row.text(r.x + 20, r.y + r.h - 58, self.status.as_str(), muted);
        row.text(
            r.x + 20,
            r.y + r.h - 30,
            "Arrows: date / PgUp-PgDn: month / T: today / D twice: delete",
            muted,
        );
    }
}
