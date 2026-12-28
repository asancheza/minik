use super::{os, ui, Rect, Row};
use core::fmt::Write;
use minik_apps::desktop::{CalendarDate, Text};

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

pub struct Widgets {
    pub visible: bool,
    date: Option<CalendarDate>,
    time: Text<32>,
    caption: Text<64>,
    header: Text<48>,
    cpu: Text<64>,
    memory: Text<64>,
    last_sample: u64,
    cpu_sampled: bool,
    clock_error: Option<i64>,
}
impl Default for Widgets {
    fn default() -> Self {
        Self {
            visible: false,
            date: None,
            time: Text::default(),
            caption: Text::default(),
            header: Text::default(),
            cpu: Text::default(),
            memory: Text::default(),
            last_sample: u64::MAX,
            cpu_sampled: false,
            clock_error: None,
        }
    }
}
impl Widgets {
    pub fn header_bounds(width: i32) -> Rect {
        let sample = if width >= 900 {
            "Wed May 88 88:88 UTC"
        } else {
            "88:88:88 UTC"
        };
        let w = sample.bytes().map(ui::ui_advance).sum();
        Rect {
            x: width - 16 - w,
            y: 7,
            w,
            h: 20,
        }
    }

    pub fn bounds(width: i32) -> Rect {
        Rect {
            x: width - 268,
            y: 64,
            w: 244,
            h: 424,
        }
    }

    pub fn sample(&mut self, now: u64, trace: bool) -> os::Result<bool> {
        if self.last_sample == now / 1000 {
            return Ok(false);
        }
        self.last_sample = now / 1000;
        self.time.set("").expect("empty");
        self.caption.set("").expect("empty");
        self.header.set("").expect("empty");
        let utc = os::unix_time();
        let result = match utc {
            Ok(seconds) => CalendarDate::from_unix(seconds).ok_or(os::UNAVAILABLE),
            Err(error) => Err(error),
        };
        match result {
            Ok(date) => {
                self.date = Some(date);
                self.clock_error = None;
                write!(
                    self.time,
                    "{:02}:{:02}:{:02}",
                    date.hour, date.minute, date.second
                )
                .map_err(|_| os::TOO_LARGE)?;
                write!(
                    self.header,
                    "{} {} {:02} {:02}:{:02} UTC",
                    ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][date.weekday as usize],
                    &MONTHS[date.month as usize - 1][..3],
                    date.day,
                    date.hour,
                    date.minute
                )
                .map_err(|_| os::TOO_LARGE)?;
                write!(
                    self.caption,
                    "{} {}, {} / UTC",
                    MONTHS[date.month as usize - 1],
                    date.day,
                    date.year
                )
                .map_err(|_| os::TOO_LARGE)?;
            }
            Err(error) => {
                self.date = None;
                self.time.set("Unavailable").expect("bounded");
                self.caption
                    .set("RTC unavailable (no date)")
                    .expect("bounded");
                self.header.set("RTC unavailable").expect("bounded");
                if self.clock_error != Some(error) {
                    os::eprintln!("widgets: RTC {} ({})", os::error_message(error), error);
                }
                self.clock_error = Some(error);
            }
        }
        if !self.cpu_sampled {
            self.cpu_sampled = true;
            let result = (|| {
                let mut count = 0;
                for index in 0..64 {
                    if os::runtime::cpu_info(index)?.is_none() {
                        break;
                    }
                    count += 1;
                }
                if count == 0 {
                    return Err(os::UNAVAILABLE);
                }
                write!(self.cpu, "CPUs: {}", count).map_err(|_| os::TOO_LARGE)
            })();
            if let Err(error) = result {
                self.cpu
                    .set("CPU information unavailable")
                    .expect("bounded");
                os::eprintln!("widgets: CPUs {} ({})", os::error_message(error), error);
            }
        }
        self.memory.set("").expect("empty");
        match os::memory_info() {
            Ok(info) => write!(
                self.memory,
                "RAM free/usable: {}/{} MiB",
                info.free_pages / 256,
                info.total_pages / 256
            )
            .map_err(|_| os::TOO_LARGE)?,
            Err(error) => {
                self.memory.set("Memory unavailable").expect("bounded");
                os::eprintln!("widgets: memory {} ({})", os::error_message(error), error);
            }
        }
        if trace {
            if let (Ok(seconds), Some(date)) = (utc, self.date) {
                os::println!(
                    "widgets: utc={} date={}-{:02}-{:02} weekday={} time={} {} {}",
                    seconds,
                    date.year,
                    date.month,
                    date.day,
                    date.weekday,
                    self.time.as_str(),
                    self.cpu.as_str(),
                    self.memory.as_str()
                );
            }
        }
        Ok(true)
    }

    pub fn draw(&self, row: &mut Row<'_>, width: i32, accent: u32) {
        if !self.visible {
            return;
        }
        let bounds = Self::bounds(width);
        if row.y < bounds.y
            || row.y >= bounds.y + bounds.h + 5
            || row.x >= (bounds.x + bounds.w + 5) * row.scale
            || row.x + row.pixels.len() as i32 <= bounds.x * row.scale
        {
            return;
        }
        for (y, height) in [(64, 96), (172, 204), (388, 100)] {
            let r = Rect {
                y,
                h: height,
                ..bounds
            };
            row.rounded(
                Rect {
                    x: r.x + 3,
                    y: r.y + 5,
                    ..r
                },
                16,
                0,
                32,
            );
            row.rounded(r, 16, 0x293447, 196);
        }
        row.ui_text(bounds.x + 16, 75, "UTC Clock", 0xc3cce1);
        row.sized_text(bounds.x + 16, 99, self.time.as_str(), 0xf5f7ff, 24);
        row.sized_text(bounds.x + 16, 139, self.caption.as_str(), 0xc3cce1, 12);
        if let Some(date) = self.date {
            let mut title = Text::<32>::default();
            let _ = write!(title, "{} {}", MONTHS[date.month as usize - 1], date.year);
            row.ui_text(bounds.x + 16, 184, title.as_str(), 0xf5f7ff);
            for (column, day) in ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"]
                .iter()
                .enumerate()
            {
                row.sized_text(bounds.x + 22 + column as i32 * 30, 216, day, 0xc3cce1, 12);
            }
            for day in 1..=date.month_days() {
                let cell = i32::from(date.first_weekday() + day - 1);
                let x = bounds.x + 14 + cell % 7 * 30;
                let y = 238 + cell / 7 * 22;
                if day == date.day {
                    row.circle(x + 15, y + 9, 11, accent);
                }
                let mut number = Text::<2>::default();
                let _ = write!(number, "{}", day);
                row.sized_text(
                    x + if day < 10 { 12 } else { 8 },
                    y + 2,
                    number.as_str(),
                    0xf5f7ff,
                    12,
                );
            }
        } else {
            row.ui_text(bounds.x + 16, 184, "Calendar unavailable", 0xf5f7ff);
            row.sized_text(
                bounds.x + 16,
                220,
                "Requires valid native RTC",
                0xc3cce1,
                12,
            );
        }
        row.ui_text(bounds.x + 16, 400, "Native System", 0xc3cce1);
        row.sized_text(bounds.x + 16, 429, self.cpu.as_str(), 0xf5f7ff, 12);
        row.sized_text(bounds.x + 16, 455, self.memory.as_str(), 0xf5f7ff, 12);
    }
    pub fn draw_header(&self, row: &mut Row<'_>, width: i32) -> bool {
        if self.last_sample == u64::MAX {
            return false;
        }
        let bounds = Self::header_bounds(width);
        if width >= 900 {
            row.ui_text(bounds.x, bounds.y, self.header.as_str(), 0xf2f2f5);
        } else {
            let mut caption = Text::<16>::default();
            write!(
                caption,
                "{} UTC",
                if self.clock_error.is_some() {
                    "No RTC"
                } else {
                    self.time.as_str()
                }
            )
            .expect("bounded clock caption");
            row.ui_text(bounds.x, bounds.y, caption.as_str(), 0xf2f2f5);
        }
        true
    }
    pub fn summary(&self) -> (&str, &str) {
        (self.cpu.as_str(), self.memory.as_str())
    }
}
