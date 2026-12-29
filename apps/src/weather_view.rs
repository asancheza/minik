//! Real Weather renderer shared by the native WM and HOST regression previews.
use crate::{
    desktop::{CalendarDate, Text as Ascii},
    graphical_games::{rect, text_fit, Painter},
    weather::{self, Model},
    wm::Rect,
};
use core::fmt::Write;

const INK: u32 = 0xf0f5ff;
const MUTED: u32 = 0xb9cbe0;
const ACCENT: u32 = 0x85e2d5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Search,
    Cancel,
    Units,
    Pin,
    Remove,
    Saved(usize),
    Result(usize),
    Refresh,
}
#[derive(Default)]
pub struct Effects {
    pub persist: bool,
    pub cancel: bool,
    pub reload_cache: bool,
    pub search: Option<crate::messages::Text<80>>,
}
fn notice(model: &mut Model, text: &str) {
    model.notice.set(text).expect("bounded notice");
}
pub fn action(model: &mut Model, action: Action, workspace: u8) -> Effects {
    let mut effects = Effects::default();
    match action {
        Action::Search => {
            model.editing = true;
            notice(
                model,
                "Enter searches / Esc cancels / select a result to save",
            );
        }
        Action::Cancel => {
            model.cancel();
            model.editing = false;
            model.result_count = 0;
            effects.cancel = true;
        }
        Action::Units => {
            model.settings.fahrenheit = !model.settings.fahrenheit;
            effects.persist = true;
        }
        Action::Pin => {
            model.settings.widget = !model.settings.widget;
            model.settings.workspace = workspace;
            effects.persist = true;
        }
        Action::Remove => {
            model.cancel();
            model.settings.remove();
            effects.cancel = true;
            effects.persist = true;
            effects.reload_cache = true;
        }
        Action::Saved(i) if i < model.settings.count => {
            if model.settings.selected != i {
                model.cancel();
                model.settings.selected = i;
                effects.cancel = true;
                effects.persist = true;
                effects.reload_cache = true;
            }
            model.editing = false;
        }
        Action::Result(i) if i < model.result_count => {
            let city = model.results[i];
            model.cancel();
            effects.cancel = true;
            match model.settings.add(city) {
                Ok(()) => {
                    model.result_count = 0;
                    model.editing = false;
                    effects.persist = true;
                    effects.reload_cache = true;
                }
                Err(_) => notice(model, "Four cities maximum. Remove a saved city first."),
            }
        }
        Action::Refresh => {
            if model.cache().is_some_and(|c| model.now < c.next) {
                notice(
                    model,
                    "Refresh limited: 15 min after success / 60 s after error",
                );
            } else {
                effects.reload_cache = true;
            }
        }
        _ => (),
    }
    effects
}
pub fn key(model: &mut Model, code: u16, bytes: &[u8], workspace: u8, can_search: bool) -> Effects {
    if code & 128 != 0 {
        return Effects::default();
    }
    let command = match bytes {
        b"\x1b" => Some(Action::Cancel),
        b"\x0c" => Some(Action::Search),
        b"\x15" => Some(Action::Units),
        b"\x10" => Some(Action::Pin),
        b"\x12" => Some(Action::Refresh),
        _ => None,
    };
    if let Some(command) = command {
        return action(model, command, workspace);
    }
    if bytes == b"\x13" {
        return Effects {
            persist: true,
            ..Effects::default()
        };
    }
    if model.editing {
        match bytes {
            b"\r" | b"\n" => {
                if model.query.as_str().trim().chars().count() < 2 {
                    notice(model, "Enter at least two characters (maximum 80 bytes).");
                    return Effects::default();
                }
                if !can_search {
                    notice(model, "Please wait before another search.");
                    return Effects::default();
                }
                model.cancel();
                model.searching = true;
                model.result_count = 0;
                model.error = crate::messages::Text::EMPTY;
                model.editing = false;
                return Effects {
                    cancel: true,
                    search: Some(model.query),
                    ..Effects::default()
                };
            }
            b"\x08" | b"\x7f" => model.query.backspace(),
            _ => {
                if let Ok(text) = core::str::from_utf8(bytes) {
                    if !text.is_empty()
                        && !text.chars().any(char::is_control)
                        && model.query.append(text).is_err()
                    {
                        notice(model, "City query limit: 80 bytes");
                    }
                }
            }
        }
        return Effects::default();
    }
    match bytes {
        b"/" => action(model, Action::Search, workspace),
        b"u" => action(model, Action::Units, workspace),
        b"p" => action(model, Action::Pin, workspace),
        b"r" => action(model, Action::Refresh, workspace),
        b"s" => Effects {
            persist: true,
            ..Effects::default()
        },
        [digit @ b'1'..=b'5'] => {
            let i = (digit - b'1') as usize;
            action(
                model,
                if model.result_count > 0 {
                    Action::Result(i)
                } else {
                    Action::Saved(i)
                },
                workspace,
            )
        }
        _ => Effects::default(),
    }
}
pub struct Layout {
    pub body: Rect,
    pub side: Rect,
    pub main: Rect,
    pub search: Rect,
    pub buttons: [Rect; 4],
    pub list_y: i32,
    pub row_height: i32,
}
impl Layout {
    pub fn new(window: Rect) -> Self {
        let body = rect(window.x, window.y + 40, window.w, (window.h - 40).max(0));
        let wide = body.w >= 680;
        let side = rect(
            body.x,
            body.y,
            if wide { 224 } else { body.w },
            if wide { body.h } else { 208.min(body.h) },
        );
        let main = if wide {
            rect(body.x + 224, body.y, body.w - 224, body.h)
        } else {
            rect(body.x, body.y + side.h, body.w, body.h - side.h)
        };
        let search = rect(side.x + 12, side.y + 12, side.w - 24, 30);
        let step = (side.w - 24) / 4;
        Self {
            body,
            side,
            main,
            search,
            buttons: core::array::from_fn(|i| {
                rect(side.x + 12 + i as i32 * step, side.y + 50, step - 3, 28)
            }),
            list_y: side.y + 90,
            row_height: if wide { 38 } else { 22 },
        }
    }
    pub fn hit(&self, model: &Model, x: i32, y: i32) -> Option<Action> {
        if self.search.contains(x, y) {
            return Some(Action::Search);
        }
        for (i, button) in self.buttons.iter().enumerate() {
            if button.contains(x, y) {
                return Some([Action::Units, Action::Pin, Action::Refresh, Action::Remove][i]);
            }
        }
        if self.side.contains(x, y) && y >= self.list_y {
            let i = ((y - self.list_y) / self.row_height) as usize;
            if self.list_y + (i as i32 + 1) * self.row_height > self.side.y + self.side.h - 4 {
                return None;
            }
            if model.result_count > 0 && i < model.result_count {
                return Some(Action::Result(i));
            }
            if model.result_count == 0 && i < model.settings.count {
                return Some(Action::Saved(i));
            }
        }
        None
    }
}
fn label(p: &mut impl Painter, x: i32, y: i32, w: i32, s: &str, color: u32, size: u16) {
    text_fit(p, rect(x, y, w, i32::from(size) + 4), s, color, size);
}
fn format_temperature(value: i32, f: bool) -> Ascii<24> {
    let mut out = Ascii::default();
    write!(
        out,
        "{} {}",
        weather::display_temperature(value, f),
        if f { "F" } else { "C" }
    )
    .expect("bounded");
    out
}
fn large_temperature(p: &mut impl Painter, x: i32, y: i32, value: i32, fahrenheit: bool) {
    let value = weather::display_temperature(value, fahrenheit);
    let mut digits = Ascii::<16>::default();
    write!(digits, "{value}").expect("bounded");
    // Original geometric digits keep the hero legible without adding a font or raster arena.
    for (i, ch) in digits.as_str().bytes().enumerate() {
        let x = x + i as i32 * 38;
        if ch == b'-' {
            p.fill(rect(x + 5, y + 30, 24, 3), INK);
            continue;
        }
        let segments =
            [0x3f, 0x06, 0x5b, 0x4f, 0x66, 0x6d, 0x7d, 0x07, 0x7f, 0x6f][(ch - b'0') as usize];
        for (bit, r) in [
            rect(x + 4, y, 26, 3),
            rect(x + 30, y + 3, 3, 27),
            rect(x + 30, y + 33, 3, 27),
            rect(x + 4, y + 60, 26, 3),
            rect(x + 1, y + 33, 3, 27),
            rect(x + 1, y + 3, 3, 27),
            rect(x + 4, y + 30, 26, 3),
        ]
        .into_iter()
        .enumerate()
        {
            if segments & (1 << bit) != 0 {
                p.fill(r, INK);
            }
        }
    }
    let end = x + digits.as_str().len() as i32 * 38 + 6;
    p.fill(rect(end, y + 3, 7, 2), INK);
    p.fill(rect(end, y + 9, 7, 2), INK);
    p.fill(rect(end, y + 3, 2, 8), INK);
    p.fill(rect(end + 5, y + 3, 2, 8), INK);
    p.text(
        end + 12,
        y + 38,
        if fahrenheit { "F" } else { "C" },
        INK,
        20,
    );
}
fn timestamp(time: u64) -> Ascii<48> {
    let mut out = Ascii::default();
    if let Some(date) = CalendarDate::from_unix(time) {
        write!(
            out,
            "{:04}-{:02}-{:02} {:02}:{:02} UTC",
            date.year, date.month, date.day, date.hour, date.minute
        )
        .expect("bounded");
    } else {
        out.set("Timestamp unavailable").expect("label");
    }
    out
}
fn sky(p: &mut impl Painter, r: Rect, day: bool) {
    let top = if day { 0x1d526f } else { 0x101a36 };
    let bottom = if day { 0x3e7186 } else { 0x3d3c59 };
    let start = p.scanline().unwrap_or(r.y).max(r.y);
    let end = p.scanline().map_or(r.y + r.h, |y| y + 1).min(r.y + r.h);
    for y in start..end {
        p.fill(
            rect(r.x, y, r.w, 1),
            crate::ui::blend(top, bottom, ((y - r.y) * 255 / r.h.max(1)) as u8),
        );
    }
}
fn symbol(p: &mut impl Painter, x: i32, y: i32, code: u8, day: bool) {
    if code <= 2 {
        p.fill(
            rect(x + 12, y + 2, 18, 18),
            if day { 0xf5d17c } else { 0xbed4f4 },
        );
        if !day {
            p.fill(rect(x + 18, y + 1, 14, 13), 0x283b56);
        }
    }
    if code >= 2 {
        p.fill(rect(x + 3, y + 15, 34, 10), 0xc3d6e5);
        p.fill(rect(x + 10, y + 9, 19, 12), 0xd7e3ed);
    }
    if code >= 51 {
        for dx in [9, 20, 30] {
            p.fill(
                rect(x + dx, y + 29, 2, 6),
                if code >= 71 && code <= 77 {
                    INK
                } else {
                    ACCENT
                },
            );
        }
    }
}
fn state(model: &Model) -> &'static str {
    if model.searching {
        "Searching cities... Esc cancels"
    } else if model.loading && model.forecast().is_some() {
        "Refreshing - cached / stale"
    } else if model.loading {
        "Loading... Esc cancels"
    } else if model.error.len > 0 {
        "Offline / error - cached data only"
    } else if model.forecast().is_some() && model.stale() {
        "Cached / stale - not live"
    } else if model.forecast().is_some() {
        "Current weather model / forecast"
    } else if model.city().is_some() {
        "No weather loaded - Refresh"
    } else {
        "Choose a city - no automatic location"
    }
}
fn storage_status(model: &Model) -> &str {
    if model.unsaved {
        "Location / widget changes NOT saved"
    } else if model.cache_write_failed {
        "Weather loaded; disk cache NOT saved"
    } else {
        model.notice.as_str()
    }
}
pub fn draw(p: &mut impl Painter, model: &Model, window: Rect) {
    let l = Layout::new(window);
    // Both HOST and native use these identical primitives; fit every shape/text to the client.
    let mut clipped = Clip {
        painter: p,
        bounds: l.body,
    };
    let p = &mut clipped;
    sky(p, l.body, model.forecast().is_some_and(|f| f.day));
    p.fill(l.side, 0x18263c);
    p.fill(l.search, if model.editing { 0x36536b } else { 0x26374d });
    label(
        p,
        l.search.x + 8,
        l.search.y + 8,
        l.search.w - 16,
        if model.query.len == 0 {
            "Search city... Enter"
        } else {
            model.query.as_str()
        },
        INK,
        12,
    );
    for (i, text) in [
        "C / F",
        if model.settings.widget {
            "Unpin"
        } else {
            "Pin"
        },
        "Reload",
        "Remove",
    ]
    .iter()
    .enumerate()
    {
        p.fill(l.buttons[i], 0x293f55);
        label(
            p,
            l.buttons[i].x + 3,
            l.buttons[i].y + 8,
            l.buttons[i].w - 6,
            text,
            ACCENT,
            8,
        );
    }
    let results = model.result_count > 0;
    let count = if results {
        model.result_count
    } else {
        model.settings.count
    };
    for i in 0..count {
        let y = l.list_y + i as i32 * l.row_height;
        if y + l.row_height > l.side.y + l.side.h - 4 {
            break;
        }
        let city = if results {
            &model.results[i]
        } else {
            &model.settings.cities[i]
        };
        p.fill(
            rect(l.side.x + 10, y, l.side.w - 20, l.row_height - 4),
            if !results && i == model.settings.selected {
                0x36536b
            } else {
                0x203248
            },
        );
        label(
            p,
            l.side.x + 18,
            y + 3,
            if l.row_height == 22 {
                l.side.w / 2 - 20
            } else {
                l.side.w - 36
            },
            city.name.as_str(),
            INK,
            if l.row_height == 22 { 10 } else { 12 },
        );
        let mut region = crate::messages::Text::<96>::EMPTY;
        region.append(city.country.as_str()).expect("bounded");
        if city.region.len > 0 {
            region.append(" / ").expect("bounded");
            region.append(city.region.as_str()).expect("bounded");
        }
        label(
            p,
            if l.row_height == 22 {
                l.side.x + l.side.w / 2
            } else {
                l.side.x + 18
            },
            y + if l.row_height == 22 { 3 } else { 19 },
            if l.row_height == 22 {
                l.side.w / 2 - 18
            } else {
                l.side.w - 36
            },
            region.as_str(),
            MUTED,
            if l.row_height == 22 { 8 } else { 10 },
        );
    }
    if l.main.h < 55 {
        return;
    }
    let r = l.main;
    let x = r.x + 20;
    let w = r.w - 40;
    label(p, x, r.y + 14, w, state(model), ACCENT, 10);
    let Some(city) = model.city() else {
        label(p, x, r.y + 52, w, "Your sky, at a glance.", INK, 20);
        label(
            p,
            x,
            r.y + 88,
            w,
            "Search a city, select a result, then Pin.",
            MUTED,
            12,
        );
        label(
            p,
            x,
            r.y + 118,
            w,
            "Free API: personal / non-commercial use.",
            MUTED,
            10,
        );
        label(p, x, r.y + 142, w, weather::ATTRIBUTION, MUTED, 10);
        label(p, x, r.y + 168, w, storage_status(model), MUTED, 10);
        label(p, x, r.y + 192, w, model.error.as_str(), 0xffc7b3, 10);
        return;
    };
    label(p, x, r.y + 38, w, city.name.as_str(), INK, 22);
    let Some(f) = model.forecast() else {
        label(p, x, r.y + 80, w, model.error.as_str(), 0xffc7b3, 12);
        label(p, x, r.y + 110, w, weather::ATTRIBUTION, MUTED, 10);
        label(p, x, r.y + 136, w, storage_status(model), MUTED, 10);
        return;
    };
    if r.h < 230 || r.w < 400 {
        label(
            p,
            x,
            r.y + 70,
            w - 54,
            format_temperature(f.temperature, model.settings.fahrenheit).as_str(),
            INK,
            24,
        );
        symbol(p, r.x + r.w - 66, r.y + 68, f.code, f.day);
        label(p, x, r.y + 105, w, weather::condition(f.code), INK, 12);
        label(p, x, r.y + r.h - 14, w, weather::ATTRIBUTION, MUTED, 8);
        if r.h >= 158 {
            let mut updated = Ascii::<80>::default();
            write!(updated, "Updated {}", timestamp(f.received).as_str()).expect("bounded");
            label(p, x, r.y + 130, w, updated.as_str(), MUTED, 8);
        }
        return;
    }
    large_temperature(p, x, r.y + 73, f.temperature, model.settings.fahrenheit);
    symbol(p, r.x + r.w - 66, r.y + 80, f.code, f.day);
    label(p, x, r.y + 143, w, weather::condition(f.code), INK, 14);
    let mut extremes = Ascii::<80>::default();
    write!(
        extremes,
        "High {} / Low {}",
        format_temperature(f.days[0].high, model.settings.fahrenheit).as_str(),
        format_temperature(f.days[0].low, model.settings.fahrenheit).as_str()
    )
    .expect("bounded");
    label(p, x, r.y + 168, w, extremes.as_str(), MUTED, 12);
    let mut updated = Ascii::<80>::default();
    write!(updated, "Updated {}", timestamp(f.received).as_str()).expect("bounded");
    label(p, x, r.y + 190, w, updated.as_str(), MUTED, 10);
    label(p, x, r.y + 210, w, weather::ATTRIBUTION, MUTED, 10);
    if model.error.len > 0 {
        label(p, x, r.y + 231, w, model.error.as_str(), 0xffc7b3, 8);
    } else {
        label(p, x, r.y + 231, w, storage_status(model), MUTED, 8);
    }
    let bottom = r.y + r.h - 14;
    let y = r.y + 260;
    if y + 104 > bottom {
        return;
    }
    p.fill(rect(x, y, w, 96), 0x293e57);
    label(p, x + 10, y + 8, w - 20, "NEXT HOURS / UTC", MUTED, 10);
    let columns = ((w - 20) / 64).clamp(1, 8) as usize;
    let cell = (w - 20) / columns as i32;
    for (i, hour) in f.hours[..columns].iter().enumerate() {
        let cx = x + 10 + i as i32 * cell;
        let mut hour_label = Ascii::<16>::default();
        write!(hour_label, "{:02}:00", (hour.time / 3600) % 24).expect("bounded");
        label(p, cx, y + 30, cell - 4, hour_label.as_str(), MUTED, 10);
        label(
            p,
            cx,
            y + 52,
            cell - 4,
            format_temperature(hour.temperature, model.settings.fahrenheit).as_str(),
            INK,
            14,
        );
        label(
            p,
            cx,
            y + 75,
            cell - 4,
            weather::condition(hour.code),
            MUTED,
            8,
        );
    }
    let y = y + 112;
    if y + 50 > bottom {
        return;
    }
    let daily_width = if w >= 440 { w * 2 / 3 - 8 } else { w };
    p.fill(
        rect(x, y, daily_width, (bottom - y).min(35 + 7 * 26 + 8)),
        0x293e57,
    );
    label(
        p,
        x + 10,
        y + 10,
        daily_width - 20,
        "7 DAY FORECAST / UTC",
        MUTED,
        10,
    );
    for (i, day) in f.days.iter().enumerate() {
        let cy = y + 35 + i as i32 * 26;
        if cy + 26 > bottom {
            break;
        }
        let mut line = Ascii::<120>::default();
        let date = CalendarDate::from_unix(day.time).expect("validated timestamp");
        write!(
            line,
            "{:02}/{:02}  {} / {}",
            date.month,
            date.day,
            format_temperature(day.low, model.settings.fahrenheit).as_str(),
            format_temperature(day.high, model.settings.fahrenheit).as_str()
        )
        .expect("bounded");
        label(p, x + 10, cy, daily_width - 20, line.as_str(), INK, 12);
        label(
            p,
            x + 10,
            cy + 15,
            daily_width - 20,
            weather::condition(day.code),
            MUTED,
            8,
        );
    }
    if w >= 440 {
        let cx = x + daily_width + 12;
        let cw = w - daily_width - 12;
        p.fill(rect(cx, y, cw, 110), 0x293e57);
        label(p, cx + 10, y + 12, cw - 20, "CONDITIONS", MUTED, 10);
        let mut text = Ascii::<48>::default();
        write!(text, "Humidity {}%", f.humidity).expect("bounded");
        label(p, cx + 10, y + 38, cw - 20, text.as_str(), INK, 12);
        text.set("").expect("empty");
        write!(text, "Wind {}.{} km/h", f.wind / 10, f.wind % 10).expect("bounded");
        label(p, cx + 10, y + 65, cw - 20, text.as_str(), INK, 12);
        label(
            p,
            cx + 10,
            y + 88,
            cw - 20,
            if f.day { "Daytime" } else { "Nighttime" },
            MUTED,
            10,
        );
    }
}

pub fn draw_widget(p: &mut impl Painter, model: &Model) {
    let r = model.settings.bounds;
    let mut clip = Clip {
        painter: p,
        bounds: r,
    };
    let p = &mut clip;
    sky(p, r, model.forecast().is_some_and(|f| f.day));
    p.fill(rect(r.x, r.y, r.w, 26), 0x20364d);
    label(
        p,
        r.x + 10,
        r.y + 8,
        r.w - 42,
        "WEATHER - drag here",
        MUTED,
        10,
    );
    label(p, r.x + r.w - 24, r.y + 6, 18, "x", INK, 12);
    label(
        p,
        r.x + 12,
        r.y + 36,
        r.w - 24,
        model.city().map_or("Choose a city", |c| c.name.as_str()),
        INK,
        18,
    );
    if let Some(f) = model.forecast() {
        label(
            p,
            r.x + 12,
            r.y + 60,
            r.w - 70,
            format_temperature(f.temperature, model.settings.fahrenheit).as_str(),
            INK,
            24,
        );
        symbol(p, r.x + r.w - 60, r.y + 60, f.code, f.day);
        label(
            p,
            r.x + 12,
            r.y + 96,
            r.w - 24,
            weather::condition(f.code),
            INK,
            12,
        );
        let mut stamp = Ascii::<64>::default();
        write!(stamp, "Updated {}", timestamp(f.received).as_str()).expect("bounded");
        label(p, r.x + 12, r.y + 114, r.w - 24, stamp.as_str(), MUTED, 8);
        if r.h >= 196 {
            let mut range = Ascii::<64>::default();
            write!(
                range,
                "High {} / Low {}",
                format_temperature(f.days[0].high, model.settings.fahrenheit).as_str(),
                format_temperature(f.days[0].low, model.settings.fahrenheit).as_str()
            )
            .expect("bounded");
            label(p, r.x + 12, r.y + 132, r.w - 24, range.as_str(), MUTED, 8);
        }
    }
    label(
        p,
        r.x + 12,
        r.y + r.h - 43,
        r.w - 24,
        if model.unsaved {
            "Cached / settings NOT saved"
        } else if model.cache_write_failed {
            "Weather loaded / cache NOT saved"
        } else {
            state(model)
        },
        ACCENT,
        8,
    );
    label(
        p,
        r.x + 12,
        r.y + r.h - 26,
        r.w - 30,
        "Open-Meteo / GeoNames CC BY 4.0",
        MUTED,
        8,
    );
    p.fill(rect(r.x + r.w - 12, r.y + r.h - 12, 8, 2), ACCENT);
    p.fill(rect(r.x + r.w - 6, r.y + r.h - 12, 2, 8), ACCENT);
}

struct Clip<'a, P> {
    painter: &'a mut P,
    bounds: Rect,
}
impl<P: Painter> Painter for Clip<'_, P> {
    fn fill(&mut self, r: Rect, color: u32) {
        let x = r.x.max(self.bounds.x);
        let y = r.y.max(self.bounds.y);
        let w = (r.x + r.w).min(self.bounds.x + self.bounds.w) - x;
        let h = (r.y + r.h).min(self.bounds.y + self.bounds.h) - y;
        if w > 0 && h > 0 {
            self.painter.fill(rect(x, y, w, h), color);
        }
    }
    fn text(&mut self, x: i32, y: i32, text: &str, color: u32, size: u16) {
        if x < self.bounds.x
            || y < self.bounds.y
            || y + crate::ui::text_height(size) > self.bounds.y + self.bounds.h
        {
            return;
        }
        text_fit(
            self.painter,
            rect(x, y, self.bounds.x + self.bounds.w - x, i32::from(size) + 2),
            text,
            color,
            size,
        );
    }
    fn scanline(&self) -> Option<i32> {
        self.painter.scanline()
    }
}

#[derive(Default)]
pub struct WidgetInput {
    drag: Option<(i32, i32, Rect, bool)>,
    moved: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WidgetAction {
    None,
    Changed,
    Save,
    Open,
}
impl WidgetInput {
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }
    pub fn cancel(&mut self) {
        self.drag = None;
        self.moved = false;
    }
    pub fn pointer(
        &mut self,
        model: &mut Model,
        x: i32,
        y: i32,
        down: bool,
        was_down: bool,
        width: i32,
        height: i32,
    ) -> WidgetAction {
        let r = model.settings.bounds;
        if !was_down && down && r.contains(x, y) {
            if x >= r.x + r.w - 30 && y < r.y + 26 {
                model.settings.widget = false;
                return WidgetAction::Save;
            }
            self.moved = false;
            self.drag = Some((x, y, r, x >= r.x + r.w - 18 && y >= r.y + r.h - 18));
            return WidgetAction::None;
        }
        let Some((sx, sy, old, resize)) = self.drag else {
            return WidgetAction::None;
        };
        self.moved |= x.abs_diff(sx) > 3 || y.abs_diff(sy) > 3;
        if down && self.moved {
            if resize {
                model.settings.bounds.w = old.w + x - sx;
                model.settings.bounds.h = old.h + y - sy;
            } else {
                model.settings.bounds.x = old.x + x - sx;
                model.settings.bounds.y = old.y + y - sy;
            }
            model.settings.clamp_widget(width, height);
            return WidgetAction::Changed;
        }
        if !down {
            self.drag = None;
            return if self.moved {
                WidgetAction::Save
            } else if sy < old.y + 26 || resize {
                WidgetAction::None
            } else {
                WidgetAction::Open
            };
        }
        WidgetAction::None
    }
}
