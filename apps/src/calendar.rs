//! Bounded local all-day events and Gregorian navigation (2000 through 2099).
use crate::desktop::{CalendarDate, Text};
use core::fmt::Write;

pub const EVENT_LIMIT: usize = 64;
pub const FILE_LIMIT: usize = 5120;

#[derive(Clone)]
pub struct Event {
    pub date: CalendarDate,
    pub title: Text<64>,
}

pub struct Calendar {
    pub selected: CalendarDate,
    events: [Option<Event>; EVENT_LIMIT],
}
impl Calendar {
    pub fn new(selected: CalendarDate) -> Self {
        Self {
            selected,
            events: [const { None }; EVENT_LIMIT],
        }
    }
    pub fn event(&self, date: CalendarDate) -> Option<&Event> {
        self.events
            .iter()
            .flatten()
            .find(|e| same_day(e.date, date))
    }
    pub fn count(&self) -> usize {
        self.events.iter().flatten().count()
    }
    pub fn set(&mut self, title: &str) -> Result<(), &'static str> {
        if title.trim().is_empty() {
            return Err("Enter a title");
        }
        if !title.bytes().all(|byte| (32..127).contains(&byte)) {
            return Err("Use printable ASCII in event titles");
        }
        let mut text = Text::default();
        text.set(title)
            .map_err(|_| "Title limit: 64 ASCII characters")?;
        let index = self
            .events
            .iter()
            .position(|e| e.as_ref().is_some_and(|e| same_day(e.date, self.selected)))
            .or_else(|| self.events.iter().position(Option::is_none))
            .ok_or("Local event limit: 64 dates")?;
        self.events[index] = Some(Event {
            date: self.selected,
            title: text,
        });
        Ok(())
    }
    pub fn remove(&mut self) {
        if let Some(index) = self
            .events
            .iter()
            .position(|e| e.as_ref().is_some_and(|e| same_day(e.date, self.selected)))
        {
            self.events[index] = None;
        }
    }
    pub fn month(&mut self, delta: i32) {
        let index = i32::from(self.selected.year - 2000) * 12 + i32::from(self.selected.month - 1);
        let index = (index + delta).clamp(0, 1199);
        let year = 2000 + (index / 12) as u16;
        let month = (index % 12 + 1) as u8;
        let first = date(year, month, 1).expect("bounded month");
        self.selected =
            date(year, month, self.selected.day.min(first.month_days())).expect("bounded day");
    }
    pub fn day(&mut self, delta: i32) {
        let seconds = unix(self.selected) as i64 + i64::from(delta) * 86400;
        if let Some(date) = CalendarDate::from_unix(seconds.max(0) as u64) {
            self.selected = date;
        }
    }
    pub fn encode(&self) -> Text<FILE_LIMIT> {
        let mut out = Text::default();
        out.set("MCAL1\n").expect("header");
        for event in self.events.iter().flatten() {
            writeln!(
                out,
                "{:04}-{:02}-{:02} {}",
                event.date.year,
                event.date.month,
                event.date.day,
                event.title.as_str()
            )
            .expect("bounded events");
        }
        out
    }
    pub fn decode(selected: CalendarDate, bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.len() > FILE_LIMIT || !bytes.is_ascii() || !bytes.ends_with(b"\n") {
            return Err("Invalid or oversized local event file");
        }
        let text = core::str::from_utf8(bytes).map_err(|_| "Invalid event text")?;
        let mut lines = text.lines();
        if lines.next() != Some("MCAL1") {
            return Err("Unsupported local event file");
        }
        let mut out = Self::new(selected);
        for line in lines {
            if line.len() < 12
                || line.as_bytes()[4] != b'-'
                || line.as_bytes()[7] != b'-'
                || line.as_bytes()[10] != b' '
                || !line.as_bytes()[..10]
                    .iter()
                    .enumerate()
                    .all(|(index, byte)| index == 4 || index == 7 || byte.is_ascii_digit())
            {
                return Err("Invalid local event record");
            }
            let year = line[..4].parse().map_err(|_| "Invalid event year")?;
            let month = line[5..7].parse().map_err(|_| "Invalid event month")?;
            let day = line[8..10].parse().map_err(|_| "Invalid event day")?;
            let event_date = date(year, month, day).ok_or("Invalid event date")?;
            if out.event(event_date).is_some() {
                return Err("Duplicate local event date");
            }
            out.selected = event_date;
            out.set(&line[11..])?;
        }
        out.selected = selected;
        Ok(out)
    }
}
pub fn same_day(a: CalendarDate, b: CalendarDate) -> bool {
    (a.year, a.month, a.day) == (b.year, b.month, b.day)
}
pub fn date(year: u16, month: u8, day: u8) -> Option<CalendarDate> {
    if !(2000..2100).contains(&year) || !(1..=12).contains(&month) || day == 0 {
        return None;
    }
    let mut value = CalendarDate {
        year,
        month,
        day: 1,
        weekday: 0,
        hour: 0,
        minute: 0,
        second: 0,
    };
    if day > value.month_days() {
        return None;
    }
    value.day = day;
    CalendarDate::from_unix(unix(value))
}
pub fn unix(value: CalendarDate) -> u64 {
    let mut days = 0u64;
    for year in 2000..value.year {
        days += if year % 4 == 0 { 366 } else { 365 };
    }
    for month in 1..value.month {
        days += u64::from(CalendarDate { month, ..value }.month_days());
    }
    946_684_800 + (days + u64::from(value.day - 1)) * 86400
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn month_and_day_boundaries() {
        let mut c = Calendar::new(date(2024, 1, 31).unwrap());
        c.month(1);
        assert!(same_day(c.selected, date(2024, 2, 29).unwrap()));
        c.day(1);
        assert!(same_day(c.selected, date(2024, 3, 1).unwrap()));
        c.selected = date(2099, 12, 31).unwrap();
        c.day(1);
        c.month(1);
        assert!(same_day(c.selected, date(2099, 12, 31).unwrap()));
        c.selected = date(2000, 1, 1).unwrap();
        c.day(-1);
        c.month(-1);
        assert_eq!(c.selected.weekday, 6);
        assert!(same_day(c.selected, date(2000, 1, 1).unwrap()));
        assert!(date(2026, 2, 29).is_none());
    }
    #[test]
    fn save_edit_remove_and_reject_corruption() {
        let mut c = Calendar::new(date(2026, 12, 26).unwrap());
        c.set("Local meeting").unwrap();
        c.set("Edited meeting").unwrap();
        let bytes = c.encode();
        let mut restored = Calendar::decode(c.selected, bytes.as_str().as_bytes()).unwrap();
        assert_eq!(restored.count(), 1);
        assert_eq!(
            restored.event(c.selected).unwrap().title.as_str(),
            "Edited meeting"
        );
        restored.remove();
        assert_eq!(restored.count(), 0);
        for invalid in [
            b"MCAL1\n2026-02-29 No\n".as_slice(),
            b"MCAL1\n2026-12-26 \n",
            b"MCAL1\n2026-12-26 A\n2026-12-26 B\n",
            b"MCAL1\n2026-12-26 A",
            b"MCAL1\n2026-+1-26 A\n",
            b"MCAL1\n2026-12-26 A\tB\n",
        ] {
            assert!(Calendar::decode(c.selected, invalid).is_err());
        }
    }
    #[test]
    fn bounded_events_do_not_overwrite() {
        let mut c = Calendar::new(date(2026, 1, 1).unwrap());
        for _ in 0..EVENT_LIMIT {
            c.set("Event").unwrap();
            c.day(1);
        }
        assert!(c.set("Extra").is_err());
        assert!(Calendar::decode(c.selected, c.encode().as_str().as_bytes()).is_ok());
    }
}
