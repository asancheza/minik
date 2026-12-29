//! Original chess silhouettes, baked from small integer vector paths. No font,
//! image asset, allocation or per-frame path tessellation is needed.
use crate::{
    chess::{BISHOP, KING, KNIGHT, PAWN, QUEEN, ROOK},
    graphical_games::{rect, Painter},
    ui,
    wm::Rect,
};

const SIZE: i32 = 64;

const fn polygon(x: i32, y: i32, points: &[(i32, i32)]) -> bool {
    let mut inside = false;
    let mut j = points.len() - 1;
    let mut i = 0;
    while i < points.len() {
        let (ax, ay) = points[i];
        let (bx, by) = points[j];
        if (ay > y) != (by > y) && x < ax + (y - ay) * (bx - ax) / (by - ay) {
            inside = !inside;
        }
        j = i;
        i += 1;
    }
    inside
}
const fn ellipse(x: i32, y: i32, cx: i32, cy: i32, rx: i32, ry: i32) -> bool {
    let (dx, dy) = (x - cx, y - cy);
    dx * dx * ry * ry + dy * dy * rx * rx <= rx * rx * ry * ry
}
const fn box_at(x: i32, y: i32, left: i32, top: i32, right: i32, bottom: i32) -> bool {
    x >= left && x <= right && y >= top && y <= bottom
}
const fn silhouette(kind: i8, x: i32, y: i32) -> bool {
    let base = polygon(
        x,
        y,
        &[(13, 58), (13, 55), (17, 49), (47, 49), (51, 55), (51, 58)],
    );
    if base {
        return true;
    }
    match kind {
        PAWN => {
            ellipse(x, y, 32, 21, 8, 8)
                || box_at(x, y, 24, 30, 40, 33)
                || polygon(
                    x,
                    y,
                    &[(28, 32), (36, 32), (38, 43), (44, 49), (20, 49), (26, 43)],
                )
        }
        KNIGHT => polygon(
            x,
            y,
            &[
                (18, 49),
                (22, 38),
                (21, 32),
                (17, 28),
                (20, 20),
                (27, 14),
                (29, 6),
                (35, 12),
                (40, 14),
                (48, 23),
                (50, 25),
                (49, 29),
                (42, 33),
                (36, 29),
                (35, 34),
                (40, 42),
                (45, 49),
            ],
        ),
        BISHOP => {
            let head =
                ellipse(x, y, 32, 23, 11, 12) || polygon(x, y, &[(32, 6), (22, 21), (42, 21)]);
            let slit = x >= 31 && y >= 12 && y <= 23 && (x + y - 51).abs() <= 2;
            head && !slit
                || box_at(x, y, 22, 35, 42, 38)
                || polygon(
                    x,
                    y,
                    &[(27, 33), (37, 33), (38, 43), (44, 49), (20, 49), (26, 43)],
                )
        }
        ROOK => {
            box_at(x, y, 17, 12, 47, 26) && !(y < 20 && (x >= 24 && x <= 28 || x >= 36 && x <= 40))
                || polygon(
                    x,
                    y,
                    &[(22, 26), (42, 26), (40, 43), (46, 49), (18, 49), (24, 43)],
                )
        }
        QUEEN => {
            ellipse(x, y, 17, 12, 3, 3)
                || ellipse(x, y, 32, 8, 3, 3)
                || ellipse(x, y, 47, 12, 3, 3)
                || polygon(
                    x,
                    y,
                    &[
                        (17, 15),
                        (25, 23),
                        (32, 11),
                        (39, 23),
                        (47, 15),
                        (42, 31),
                        (22, 31),
                    ],
                )
                || box_at(x, y, 22, 31, 42, 34)
                || polygon(
                    x,
                    y,
                    &[(27, 34), (37, 34), (38, 43), (44, 49), (20, 49), (26, 43)],
                )
        }
        KING => {
            box_at(x, y, 29, 5, 35, 21)
                || box_at(x, y, 25, 10, 39, 15)
                || ellipse(x, y, 32, 24, 12, 8)
                || polygon(
                    x,
                    y,
                    &[(22, 25), (42, 25), (38, 42), (44, 49), (20, 49), (26, 42)],
                )
                || box_at(x, y, 22, 31, 42, 34)
        }
        _ => false,
    }
}
const fn masks() -> [[u64; 64]; 6] {
    let mut result = [[0; 64]; 6];
    let mut kind = PAWN;
    while kind <= KING {
        let mut y = 0;
        while y < SIZE {
            let mut x = 0;
            while x < SIZE {
                if silhouette(kind, x, y) {
                    result[kind as usize - 1][y as usize] |= 1 << x;
                }
                x += 1;
            }
            y += 1;
        }
        kind += 1;
    }
    result
}
static MASKS: [[u64; 64]; 6] = masks();

fn ink(kind: usize, x: i32, y: i32) -> bool {
    (0..SIZE).contains(&x) && (0..SIZE).contains(&y) && MASKS[kind][y as usize] & (1 << x) != 0
}
fn detail(kind: i8, x: i32, y: i32) -> bool {
    box_at(x, y, 17, 52, 47, 53)
        || match kind {
            KNIGHT => ellipse(x, y, 38, 20, 2, 2) || box_at(x, y, 44, 27, 49, 28),
            ROOK => box_at(x, y, 18, 25, 46, 26),
            PAWN => box_at(x, y, 25, 31, 39, 32),
            QUEEN | KING => box_at(x, y, 23, 32, 41, 33),
            BISHOP => box_at(x, y, 23, 36, 41, 37),
            _ => false,
        }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    struct Raster {
        bounds: Rect,
        scale: i32,
        row: Option<i32>,
        pixels: Vec<u32>,
    }
    impl Raster {
        fn new(bounds: Rect, scale: i32, background: u32) -> Self {
            Self {
                bounds,
                scale,
                row: None,
                pixels: std::vec![background;(bounds.w*bounds.h*scale*scale) as usize],
            }
        }
    }
    impl Painter for Raster {
        fn fill(&mut self, r: Rect, color: u32) {
            assert!(
                r.w > 0
                    && r.h > 0
                    && self.bounds.contains(r.x, r.y)
                    && self.bounds.contains(r.x + r.w - 1, r.y + r.h - 1),
                "piece escaped its tile: {r:?}"
            );
            if let Some(y) = self.row {
                assert_eq!(r.y, y);
                assert_eq!(r.h, 1);
            }
            for y in (r.y - self.bounds.y) * self.scale..(r.y + r.h - self.bounds.y) * self.scale {
                for x in
                    (r.x - self.bounds.x) * self.scale..(r.x + r.w - self.bounds.x) * self.scale
                {
                    self.pixels[(y * self.bounds.w * self.scale + x) as usize] = color;
                }
            }
        }
        fn text(&mut self, _: i32, _: i32, _: &str, _: u32, _: u16) {
            panic!("chess artwork must not fall back to letters or a font");
        }
        fn scanline(&self) -> Option<i32> {
            self.row
        }
    }

    #[test]
    fn six_distinct_graphical_shapes_in_both_colors_at_every_layout_size() {
        for size in [14, 18, 20, 24, 32, 38, 54, 64, 100] {
            let r = rect(23, 39, size, size);
            for background in [0xbdccd4, 0x536e80, 0x73999d] {
                let mut shapes: Vec<Vec<bool>> = Vec::new();
                for kind in PAWN..=KING {
                    let mut white = Raster::new(r, 1, background);
                    let mut black = Raster::new(r, 1, background);
                    draw(&mut white, r, kind, background);
                    draw(&mut black, r, -kind, background);
                    let shape: Vec<bool> = white.pixels.iter().map(|p| *p != background).collect();
                    let dark_shape: Vec<bool> =
                        black.pixels.iter().map(|p| *p != background).collect();
                    assert_eq!(shape, dark_shape);
                    assert_ne!(white.pixels, black.pixels);
                    assert!(shape.iter().filter(|v| **v).count() > (size * size / 6) as usize);
                    assert!(shape.iter().filter(|v| **v).count() < (size * size * 3 / 4) as usize);
                    assert!(
                        !shapes.contains(&shape),
                        "pieces collapsed to same shape at {size}px"
                    );
                    assert!(shape[..size as usize].iter().all(|v| !*v));
                    assert!(shape[(size * (size - 1)) as usize..].iter().all(|v| !*v));
                    shapes.push(shape);
                }
            }
        }
    }

    #[test]
    fn twelve_piece_rasters_match_native_scanline_contract_at_scale_one_and_two() {
        for size in [18, 20, 32, 54, 100] {
            let r = rect(23, 39, size, size);
            for scale in [1, 2] {
                for kind in PAWN..=KING {
                    for piece in [kind, -kind] {
                        let background = 0x536e80;
                        let mut whole = Raster::new(r, scale, background);
                        let mut rows = Raster::new(r, scale, background);
                        draw(&mut whole, r, piece, background);
                        for y in r.y..r.y + r.h {
                            rows.row = Some(y);
                            draw(&mut rows, r, piece, background);
                        }
                        assert_eq!(
                            whole.pixels, rows.pixels,
                            "piece {piece}, {size}px, scale {scale}"
                        );
                        rows.row = Some(r.y - 1);
                        draw(&mut rows, r, piece, background);
                        rows.row = Some(r.y + r.h);
                        draw(&mut rows, r, piece, background);
                        assert_eq!(whole.pixels, rows.pixels);
                    }
                }
            }
        }
    }
}
/// Four coverage samples per output pixel, coalesced into horizontal runs.
/// A scanline painter touches only its current row, including at HiDPI scale.
pub(super) fn draw(p: &mut impl Painter, r: Rect, piece: i8, background: u32) {
    if !(PAWN..=KING).contains(&piece.abs()) || r.w <= 0 || r.h <= 0 {
        return;
    }
    let kind = piece.unsigned_abs() as usize - 1;
    let stroke = (SIZE / r.w.min(r.h)).clamp(2, 5);
    let (top, bottom, edge) = if piece > 0 {
        (0xfcfcf8, 0xc6d4e0, 0x35485d)
    } else {
        (0x435b74, 0x1c2a3e, 0xd8e5ee)
    };
    let first = p.scanline().map_or(0, |y| (y - r.y).max(0));
    let last = p.scanline().map_or(r.h, |y| (y - r.y + 1).min(r.h));
    for row in first..last {
        let mut start = 0;
        let mut run = background;
        for col in 0..=r.w {
            let mut color = background;
            if col < r.w {
                let (mut red, mut green, mut blue) = (0, 0, 0);
                for sy in [1, 3] {
                    for sx in [1, 3] {
                        let x = (col * 4 + sx) * SIZE / (r.w * 4);
                        let y = (row * 4 + sy) * SIZE / (r.h * 4);
                        let sample = if !ink(kind, x, y) {
                            background
                        } else if !ink(kind, x - stroke, y)
                            || !ink(kind, x + stroke, y)
                            || !ink(kind, x, y - stroke)
                            || !ink(kind, x, y + stroke)
                            || detail(piece.abs(), x, y)
                        {
                            edge
                        } else {
                            ui::blend(top, bottom, (y * 3).min(255) as u8)
                        };
                        red += (sample >> 16) & 255;
                        green += (sample >> 8) & 255;
                        blue += sample & 255;
                    }
                }
                color = (red / 4) << 16 | (green / 4) << 8 | blue / 4;
            }
            if color != run || col == r.w {
                if run != background {
                    p.fill(rect(r.x + start, r.y + row, col - start, 1), run);
                }
                start = col;
                run = color;
            }
        }
    }
}
