//! HOST render of the production client painter. PCM here is a marked test fixture.
use minik_apps::{
    ui,
    voice_memos::{self, Edit, Mode, Model, Paint},
    wm::Rect,
};
use std::{fs::File, io::Write};

struct Raster {
    pixels: Vec<u8>,
    width: usize,
    height: usize,
}
impl Raster {
    fn pixel(&mut self, x: i32, y: i32, color: u32, alpha: u8) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let at = (y as usize * self.width + x as usize) * 3;
        for (i, shift) in [16, 8, 0].into_iter().enumerate() {
            let source = (color >> shift) & 255;
            self.pixels[at + i] = ((source * u32::from(alpha)
                + u32::from(self.pixels[at + i]) * (255 - u32::from(alpha)))
                / 255) as u8;
        }
    }
}
impl Paint for Raster {
    fn fill(&mut self, r: Rect, color: u32) {
        for y in r.y.max(0)..(r.y + r.h).min(self.height as i32) {
            for x in r.x.max(0)..(r.x + r.w).min(self.width as i32) {
                self.pixel(x, y, color, 255);
            }
        }
    }
    fn rounded(&mut self, r: Rect, radius: i32, color: u32) {
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                let cx = x.clamp(r.x + radius - 1, r.x + r.w - radius);
                let cy = y.clamp(r.y + radius - 1, r.y + r.h - radius);
                if (x - cx).pow(2) + (y - cy).pow(2) <= radius.pow(2) {
                    self.pixel(x, y, color, 255);
                }
            }
        }
    }
    fn text(&mut self, x: i32, y: i32, text: &str, color: u32) {
        let mut cx = x;
        for b in text.bytes() {
            for yy in 0..20 {
                for xx in 0..20 {
                    self.pixel(
                        cx + xx,
                        y + yy,
                        color,
                        ui::ui_scaled_coverage(b, 1, &[], xx as usize, yy as usize),
                    );
                }
            }
            cx += ui::ui_advance(b);
        }
    }
}
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let output = args
        .get(1)
        .expect("usage: voice_memos_view OUTPUT.ppm [empty|recording|saved|rename]");
    let state = args.get(2).map(String::as_str).unwrap_or("empty");
    let mut model = Model::default();
    model.limit = voice_memos::frame_limit(2 * 1024 * 1024);
    if state != "empty" {
        let fixture: Vec<i16> = (0..96_000)
            .map(|i| {
                let triangle = ((i / 2 % 192) as i32 - 96).abs() - 48;
                (triangle * (80 + i as i32 / 800)) as i16
            })
            .collect();
        model.wave.push(&fixture);
        model.frames = 48_000;
        if state == "recording" {
            model.mode = Mode::Recording;
            model.level = 21_600;
            model
                .status
                .set("HOST PCM fixture only. Native microphone not exercised.")
                .unwrap();
        } else {
            model.count = 2;
            model.notes[0].title.set("Morning idea").unwrap();
            model.notes[0].frames = 48_000;
            model.notes[1].title.set("Meeting notes").unwrap();
            model.notes[1].frames = 280_000;
            model.selected = Some(0);
            model
                .status
                .set("HOST saved-note fixture. Production UI and bundled Inter font.")
                .unwrap();
            if state == "rename" {
                model.edit = Edit::Rename;
                model.entry.set("A new title").unwrap();
            }
        }
    }
    let mut raster = Raster {
        pixels: vec![30; 980 * 640 * 3],
        width: 980,
        height: 640,
    };
    voice_memos::draw(
        &mut raster,
        &model,
        Rect {
            x: 0,
            y: 0,
            w: 980,
            h: 640,
        },
    );
    raster.text(
        14,
        10,
        "HOST client rendering - not a Native microphone capture",
        0xffc674,
    );
    let mut file = File::create(output).unwrap();
    write!(file, "P6\n{} {}\n255\n", raster.width, raster.height).unwrap();
    file.write_all(&raster.pixels).unwrap();
}
