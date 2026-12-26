extern crate std;
use super::*;
use std::{vec, vec::Vec};

fn u16_at(bytes: &mut [u8], at: usize, value: u16) {
    bytes[at..at + 2].copy_from_slice(&value.to_be_bytes());
}
fn i16_at(bytes: &mut [u8], at: usize, value: i16) {
    u16_at(bytes, at, value as u16);
}
fn u32_at(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_be_bytes());
}

fn outline(points: &[(i16, i16, bool)]) -> Vec<u8> {
    let mut bytes = vec![0; 14 + points.len() * 5];
    u16_at(&mut bytes, 0, 1);
    i16_at(&mut bytes, 2, points.iter().map(|p| p.0).min().unwrap());
    i16_at(&mut bytes, 4, points.iter().map(|p| p.1).min().unwrap());
    i16_at(&mut bytes, 6, points.iter().map(|p| p.0).max().unwrap());
    i16_at(&mut bytes, 8, points.iter().map(|p| p.1).max().unwrap());
    u16_at(&mut bytes, 10, points.len() as u16 - 1);
    let mut x = 0;
    let mut y = 0;
    for (index, point) in points.iter().enumerate() {
        bytes[14 + index] = u8::from(point.2);
        i16_at(&mut bytes, 14 + points.len() + index * 2, point.0 - x);
        i16_at(&mut bytes, 14 + points.len() * 3 + index * 2, point.1 - y);
        x = point.0;
        y = point.1;
    }
    bytes
}

/// Original geometric glyphs, generated here, not acquired/copied font artwork.
fn fixture() -> Vec<u8> {
    let a = outline(&[(0, 0, true), (1000, 0, true), (500, 1000, true)]);
    let b = outline(&[
        (0, 0, true),
        (500, 0, true),
        (700, 500, false),
        (500, 1000, true),
        (0, 1000, true),
    ]);
    let accent = outline(&[
        (0, 0, true),
        (300, 0, true),
        (300, 150, true),
        (0, 150, true),
    ]);
    let mut composite = vec![0; 26];
    i16_at(&mut composite, 0, -1);
    i16_at(&mut composite, 6, 1000);
    i16_at(&mut composite, 8, 1250);
    u16_at(&mut composite, 10, 0x23);
    u16_at(&mut composite, 12, 1);
    u16_at(&mut composite, 18, 3);
    u16_at(&mut composite, 20, 4);
    i16_at(&mut composite, 22, 350);
    i16_at(&mut composite, 24, 1100);
    let mut glyf = Vec::new();
    let mut loca = vec![0; 24];
    for (index, glyph) in [vec![], a, b, composite, accent].iter().enumerate() {
        u32_at(&mut loca, index * 4, glyf.len() as u32);
        glyf.extend_from_slice(glyph);
    }
    u32_at(&mut loca, 20, glyf.len() as u32);
    let mut head = vec![0; 54];
    u32_at(&mut head, 0, 0x10000);
    u32_at(&mut head, 12, 0x5f0f3cf5);
    u16_at(&mut head, 18, 1000);
    i16_at(&mut head, 50, 1);
    let mut maxp = vec![0; 32];
    u32_at(&mut maxp, 0, 0x10000);
    u16_at(&mut maxp, 4, 5);
    let mut hhea = vec![0; 36];
    u32_at(&mut hhea, 0, 0x10000);
    i16_at(&mut hhea, 4, 1000);
    i16_at(&mut hhea, 6, -250);
    i16_at(&mut hhea, 8, 100);
    u16_at(&mut hhea, 34, 5);
    let mut hmtx = vec![0; 20];
    for (index, advance) in [300, 1100, 700, 1100, 300].iter().enumerate() {
        u16_at(&mut hmtx, index * 4, *advance);
    }
    let mut cmap = vec![0; 12 + 16 + 36];
    u16_at(&mut cmap, 2, 1);
    u16_at(&mut cmap, 4, 3);
    u16_at(&mut cmap, 6, 10);
    u32_at(&mut cmap, 8, 12);
    u16_at(&mut cmap, 12, 12);
    u32_at(&mut cmap, 16, 52);
    u32_at(&mut cmap, 24, 3);
    for (index, (character, glyph)) in [(65, 1), (66, 2), (193, 3)].iter().enumerate() {
        let at = 28 + index * 12;
        u32_at(&mut cmap, at, *character);
        u32_at(&mut cmap, at + 4, *character);
        u32_at(&mut cmap, at + 8, *glyph);
    }
    let mut tables = [
        (b"cmap", cmap),
        (b"glyf", glyf),
        (b"head", head),
        (b"hhea", hhea),
        (b"hmtx", hmtx),
        (b"loca", loca),
        (b"maxp", maxp),
    ];
    tables.sort_by_key(|table| table.0);
    let mut bytes = vec![0; 12 + tables.len() * 16];
    u32_at(&mut bytes, 0, 0x10000);
    u16_at(&mut bytes, 4, tables.len() as u16);
    for (index, (tag, table)) in tables.iter().enumerate() {
        let at = 12 + index * 16;
        bytes[at..at + 4].copy_from_slice(*tag);
        let start = bytes.len();
        u32_at(&mut bytes, at + 8, start as u32);
        u32_at(&mut bytes, at + 12, table.len() as u32);
        bytes.extend_from_slice(table);
        while bytes.len() % 4 != 0 {
            bytes.push(0);
        }
    }
    bytes
}

#[test]
fn real_truetype_metrics_quadratics_composites_and_pixels() {
    let bytes = fixture();
    let font = Font::parse(&bytes).unwrap();
    assert_eq!(font.line_metrics(20).unwrap(), (20.0, -5.0, 2.0));
    let a = font.metrics('A', 20).unwrap();
    assert_eq!(
        a,
        GlyphMetrics {
            advance: 22.0,
            left: 0,
            top: -20,
            width: 20,
            height: 20
        }
    );
    let b = font.metrics('B', 20).unwrap();
    assert_eq!(b.advance, 14.0);
    assert_ne!(a.advance, b.advance);
    let composite = font.metrics('Á', 20).unwrap();
    assert_eq!(
        (composite.width, composite.height, composite.top),
        (20, 25, -25)
    );
    let mut pixels = [0; 1024];
    let mut edges = [Edge::EMPTY; EDGES];
    font.rasterize('A', 20, &mut pixels, &mut edges).unwrap();
    assert_eq!(pixels[10 * 20 + 10], 255);
    assert_eq!(pixels[0], 0);
    assert!(pixels[..400].iter().any(|p| *p > 0 && *p < 255));
    font.rasterize('B', 20, &mut pixels, &mut edges).unwrap();
    assert_eq!(pixels[10 * usize::from(b.width) + 3], 255);
    font.rasterize('Á', 20, &mut pixels, &mut edges).unwrap();
    assert_eq!(pixels[1 * 20 + 9], 255); // translated accent, not a renamed base glyph
    assert_eq!(pixels[4 * 20 + 9], 0);
    assert_eq!(pixels[20 * 20 + 10], 255);
}

#[test]
fn malformed_containers_storage_and_work_limits_are_explicit() {
    let bytes = fixture();
    for prefix in [b"wOFF", b"wOF2", b"OTTO", b"ttcf"] {
        let mut bad = bytes.clone();
        bad[..4].copy_from_slice(prefix);
        assert!(matches!(Font::parse(&bad), Err(Error::Format)));
    }
    for end in 0..bytes.len() - 4 {
        assert!(Font::parse(&bytes[..end]).is_err(), "{end}");
    }
    let mut bad = bytes.clone();
    u32_at(&mut bad, 20, u32::MAX);
    assert!(matches!(Font::parse(&bad), Err(Error::Malformed)));
    let font = Font::parse(&bytes).unwrap();
    assert_eq!(font.metrics('漢', 20), Err(Error::MissingGlyph));
    assert_eq!(font.metrics('A', 257), Err(Error::GlyphLimit));
    assert_eq!(
        font.rasterize('A', 20, &mut [0; 10], &mut [Edge::EMPTY; EDGES]),
        Err(Error::Storage)
    );
    assert_eq!(
        font.rasterize('A', 20, &mut [0; 400], &mut [Edge::EMPTY; 2]),
        Err(Error::EdgeLimit)
    );
}

#[test]
fn cache_eviction_reset_and_failed_loads_do_not_publish_pixels() {
    let bytes = fixture();
    let font = Font::parse(&bytes).unwrap();
    let mut entries = [CacheEntry::EMPTY; 1];
    let mut pixels = [0; 400];
    let mut edges = [Edge::EMPTY; EDGES];
    let mut cache = GlyphCache::new(font, &mut entries, &mut pixels, &mut edges).unwrap();
    assert_eq!(cache.glyph('A', 20).unwrap().1.len(), 400);
    assert_eq!(cache.glyph('漢', 20), Err(Error::MissingGlyph));
    assert_eq!(cache.used, 400);
    assert_eq!(cache.glyph('B', 20).unwrap().0.advance, 14.0);
    assert!(cache.used < 400);
    cache.reset();
    assert_eq!(cache.used, 0);
    assert!(cache.entries.iter().all(|e| !e.valid));
    assert!(cache.pixels.iter().all(|p| *p == 0));
    assert_eq!(cache.glyph('A', 20).unwrap().0.advance, 22.0);
}

#[test]
fn composite_cycles_and_unsupported_attachment_do_not_enter_decoder_recursion() {
    let bytes = fixture();
    let raw = Face::parse(&bytes, 0).unwrap();
    let glyf = raw.raw_face().table(Tag::from_bytes(b"glyf")).unwrap();
    let loca = raw.raw_face().table(Tag::from_bytes(b"loca")).unwrap();
    let start = glyf.as_ptr() as usize - bytes.as_ptr() as usize
        + u32::from_be_bytes(loca[12..16].try_into().unwrap()) as usize;
    let mut bad = bytes.clone();
    u16_at(&mut bad, start + 12, 3);
    assert_eq!(
        Font::parse(&bad).unwrap().metrics('Á', 20),
        Err(Error::CompositeLimit)
    );
    for flags in [0x21, 0x823] {
        let mut bad = bytes.clone();
        u16_at(&mut bad, start + 10, flags);
        assert_eq!(
            Font::parse(&bad).unwrap().metrics('Á', 20),
            Err(Error::UnsupportedComposite)
        );
    }
    let mut variable = bytes.clone();
    variable[12..16].copy_from_slice(b"fvar");
    assert!(matches!(Font::parse(&variable), Err(Error::Variable)));
}
