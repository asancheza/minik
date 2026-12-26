use super::{engine, os, ui, Rect, Row};
#[cfg(feature = "web-fonts")]
use super::{Buffer, URL};
use core::cell::Cell;
#[cfg(not(feature = "web-fonts"))]
use minik_apps::font;
use minik_apps::font::web;

#[cfg(feature = "web-fonts")]
#[path = "browser_font_rich.rs"]
mod rich;
#[cfg(feature = "web-fonts")]
pub use rich::Cache;

fn generic_advance(notice: &Cell<bool>, family: &str, size: u16, character: char) -> Option<i32> {
    if !web::proportional_fallback(family) {
        return None;
    }
    let advance = ui::proportional_advance(character, size)?;
    if !notice.replace(true) {
        os::println!("browser: generic sans fallback=bundled Inter atlas; not the requested web face; regular weight only");
    }
    Some(advance)
}
fn draw_generic(row: &mut Row<'_>, rect: Rect, character: char, size: u16, x: i64, color: u32) {
    let height = ui::proportional_height(size);
    let top = (rect.y + (rect.h - height) / 2) * row.scale;
    let y = row.physical_y - top;
    if y >= 0 && y < height * row.scale {
        let left = rect.x * row.scale + ((x * i64::from(row.scale) + 32) / 64) as i32;
        let span = height * row.scale;
        let begin = (row.x - left).max(0);
        let end = span.min(row.x + row.pixels.len() as i32 - left);
        for column in begin..end {
            row.physical_alpha(
                left + column,
                color,
                ui::proportional_coverage(
                    character,
                    size,
                    row.scale,
                    row.inter2,
                    column as usize,
                    y as usize,
                ),
            );
        }
    }
}

#[cfg(not(feature = "web-fonts"))]
mod basic {
    use super::*;
    pub struct Cache {
        pub loaded: usize,
        pub failed: usize,
        pub error: Option<font::Error>,
        pub fallback: Cell<usize>,
        generic_notice: Cell<bool>,
        scale: i32,
    }
    impl Cache {
        pub fn new(_profile: bool, scale: i32) -> Result<&'static mut Self, os::http::Error> {
            let address = os::memory::reserve(
                core::mem::size_of::<Self>().div_ceil(os::PAGE_SIZE),
                os::VM_READ | os::VM_WRITE,
            )?;
            let pointer = address as *mut Self;
            unsafe {
                pointer.write(Self {
                    loaded: 0,
                    failed: 0,
                    error: None,
                    fallback: Cell::new(0),
                    generic_notice: Cell::new(false),
                    scale,
                });
                Ok(&mut *pointer)
            }
        }
        pub fn reset(&mut self) {
            self.failed = 0;
            self.error = None;
            self.fallback.set(0);
            self.generic_notice.set(false);
        }
        pub fn scale(&mut self, scale: i32) {
            self.scale = scale.clamp(1, 4);
        }
        pub fn load(
            &mut self,
            engine: &engine::Engine<'_>,
            _client: &mut os::http::Client,
            _current: &str,
            width: i32,
            height: i32,
            _referrer: Option<&str>,
        ) {
            let failed = engine.font_faces[..engine.font_face_count]
                .iter()
                .filter(|face| {
                    face.active(width, height)
                        && engine.nodes[..engine.count].iter().any(|node| {
                            node.style.display != 0
                                && node.text.len != 0
                                && web::family_matches(
                                    engine.text(node.style.font_family),
                                    engine.text(face.family),
                                )
                        })
                })
                .count();
            if failed != 0 && self.error.is_none() {
                os::eprintln!("browser: {}", font::Error::Disabled);
            }
            self.failed = failed;
            self.error = (failed != 0).then_some(font::Error::Disabled);
        }
        pub fn has_text_metrics(&self) -> bool {
            self.generic_notice.get()
        }
        pub fn draw(
            &mut self,
            row: &mut Row<'_>,
            rect: Rect,
            text: &str,
            style: engine::Style,
            family: &str,
            color: u32,
        ) {
            debug_assert_eq!(row.scale, self.scale);
            let mut x = 0i64;
            for character in text.chars() {
                self.fallback.set(self.fallback.get().saturating_add(1));
                let advance = if let Some(advance) = generic_advance(
                    &self.generic_notice,
                    family,
                    style.font_size_fixed(),
                    character,
                ) {
                    draw_generic(row, rect, character, style.font_size_fixed(), x, color);
                    advance
                } else {
                    let mut encoded = [0; 4];
                    row.web_text(
                        rect.x + ((x + 32) / 64) as i32,
                        rect.y + (rect.h - ui::web_text_height(style.font as u16)) / 2,
                        character.encode_utf8(&mut encoded),
                        color,
                        style.font as u16,
                    );
                    ui::web_text_advance(style.font as u16) * 64
                };
                x += i64::from(
                    (advance + style.letter_spacing.fixed_size(style.font_size_fixed())).max(0),
                );
            }
        }
    }
    impl engine::TextMetrics for Cache {
        fn advance(
            &self,
            family: &str,
            weight: u16,
            size: u16,
            character: char,
        ) -> Result<Option<i32>, font::Error> {
            self.advance_fixed(family, weight, size * 64, character)
        }
        fn advance_fixed(
            &self,
            family: &str,
            _weight: u16,
            size: u16,
            character: char,
        ) -> Result<Option<i32>, font::Error> {
            self.fallback.set(self.fallback.get().saturating_add(1));
            Ok(generic_advance(
                &self.generic_notice,
                family,
                size,
                character,
            ))
        }
        fn height(&self, family: &str, weight: u16, size: u16) -> Result<Option<i32>, font::Error> {
            self.height_fixed(family, weight, size * 64)
        }
        fn height_fixed(
            &self,
            family: &str,
            _weight: u16,
            size: u16,
        ) -> Result<Option<i32>, font::Error> {
            Ok(web::proportional_fallback(family).then(|| ui::proportional_height(size)))
        }
    }
}
#[cfg(not(feature = "web-fonts"))]
pub use basic::Cache;
