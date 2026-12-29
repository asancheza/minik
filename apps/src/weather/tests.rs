extern crate std;
use super::*;
use std::{format, string::String};

const FORECAST: &str = include_str!("../../assets/weather/madrid-forecast.json");
const SEARCH: &str = include_str!("../../assets/weather/madrid-search.json");
fn city() -> City {
    parse_search(SEARCH).unwrap().0[0]
}
fn model() -> Model {
    let mut m = Model::default();
    m.settings.add(city()).unwrap();
    m
}
#[test]
fn actual_open_meteo_responses_and_strict_errors() {
    let (cities, count) = parse_search(SEARCH).unwrap();
    assert_eq!(cities[0].name.as_str(), "Madrid");
    assert_eq!(cities[0].country.as_str(), "ES");
    assert!(count > 0 && count <= RESULTS);
    let f = parse_forecast(FORECAST, 1798569000).unwrap();
    assert_eq!(f.hours[HOURS - 1].time - f.hours[0].time, 23 * 3600);
    assert_eq!(f.days[DAYS - 1].time - f.days[0].time, 6 * 86400);
    for bad in [
        "{}",
        r#"{"error":true,"reason":"Bad request"}"#,
        "<html>offline</html>",
    ] {
        assert!(parse_forecast(bad, 1798569000).is_err());
    }
    for bad in [
        FORECAST.replace("\"temperature_2m\":", "\"missing\":"),
        FORECAST.replace("\"GMT\"", "\"Europe/Madrid\""),
        FORECAST.replace("\"°C\"", "\"°F\""),
        FORECAST
            .replace("\"is_day\":0", "\"is_day\":null")
            .replace("\"is_day\":1", "\"is_day\":null"),
        FORECAST.replace(
            "\"relative_humidity_2m\":55",
            "\"relative_humidity_2m\":1000",
        ),
    ] {
        assert_ne!(
            bad, FORECAST,
            "negative case must actually mutate the fixture"
        );
        assert!(parse_forecast(&bad, 1798569000).is_err());
    }
    assert_eq!(parse_search(r#"{"results":[]}"#).unwrap().1, 0);
    assert!(parse_search(r#"{"error":true}"#).is_err());
    assert!(parse_forecast(&" ".repeat(MAX_BODY + 1), 1798569000).is_err());
}
#[test]
fn conversion_encoding_and_units() {
    for (c, f) in [(0, 32), (100, 50), (-400, -40), (375, 100)] {
        assert_eq!(display_temperature(c, true), f);
    }
    assert_eq!(display_temperature(-15, false), -2);
    let mut out = String::new();
    search_url("São Paulo & ES", &mut out).unwrap();
    assert!(out.ends_with("S%C3%A3o%20Paulo%20%26%20ES"));
    out.clear();
    forecast_url(&city(), &mut out).unwrap();
    assert!(out.starts_with("https://api.open-meteo.com/"));
    assert!(out.contains("longitude=-3."));
    assert!(!out.contains("apikey"));
    assert!(search_url("a", &mut out).is_err());
}
#[test]
fn persisted_settings_round_trip_unicode_bounds_and_corruption() {
    let mut s = Settings::default();
    let mut c = city();
    c.name.set("São \"Paulo\"").unwrap();
    s.add(c).unwrap();
    s.fahrenheit = true;
    s.widget = true;
    s.workspace = 3;
    s.bounds = Rect {
        x: 4000,
        y: -10,
        w: 400,
        h: 280,
    };
    let mut text = String::new();
    s.write(&mut text).unwrap();
    let mut read = Settings::parse(&text).unwrap();
    assert_eq!(read.cities[0].name.as_str(), c.name.as_str());
    assert!(read.fahrenheit && read.widget);
    assert_eq!(read.workspace, 3);
    read.clamp_widget(320, 400);
    assert!(read.bounds.x >= 0 && read.bounds.x + read.bounds.w <= 320);
    assert!(read.bounds.y >= 32 && read.bounds.y + read.bounds.h <= 360);
    assert!(Settings::parse(&text.replace("\"version\":1", "\"version\":2")).is_err());
    assert!(Settings::parse(&format!("{}garbage", text)).is_err());
    let before = read.count;
    read.add(c).unwrap();
    assert_eq!(read.count, before);
    read.remove();
    assert_eq!(read.count, 0);
}
#[test]
fn shared_cache_dedup_backoff_cancel_and_late_response() {
    let mut m = model();
    let ticket = m.begin().unwrap();
    assert!(m.begin().is_none(), "widget must share app's request");
    m.cancel();
    assert!(!m.complete(ticket, Ok(parse_forecast(FORECAST, 1798569000).unwrap())));
    assert!(m.forecast().is_none());
    m.now = RETRY_MS;
    let ticket = m.begin().unwrap();
    assert!(m.complete(ticket, Err("Offline")));
    assert!(m.begin().is_none());
    m.now += RETRY_MS;
    let ticket = m.begin().unwrap();
    let f = parse_forecast(FORECAST, 1798569000).unwrap();
    m.utc = Some(f.received);
    assert!(m.complete(ticket, Ok(f)));
    assert!(!m.stale());
    let mut older = f;
    older.received -= 900;
    m.restore_cache(city().id, older);
    assert_eq!(
        m.forecast().unwrap().received,
        f.received,
        "disk cache must not replace a newer shared response"
    );
    assert!(!m.stale());
    assert!(m.begin().is_none());
    m.now += REFRESH_MS;
    assert!(m.stale());
    let ticket = m.begin().unwrap();
    m.complete(ticket, Err("Offline"));
    assert!(
        m.forecast().is_some(),
        "error must retain explicitly stale cache"
    );
    let mut restored = model();
    restored.utc = Some(f.received);
    restored.restore_cache(city().id, f);
    assert!(restored.stale(), "disk data never claims live freshness");
}

use crate::{
    graphical_games::Painter,
    weather_view::{self, Action, Layout, WidgetAction, WidgetInput},
};
#[test]
fn shared_native_input_search_selection_cancel_units_and_pin_reopen() {
    let mut m = Model::default();
    weather_view::key(&mut m, 0, b"/", 2, true);
    assert!(m.editing);
    weather_view::key(&mut m, 0, b"Madrid", 2, true);
    assert!(weather_view::key(&mut m, 0, b"\r", 2, false)
        .search
        .is_none());
    assert!(m.editing, "rate-limited search must not consume input");
    let effect = weather_view::key(&mut m, 0, b"\r", 2, true);
    assert_eq!(effect.search.unwrap().as_str(), "Madrid");
    assert!(effect.cancel && m.searching && !m.editing);
    let (results, count) = parse_search(SEARCH).unwrap();
    m.results = results;
    m.result_count = count;
    m.searching = false;
    let effect = weather_view::key(&mut m, 0, b"1", 2, true);
    assert!(effect.persist && effect.cancel && effect.reload_cache);
    assert_eq!(m.city().unwrap().id, results[0].id);
    let ticket = m.begin().unwrap();
    assert!(weather_view::key(&mut m, 0, b"\x1b", 2, true).cancel);
    assert!(!m.complete(ticket, Ok(parse_forecast(FORECAST, 1798569000).unwrap())));
    assert!(weather_view::key(&mut m, 0, b"\x15", 2, true).persist);
    assert!(m.settings.fahrenheit);
    assert!(weather_view::key(&mut m, 0, b"\x10", 2, true).persist);
    assert!(m.settings.widget);
    assert_eq!(m.settings.workspace, 2);
    weather_view::key(&mut m, 0x99, b"p", 2, true);
    assert!(m.settings.widget, "release must not toggle pin");
    let mut encoded = String::new();
    m.settings.write(&mut encoded).unwrap();
    let read = Settings::parse(&encoded).unwrap();
    assert!(read.widget && read.fahrenheit);
    assert_eq!(read.cities[read.selected].id, results[0].id);
}
struct Check {
    bounds: Rect,
    texts: std::vec::Vec<String>,
    fills: usize,
}
impl Painter for Check {
    fn fill(&mut self, r: Rect, _: u32) {
        assert!(r.x >= self.bounds.x && r.y >= self.bounds.y && r.w > 0 && r.h > 0);
        assert!(
            r.x + r.w <= self.bounds.x + self.bounds.w
                && r.y + r.h <= self.bounds.y + self.bounds.h
        );
        self.fills += 1;
    }
    fn text(&mut self, x: i32, y: i32, s: &str, _: u32, size: u16) {
        assert!(x >= self.bounds.x && y >= self.bounds.y);
        assert!(y + crate::ui::text_height(size) <= self.bounds.y + self.bounds.h);
        self.texts.push(s.into());
    }
}
#[test]
fn actual_app_widget_renderer_and_inputs_fit_normal_compact_maximized() {
    let mut m = model();
    let f = parse_forecast(FORECAST, 1798569000).unwrap();
    m.restore_cache(city().id, f);
    let (results, count) = parse_search(SEARCH).unwrap();
    m.results = results;
    m.result_count = count;
    for (w, h) in [(940, 760), (360, 400), (1280, 800), (240, 220)] {
        let r = Rect { x: 12, y: 32, w, h };
        let l = Layout::new(r);
        let mut p = Check {
            bounds: l.body,
            texts: std::vec![],
            fills: 0,
        };
        weather_view::draw(&mut p, &m, r);
        assert!(p.fills > 0);
        assert_eq!(
            l.hit(&m, l.search.x + 2, l.search.y + 2),
            Some(Action::Search)
        );
        for (i, b) in l.buttons.iter().enumerate() {
            assert_eq!(
                l.hit(&m, b.x + 1, b.y + 1),
                Some([Action::Units, Action::Pin, Action::Refresh, Action::Remove][i])
            );
        }
        if h >= 400 {
            for i in 0..count {
                assert_eq!(
                    l.hit(&m, l.side.x + 20, l.list_y + i as i32 * l.row_height + 5),
                    Some(Action::Result(i))
                );
            }
        }
    }
    m.settings.bounds = Rect {
        x: 16,
        y: 70,
        w: 264,
        h: 196,
    };
    let mut p = Check {
        bounds: m.settings.bounds,
        texts: std::vec![],
        fills: 0,
    };
    weather_view::draw_widget(&mut p, &m);
    assert!(p.texts.iter().any(|t| t.contains("Madrid")));
    assert!(p.texts.iter().any(|t| t.contains("stale")));
    let mut input = WidgetInput::default();
    input.pointer(&mut m, 25, 80, true, false, 640, 480);
    assert_eq!(
        input.pointer(&mut m, 1000, 1000, true, true, 640, 480),
        WidgetAction::Changed
    );
    assert!(m.settings.bounds.x + m.settings.bounds.w <= 640);
    assert_eq!(
        input.pointer(&mut m, 1000, 1000, false, true, 640, 480),
        WidgetAction::Save
    );
    let r = m.settings.bounds;
    input.pointer(&mut m, r.x + 20, r.y + 50, true, false, 640, 480);
    assert_eq!(
        input.pointer(&mut m, r.x + 20, r.y + 50, false, true, 640, 480),
        WidgetAction::Open
    );
    input.pointer(&mut m, r.x + r.w - 6, r.y + r.h - 6, true, false, 640, 480);
    input.pointer(&mut m, 0, 0, true, true, 640, 480);
    assert_eq!((m.settings.bounds.w, m.settings.bounds.h), (220, 180));
    assert_eq!(
        input.pointer(&mut m, 0, 0, false, true, 640, 480),
        WidgetAction::Save
    );
    let r = m.settings.bounds;
    m.settings.widget = true;
    assert_eq!(
        input.pointer(&mut m, r.x + r.w - 10, r.y + 10, true, false, 640, 480),
        WidgetAction::Save
    );
    assert!(!m.settings.widget);
}
