//! Shared, bounded Open-Meteo data and request policy. No I/O during painting.
use crate::{messages::Text, wm::Rect};
use core::fmt::{self, Write};
use minik_json::{Document, Kind, Limits, Token, Value};

pub const CITIES: usize = 4;
pub const RESULTS: usize = 5;
pub const HOURS: usize = 24;
pub const DAYS: usize = 7;
pub const REFRESH_MS: u64 = 15 * 60 * 1000;
pub const RETRY_MS: u64 = 60 * 1000;
pub const MAX_BODY: usize = 16 * 1024;
pub const ATTRIBUTION: &str = "Open-Meteo / GeoNames - CC BY 4.0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Json,
    Invalid,
    Limit,
}
impl From<minik_json::Error> for Error {
    fn from(_: minik_json::Error) -> Self {
        Self::Json
    }
}
impl From<fmt::Error> for Error {
    fn from(_: fmt::Error) -> Self {
        Self::Limit
    }
}
impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Json => "Invalid JSON response",
            Self::Invalid => "Missing or invalid weather data",
            Self::Limit => "Weather response exceeds limits",
        })
    }
}
fn member<'a, 't>(v: Value<'a, 't>, key: &str) -> Result<Value<'a, 't>, Error> {
    v.member(key)?.ok_or(Error::Invalid)
}
fn integer(v: Value<'_, '_>, min: i64, max: i64) -> Result<i64, Error> {
    if v.kind() != Kind::Number {
        return Err(Error::Invalid);
    }
    let n: i64 = v.raw().parse().map_err(|_| Error::Invalid)?;
    if !(min..=max).contains(&n) {
        return Err(Error::Invalid);
    }
    Ok(n)
}
fn decimal(v: Value<'_, '_>, min: f64, max: f64, scale: f64) -> Result<i32, Error> {
    if v.kind() != Kind::Number {
        return Err(Error::Invalid);
    }
    let n: f64 = v.raw().parse().map_err(|_| Error::Invalid)?;
    if !n.is_finite() || !(min..=max).contains(&n) {
        return Err(Error::Invalid);
    }
    let scaled = n * scale;
    Ok((scaled + if scaled < 0.0 { -0.5 } else { 0.5 }) as i32)
}
fn string<const N: usize>(v: Value<'_, '_>) -> Result<Text<N>, Error> {
    let mut out = Text::EMPTY;
    for ch in v.chars()? {
        if ch.is_control() {
            return Err(Error::Invalid);
        }
        out.append(ch.encode_utf8(&mut [0; 4]))
            .map_err(|_| Error::Limit)?;
    }
    Ok(out)
}
fn document<'a, 't>(input: &'a str, tokens: &'t mut [Token]) -> Result<Document<'a, 't>, Error> {
    if input.len() > MAX_BODY {
        return Err(Error::Limit);
    }
    Ok(Document::parse(
        input,
        tokens,
        Limits {
            depth: 8,
            tokens: 512,
            string_bytes: 256,
        },
    )?)
}

#[derive(Clone, Copy)]
pub struct City {
    pub id: u32,
    pub name: Text<80>,
    pub region: Text<80>,
    pub country: Text<8>,
    pub latitude: i32,
    pub longitude: i32,
}
impl City {
    pub const EMPTY: Self = Self {
        id: 0,
        name: Text::EMPTY,
        region: Text::EMPTY,
        country: Text::EMPTY,
        latitude: 0,
        longitude: 0,
    };
    fn parse(v: Value<'_, '_>) -> Result<Self, Error> {
        let city = Self {
            id: integer(member(v, "id")?, 1, u32::MAX as i64)? as u32,
            name: string(member(v, "name")?)?,
            region: match v.member("admin1")? {
                Some(v) => string(v)?,
                None => Text::EMPTY,
            },
            country: string(member(v, "country_code")?)?,
            latitude: decimal(member(v, "latitude")?, -90.0, 90.0, 1_000_000.0)?,
            longitude: decimal(member(v, "longitude")?, -180.0, 180.0, 1_000_000.0)?,
        };
        if city.name.len == 0
            || city.country.len != 2
            || !city
                .country
                .as_str()
                .bytes()
                .all(|b| b.is_ascii_uppercase())
        {
            return Err(Error::Invalid);
        }
        Ok(city)
    }
}
pub fn search_url(query: &str, out: &mut impl Write) -> Result<(), Error> {
    let query = query.trim();
    if query.chars().count() < 2 || query.len() > 80 || query.chars().any(char::is_control) {
        return Err(Error::Invalid);
    }
    out.write_str("https://geocoding-api.open-meteo.com/v1/search?count=5&language=en&name=")?;
    for b in query.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.write_char(char::from(b))?;
        } else {
            write!(out, "%{b:02X}")?;
        }
    }
    Ok(())
}
fn coordinate(out: &mut impl Write, n: i32) -> fmt::Result {
    if n < 0 {
        out.write_char('-')?;
    }
    let n = n.unsigned_abs();
    write!(out, "{}.{:06}", n / 1_000_000, n % 1_000_000)
}
pub fn forecast_url(city: &City, out: &mut impl Write) -> Result<(), Error> {
    out.write_str("https://api.open-meteo.com/v1/forecast?latitude=")?;
    coordinate(out, city.latitude)?;
    out.write_str("&longitude=")?;
    coordinate(out, city.longitude)?;
    out.write_str("&current=temperature_2m,weather_code,is_day,relative_humidity_2m,wind_speed_10m&hourly=temperature_2m,weather_code&daily=weather_code,temperature_2m_max,temperature_2m_min&forecast_hours=24&forecast_days=7&timezone=GMT&timeformat=unixtime")?;
    Ok(())
}
pub fn parse_search(input: &str) -> Result<([City; RESULTS], usize), Error> {
    let mut tokens = [Token::EMPTY; 512];
    let doc = document(input, &mut tokens)?;
    let mut cities = [City::EMPTY; RESULTS];
    let mut count = 0;
    if let Some(results) = doc.root().member("results")? {
        for result in results.children()? {
            if count == RESULTS {
                return Err(Error::Limit);
            }
            cities[count] = City::parse(result)?;
            count += 1;
        }
    } else if doc.root().member("error")?.is_some() {
        return Err(Error::Invalid);
    }
    Ok((cities, count))
}

#[derive(Clone, Copy, Default)]
pub struct Hour {
    pub time: u64,
    pub temperature: i32,
    pub code: u8,
}
#[derive(Clone, Copy, Default)]
pub struct Day {
    pub time: u64,
    pub low: i32,
    pub high: i32,
    pub code: u8,
}
#[derive(Clone, Copy)]
pub struct Forecast {
    pub time: u64,
    pub received: u64,
    pub temperature: i32,
    pub code: u8,
    pub day: bool,
    pub humidity: u8,
    pub wind: i32,
    pub hours: [Hour; HOURS],
    pub days: [Day; DAYS],
}
fn code(v: Value<'_, '_>) -> Result<u8, Error> {
    let code = integer(v, 0, 99)? as u8;
    if condition(code) == "Unknown condition" {
        return Err(Error::Invalid);
    }
    Ok(code)
}
fn time(v: Value<'_, '_>) -> Result<u64, Error> {
    Ok(integer(v, 946684800, 4_102_444_800)? as u64)
}
fn temperature(v: Value<'_, '_>) -> Result<i32, Error> {
    decimal(v, -150.0, 100.0, 10.0)
}
fn array<'a, 't, const N: usize>(v: Value<'a, 't>, key: &str) -> Result<[Value<'a, 't>; N], Error> {
    let value = member(v, key)?;
    if value.kind() != Kind::Array {
        return Err(Error::Invalid);
    }
    let mut out = [value; N];
    let mut it = value.children()?;
    for item in &mut out {
        *item = it.next().ok_or(Error::Invalid)?;
    }
    if it.next().is_some() {
        return Err(Error::Limit);
    }
    Ok(out)
}
pub fn parse_forecast(input: &str, received: u64) -> Result<Forecast, Error> {
    if !(946684800..=4_102_444_800).contains(&received) {
        return Err(Error::Invalid);
    }
    let mut tokens = [Token::EMPTY; 512];
    let doc = document(input, &mut tokens)?;
    forecast(doc.root(), received)
}
fn forecast(root: Value<'_, '_>, received: u64) -> Result<Forecast, Error> {
    if !member(root, "timezone")?.string_eq("GMT")?
        || integer(member(root, "utc_offset_seconds")?, 0, 0)? != 0
    {
        return Err(Error::Invalid);
    }
    for group in ["current_units", "hourly_units", "daily_units"] {
        let units = member(root, group)?;
        if !member(units, "time")?.string_eq("unixtime")? {
            return Err(Error::Invalid);
        }
        let key = if group == "daily_units" {
            "temperature_2m_max"
        } else {
            "temperature_2m"
        };
        if !member(units, key)?.string_eq("\u{b0}C")? {
            return Err(Error::Invalid);
        }
        if group == "daily_units" && !member(units, "temperature_2m_min")?.string_eq("\u{b0}C")? {
            return Err(Error::Invalid);
        }
        if group == "current_units"
            && (!member(units, "wind_speed_10m")?.string_eq("km/h")?
                || !member(units, "relative_humidity_2m")?.string_eq("%")?)
        {
            return Err(Error::Invalid);
        }
    }
    let current = member(root, "current")?;
    let mut out = Forecast {
        time: time(member(current, "time")?)?,
        received,
        temperature: temperature(member(current, "temperature_2m")?)?,
        code: code(member(current, "weather_code")?)?,
        day: integer(member(current, "is_day")?, 0, 1)? == 1,
        humidity: integer(member(current, "relative_humidity_2m")?, 0, 100)? as u8,
        wind: decimal(member(current, "wind_speed_10m")?, 0.0, 500.0, 10.0)?,
        hours: [Hour::default(); HOURS],
        days: [Day::default(); DAYS],
    };
    let hourly = member(root, "hourly")?;
    let times = array::<HOURS>(hourly, "time")?;
    let temps = array::<HOURS>(hourly, "temperature_2m")?;
    let codes = array::<HOURS>(hourly, "weather_code")?;
    for i in 0..HOURS {
        out.hours[i] = Hour {
            time: time(times[i])?,
            temperature: temperature(temps[i])?,
            code: code(codes[i])?,
        };
        if i > 0 && out.hours[i].time != out.hours[i - 1].time + 3600 {
            return Err(Error::Invalid);
        }
    }
    let daily = member(root, "daily")?;
    let times = array::<DAYS>(daily, "time")?;
    let lows = array::<DAYS>(daily, "temperature_2m_min")?;
    let highs = array::<DAYS>(daily, "temperature_2m_max")?;
    let codes = array::<DAYS>(daily, "weather_code")?;
    for i in 0..DAYS {
        out.days[i] = Day {
            time: time(times[i])?,
            low: temperature(lows[i])?,
            high: temperature(highs[i])?,
            code: code(codes[i])?,
        };
        if out.days[i].low > out.days[i].high
            || (i > 0 && out.days[i].time != out.days[i - 1].time + 86400)
        {
            return Err(Error::Invalid);
        }
    }
    if out.time < out.days[0].time
        || out.time >= out.days[0].time + 86400
        || out.time.abs_diff(out.hours[0].time) > 3600
    {
        return Err(Error::Invalid);
    }
    Ok(out)
}
pub fn condition(code: u8) -> &'static str {
    match code {
        0 => "Clear sky",
        1 => "Mostly clear",
        2 => "Partly cloudy",
        3 => "Overcast",
        45 | 48 => "Fog",
        51 | 53 | 55 => "Drizzle",
        56 | 57 => "Freezing drizzle",
        61 | 63 | 65 => "Rain",
        66 | 67 => "Freezing rain",
        71 | 73 | 75 | 77 => "Snow",
        80..=82 => "Rain showers",
        85 | 86 => "Snow showers",
        95 => "Thunderstorm",
        96 | 99 => "Thunderstorm / hail",
        _ => "Unknown condition",
    }
}
/// Integer tenths, including symmetric rounding below zero.
pub fn display_temperature(celsius: i32, fahrenheit: bool) -> i32 {
    let tenths = if fahrenheit {
        celsius * 9 / 5 + 320
    } else {
        celsius
    };
    (tenths + if tenths < 0 { -5 } else { 5 }) / 10
}

#[derive(Clone, Copy)]
pub struct Settings {
    pub cities: [City; CITIES],
    pub count: usize,
    pub selected: usize,
    pub fahrenheit: bool,
    pub widget: bool,
    pub workspace: u8,
    pub bounds: Rect,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            cities: [City::EMPTY; CITIES],
            count: 0,
            selected: 0,
            fahrenheit: false,
            widget: false,
            workspace: 0,
            bounds: Rect {
                x: 24,
                y: 64,
                w: 264,
                h: 196,
            },
        }
    }
}
fn quoted(out: &mut impl Write, text: &str) -> fmt::Result {
    out.write_char('"')?;
    for ch in text.chars() {
        if matches!(ch, '"' | '\\') {
            out.write_char('\\')?;
        }
        out.write_char(ch)?;
    }
    out.write_char('"')
}
impl Settings {
    pub fn write(&self, out: &mut impl Write) -> Result<(), Error> {
        write!(out, "{{\"version\":1,\"selected\":{},\"fahrenheit\":{},\"widget\":{},\"workspace\":{},\"x\":{},\"y\":{},\"w\":{},\"h\":{},\"cities\":[",
            self.selected, u8::from(self.fahrenheit), u8::from(self.widget), self.workspace,
            self.bounds.x, self.bounds.y, self.bounds.w, self.bounds.h)?;
        for (i, city) in self.cities[..self.count].iter().enumerate() {
            if i > 0 {
                out.write_char(',')?;
            }
            write!(out, "{{\"id\":{},\"name\":", city.id)?;
            quoted(out, city.name.as_str())?;
            out.write_str(",\"admin1\":")?;
            quoted(out, city.region.as_str())?;
            out.write_str(",\"country_code\":")?;
            quoted(out, city.country.as_str())?;
            out.write_str(",\"latitude\":")?;
            coordinate(out, city.latitude)?;
            out.write_str(",\"longitude\":")?;
            coordinate(out, city.longitude)?;
            out.write_char('}')?;
        }
        out.write_str("]}")?;
        Ok(())
    }
    pub fn parse(input: &str) -> Result<Self, Error> {
        let mut tokens = [Token::EMPTY; 256];
        let doc = document(input, &mut tokens)?;
        let root = doc.root();
        integer(member(root, "version")?, 1, 1)?;
        let mut out = Self::default();
        out.selected = integer(member(root, "selected")?, 0, CITIES as i64 - 1)? as usize;
        out.fahrenheit = integer(member(root, "fahrenheit")?, 0, 1)? != 0;
        out.widget = integer(member(root, "widget")?, 0, 1)? != 0;
        out.workspace = integer(member(root, "workspace")?, 0, 3)? as u8;
        out.bounds = Rect {
            x: integer(member(root, "x")?, -4096, 4096)? as i32,
            y: integer(member(root, "y")?, -4096, 4096)? as i32,
            w: integer(member(root, "w")?, 220, 420)? as i32,
            h: integer(member(root, "h")?, 180, 300)? as i32,
        };
        for city in member(root, "cities")?.children()? {
            if out.count == CITIES {
                return Err(Error::Limit);
            }
            let city = City::parse(city)?;
            if out.cities[..out.count].iter().any(|c| c.id == city.id) {
                return Err(Error::Invalid);
            }
            out.cities[out.count] = city;
            out.count += 1;
        }
        if out.selected >= out.count.max(1) {
            return Err(Error::Invalid);
        }
        Ok(out)
    }
    pub fn clamp_widget(&mut self, width: i32, height: i32) {
        self.bounds.w = self.bounds.w.clamp(220, 420).min(width.max(0));
        self.bounds.h = self.bounds.h.clamp(180, 300).min((height - 72).max(0));
        self.bounds.x = self.bounds.x.clamp(0, (width - self.bounds.w).max(0));
        self.bounds.y = self
            .bounds
            .y
            .clamp(32, (height - 40 - self.bounds.h).max(32));
    }
    pub fn add(&mut self, city: City) -> Result<(), Error> {
        if let Some(i) = self.cities[..self.count]
            .iter()
            .position(|c| c.id == city.id)
        {
            self.selected = i;
        } else {
            if self.count == CITIES {
                return Err(Error::Limit);
            }
            self.cities[self.count] = city;
            self.selected = self.count;
            self.count += 1;
        }
        Ok(())
    }
    pub fn remove(&mut self) {
        if self.count == 0 {
            return;
        }
        for i in self.selected..self.count - 1 {
            self.cities[i] = self.cities[i + 1];
        }
        self.count -= 1;
        self.cities[self.count] = City::EMPTY;
        self.selected = self.selected.min(self.count.saturating_sub(1));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket {
    pub city: u32,
    pub generation: u64,
}
#[derive(Clone, Copy)]
pub struct Cache {
    pub city: u32,
    pub forecast: Option<Forecast>,
    pub next: u64,
    pub fetched_ms: Option<u64>,
}
impl Cache {
    pub const EMPTY: Self = Self {
        city: 0,
        forecast: None,
        next: 0,
        fetched_ms: None,
    };
}
pub struct Model {
    pub settings: Settings,
    pub caches: [Cache; CITIES],
    pub results: [City; RESULTS],
    pub result_count: usize,
    pub query: Text<80>,
    pub searching: bool,
    pub loading: bool,
    pub editing: bool,
    pub notice: Text<160>,
    pub error: Text<160>,
    pub unsaved: bool,
    pub cache_write_failed: bool,
    pub now: u64,
    pub utc: Option<u64>,
    generation: u64,
    pub active: Option<Ticket>,
}
impl Default for Model {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            caches: [Cache::EMPTY; CITIES],
            results: [City::EMPTY; RESULTS],
            result_count: 0,
            query: Text::EMPTY,
            searching: false,
            loading: false,
            editing: false,
            notice: Text::EMPTY,
            error: Text::EMPTY,
            unsaved: false,
            cache_write_failed: false,
            now: 0,
            utc: None,
            generation: 0,
            active: None,
        }
    }
}
impl Model {
    pub fn city(&self) -> Option<&City> {
        (self.settings.count > 0).then(|| &self.settings.cities[self.settings.selected])
    }
    pub fn cache(&self) -> Option<&Cache> {
        let id = self.city()?.id;
        self.caches.iter().find(|c| c.city == id)
    }
    pub fn forecast(&self) -> Option<&Forecast> {
        self.cache()?.forecast.as_ref()
    }
    pub fn stale(&self) -> bool {
        let Some(cache) = self.cache() else {
            return true;
        };
        let Some(f) = cache.forecast else {
            return true;
        };
        if let Some(utc) = self.utc {
            if utc < f.received
                || utc.saturating_sub(f.received) >= REFRESH_MS / 1000
                || utc.saturating_sub(f.time) > 3600
            {
                return true;
            }
        } else {
            return true;
        }
        cache
            .fetched_ms
            .is_none_or(|t| self.now.saturating_sub(t) >= REFRESH_MS)
    }
    fn cache_mut(&mut self, city: u32) -> &mut Cache {
        let index = self
            .caches
            .iter()
            .position(|c| c.city == city)
            .or_else(|| {
                self.caches.iter().position(|c| {
                    c.city == 0
                        || !self.settings.cities[..self.settings.count]
                            .iter()
                            .any(|s| s.id == c.city)
                })
            })
            .unwrap_or(self.settings.selected);
        if self.caches[index].city != city {
            self.caches[index] = Cache {
                city,
                ..Cache::EMPTY
            };
        }
        &mut self.caches[index]
    }
    pub fn begin(&mut self) -> Option<Ticket> {
        let city = self.city()?.id;
        if self.active.is_some() || self.now < self.cache_mut(city).next {
            return None;
        }
        self.generation = self.generation.wrapping_add(1);
        let ticket = Ticket {
            city,
            generation: self.generation,
        };
        self.active = Some(ticket);
        self.cache_mut(city).next = self.now.saturating_add(RETRY_MS);
        self.loading = true;
        self.error = Text::EMPTY;
        Some(ticket)
    }
    pub fn cancel(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.active = None;
        self.loading = false;
        self.searching = false;
        self.notice.set("Cancelled").expect("label");
    }
    pub fn complete(&mut self, ticket: Ticket, result: Result<Forecast, &str>) -> bool {
        if self.active != Some(ticket) {
            return false;
        }
        self.active = None;
        self.loading = false;
        let now = self.now;
        match result {
            Ok(forecast) => {
                let cache = self.cache_mut(ticket.city);
                cache.forecast = Some(forecast);
                cache.fetched_ms = Some(now);
                cache.next = now.saturating_add(REFRESH_MS);
                self.error = Text::EMPTY;
                self.notice = Text::EMPTY;
            }
            Err(error) => {
                self.error.set(error).expect("bounded native error");
                self.cache_mut(ticket.city).next = now.saturating_add(RETRY_MS);
            }
        }
        true
    }
    pub fn restore_cache(&mut self, city: u32, forecast: Forecast) {
        let cache = self.cache_mut(city);
        if cache
            .forecast
            .is_some_and(|existing| existing.received >= forecast.received)
        {
            return;
        }
        cache.forecast = Some(forecast);
        // Disk records always remain visibly cached until a fresh request succeeds.
        cache.fetched_ms = None;
    }
}

#[cfg(test)]
mod tests;
