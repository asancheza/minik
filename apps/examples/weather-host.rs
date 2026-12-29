//! HOST-only pixels from the real Weather renderer and bundled UI glyph rasterizer.
use minik_apps::{
    graphical_games::Painter,
    ui,
    weather::{self, Model},
    weather_view,
    wm::Rect,
};
use std::{env, fs::File, io::Write};

struct Pixels {
    width: i32,
    height: i32,
    data: Vec<u32>,
}
impl Painter for Pixels {
    fn fill(&mut self, r: Rect, color: u32) {
        for y in r.y.max(0)..(r.y + r.h).min(self.height) {
            for x in r.x.max(0)..(r.x + r.w).min(self.width) {
                self.data[(y * self.width + x) as usize] = color;
            }
        }
    }
    fn text(&mut self, x: i32, y: i32, text: &str, color: u32, size: u16) {
        let advance = ui::text_advance(size);
        for (i, ch) in text.chars().enumerate() {
            for yy in 0..ui::text_height(size) {
                for xx in 0..advance {
                    let px = x + i as i32 * advance + xx;
                    let py = y + yy;
                    if px >= 0 && px < self.width && py >= 0 && py < self.height {
                        let alpha =
                            ui::character_coverage(ch, size, 1, &[], xx as usize, yy as usize);
                        let at = (py * self.width + px) as usize;
                        self.data[at] = ui::blend(self.data[at], color, alpha);
                    }
                }
            }
        }
    }
}
fn main() {
    let args: Vec<_> = env::args().collect();
    assert_eq!(args.len(), 5, "weather-host MODE WIDTH HEIGHT OUTPUT.ppm");
    let mode = &args[1];
    let width = args[2].parse().unwrap();
    let height = args[3].parse().unwrap();
    assert!((240..=1600).contains(&width) && (220..=1200).contains(&height));
    let mut model = Model::default();
    if mode != "empty" {
        let (cities, _) =
            weather::parse_search(include_str!("../assets/weather/madrid-search.json")).unwrap();
        model.settings.add(cities[0]).unwrap();
        let forecast = weather::parse_forecast(
            include_str!("../assets/weather/madrid-forecast.json"),
            1798569000,
        )
        .unwrap();
        model.restore_cache(cities[0].id, forecast);
    }
    if mode == "error" {
        model
            .error
            .set("HOST offline fixture: connection unavailable")
            .unwrap();
    }
    let mut pixels = Pixels {
        width,
        height,
        data: vec![0x0d1527; (width * height) as usize],
    };
    pixels.text(
        10,
        8,
        "HOST / FIXTURE 2026-12-29 / NOT NATIVE",
        0xffd685,
        10,
    );
    if mode == "widget" {
        model.settings.bounds = Rect {
            x: 18,
            y: 50,
            w: (width - 36).min(360),
            h: 220.min(height - 70),
        };
        weather_view::draw_widget(&mut pixels, &model);
    } else {
        let window = Rect {
            x: 0,
            y: 32,
            w: width,
            h: height - 32,
        };
        pixels.fill(Rect { h: 40, ..window }, 0x273b50);
        pixels.text(18, 44, "Weather", 0xf0f5ff, 16);
        weather_view::draw(&mut pixels, &model, window);
    }
    let mut output = File::create(&args[4]).unwrap();
    write!(output, "P6\n{width} {height}\n255\n").unwrap();
    for pixel in pixels.data {
        output
            .write_all(&[(pixel >> 16) as u8, (pixel >> 8) as u8, pixel as u8])
            .unwrap();
    }
    println!("HOST real Weather renderer: mode={mode} {width}x{height}; fixture, not current weather or Native proof");
}
