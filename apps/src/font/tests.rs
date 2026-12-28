extern crate std;
use super::*;
use std::{vec, vec::Vec};

#[test]
fn scanline_coverage_matches_independent_winding_samples_at_holes_and_boundaries() {
    let edges = [
        Edge {
            x0: -1.25,
            y0: -0.5,
            x1: 12.125,
            y1: -0.5,
        },
        Edge {
            x0: 12.125,
            y0: -0.5,
            x1: 12.125,
            y1: 10.875,
        },
        Edge {
            x0: 12.125,
            y0: 10.875,
            x1: -1.25,
            y1: 10.875,
        },
        Edge {
            x0: -1.25,
            y0: 10.875,
            x1: -1.25,
            y1: -0.5,
        },
        Edge {
            x0: 2.5,
            y0: 2.5,
            x1: 2.5,
            y1: 8.5,
        },
        Edge {
            x0: 2.5,
            y0: 8.5,
            x1: 8.5,
            y1: 8.5,
        },
        Edge {
            x0: 8.5,
            y0: 8.5,
            x1: 8.5,
            y1: 2.5,
        },
        Edge {
            x0: 8.5,
            y0: 2.5,
            x1: 2.5,
            y1: 2.5,
        },
        Edge {
            x0: 1.25,
            y0: 1.125,
            x1: 6.5,
            y1: 9.75,
        },
        Edge {
            x0: 6.5,
            y0: 9.75,
            x1: 11.75,
            y1: 1.125,
        },
        Edge {
            x0: 11.75,
            y0: 1.125,
            x1: 1.25,
            y1: 1.125,
        },
    ];
    for y in 0..12 {
        let mut actual = [0; 14];
        let mut expected = [0; 14];
        for sy in 0..4 {
            let sample_y = y as f32 + (sy as f32 + 0.5) * 0.25;
            raster_sample(&edges, sample_y, &mut actual);
            for (x, pixel) in expected.iter_mut().enumerate() {
                for sx in 0..4 {
                    let sample_x = x as f32 + (sx as f32 + 0.5) * 0.25;
                    let mut winding = 0;
                    for edge in edges {
                        if edge.y0 <= sample_y && edge.y1 > sample_y
                            || edge.y1 <= sample_y && edge.y0 > sample_y
                        {
                            let intersection = edge.x0
                                + (sample_y - edge.y0) * (edge.x1 - edge.x0) / (edge.y1 - edge.y0);
                            if intersection > sample_x {
                                winding += if edge.y1 > edge.y0 { 1 } else { -1 };
                            }
                        }
                    }
                    *pixel += u8::from(winding != 0);
                }
            }
        }
        assert_eq!(actual, expected, "scanline {y}");
    }
}

#[test]
fn text_ink_bands_preserve_raster_overhang_with_short_and_fractional_lines() {
    let font = Font::parse_web(include_bytes!("../../assets/browser-serif.ttf")).unwrap();
    let mut edges = vec![Edge::EMPTY; EDGES];
    let mut overhang = false;
    for size in [17.25, 44.0] {
        for height in [6, 20, 64] {
            for character in ['A', 'g', 'Ä', 'Ω', 'Ж'] {
                let metrics = font.metrics_at(character, size).unwrap();
                let mut pixels = vec![0; usize::from(metrics.width) * usize::from(metrics.height)];
                font.rasterize_at(character, size, &mut pixels, &mut edges)
                    .unwrap();
                let (top, bottom) = font.ink_bounds_at(character, size, height).unwrap();
                let (asc, desc, gap) = font.line_metrics_at(size).unwrap();
                let baseline = (height as f32 - (asc - desc + gap)) * 0.5 + asc;
                for (index, _) in pixels.iter().enumerate().filter(|(_, alpha)| **alpha != 0) {
                    let y = (baseline + 0.5) as i32
                        + i32::from(metrics.top)
                        + (index / usize::from(metrics.width)) as i32;
                    assert!(
                        y >= top && y < bottom,
                        "{character}: ink {y}, band {top}..{bottom}"
                    );
                    overhang |= y < 0 || y >= height;
                }
            }
        }
    }
    assert!(overhang, "short line boxes must not clip real glyph ink");
}

#[test]
fn licensed_fallback_faces_render_real_proportional_greek_and_cyrillic_glyphs() {
    let sources: [&[u8]; 4] = [
        include_bytes!("../../assets/browser-sans.ttf"),
        include_bytes!("../../assets/browser-sans-bold.ttf"),
        include_bytes!("../../assets/browser-serif.ttf"),
        include_bytes!("../../assets/browser-serif-bold.ttf"),
    ];
    let mut shapes = Vec::new();
    for source in sources {
        let font = Font::parse_web(source).unwrap();
        assert!(font.advance_at('i', 17.0).unwrap() < font.advance_at('W', 17.0).unwrap());
        let mut edges = vec![Edge::EMPTY; EDGES];
        for character in ['é', 'Ω', 'Ж'] {
            let metrics = font.metrics_at(character, 17.0).unwrap();
            let mut pixels = vec![0; usize::from(metrics.width) * usize::from(metrics.height)];
            font.rasterize_at(character, 17.0, &mut pixels, &mut edges)
                .unwrap();
            assert!(pixels.iter().any(|&pixel| pixel != 0));
            if character == 'Ж' {
                shapes.push(pixels);
            }
        }
    }
    assert_ne!(shapes[0], shapes[1]);
    assert_ne!(shapes[2], shapes[3]);
}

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
pub(crate) fn fixture() -> Vec<u8> {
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
#[ignore = "uses an explicitly supplied runtime-downloaded WOFF2 resource, never a repository font substitution"]
fn runtime_woff2_variable_resource_changes_metrics_and_pixels() {
    let path = std::env::var("MINIK_FONT_RESOURCE").expect("set MINIK_FONT_RESOURCE");
    let input = std::fs::read(path).unwrap();
    let size = container::decoded_size(&input).unwrap();
    let mut output = vec![0; size];
    let mut scratch = vec![0; container::WOFF2_SCRATCH];
    let (length, peak) = container::decode_with_scratch(&input, &mut output, &mut scratch).unwrap();
    let original = output.clone();
    let dictionary = include_bytes!(concat!(env!("OUT_DIR"), "/brotli-dictionary.bin"));
    assert_eq!(
        container::decode_with_dictionary(&input, &mut output, &mut scratch, dictionary)
            .unwrap()
            .0,
        length
    );
    assert_eq!(output, original);
    let mut unaligned = vec![0; container::WOFF2_SCRATCH + 1];
    let (unaligned_length, unaligned_peak) =
        container::decode_with_dictionary(&input, &mut output, &mut unaligned[1..], dictionary)
            .unwrap();
    assert_eq!(unaligned_length, length);
    assert!(unaligned_peak <= container::WOFF2_SCRATCH);
    assert_eq!(output, original);
    assert_eq!(
        container::decode_with_dictionary(&input, &mut output, &mut scratch, &dictionary[..1]),
        Err(Error::Dictionary)
    );
    assert!(peak <= scratch.len());
    if let Ok(path) = std::env::var("MINIK_FONT_OUTPUT") {
        std::fs::write(path, &output[..length]).unwrap();
    }

    let font = Font::parse_web(&output[..length]).unwrap();
    let regular = font.design(400, 56).unwrap();
    let bold = font.design(700, 56).unwrap();
    let widths = (
        regular.advance('i', 56).unwrap(),
        regular.advance('W', 56).unwrap(),
    );
    assert!(widths.0 < widths.1);
    let mut edges = vec![Edge::EMPTY; EDGES];
    let mut a = vec![0; GLYPH_PIXELS];
    let mut b = vec![0; GLYPH_PIXELS];
    let first = regular.rasterize('W', 56, &mut a, &mut edges).unwrap();
    let second = bold.rasterize('W', 56, &mut b, &mut edges).unwrap();
    let a = &a[..usize::from(first.width) * usize::from(first.height)];
    let b = &b[..usize::from(second.width) * usize::from(second.height)];
    assert!(a.iter().any(|v| *v != 0));
    assert!(a != b || first != second);
    std::println!(
        "font resource={} decoded={} arena_peak={} i={} W={} regular={:?} bold={:?}",
        input.len(),
        length,
        peak,
        widths.0,
        widths.1,
        first,
        second
    );
    let heavy = font.design_at(750, 40.128).unwrap();
    let heavier = font.design_at(800, 40.128).unwrap();
    assert_ne!(
        heavy.advance_at('W', 40.128).unwrap(),
        heavier.advance_at('W', 40.128).unwrap()
    );
    let mut reused = font.design_at(400, 40.128).unwrap();
    for weight in [750, 800, 400, 700, 400] {
        reused.set_design_at(weight, 40.128).unwrap();
        let independent = font.design_at(weight, 40.128).unwrap();
        assert_eq!(
            reused.advance_at('W', 40.128).unwrap(),
            independent.advance_at('W', 40.128).unwrap()
        );
        assert_eq!(
            reused.metrics_at('W', 40.128).unwrap(),
            independent.metrics_at('W', 40.128).unwrap()
        );
        let mut reused_pixels = vec![0; GLYPH_PIXELS];
        let metrics = reused
            .rasterize_at('W', 40.128, &mut reused_pixels, &mut edges)
            .unwrap();
        let mut independent_pixels = vec![0; GLYPH_PIXELS];
        assert_eq!(
            metrics,
            independent
                .rasterize_at('W', 40.128, &mut independent_pixels, &mut edges)
                .unwrap()
        );
        assert_eq!(reused_pixels, independent_pixels);
    }
    let before = reused.advance_at('W', 40.128).unwrap();
    assert_eq!(reused.set_design_at(0, 40.128), Err(Error::Features));
    assert_eq!(reused.set_design_at(700, f32::NAN), Err(Error::Features));
    assert_eq!(reused.advance_at('W', 40.128).unwrap(), before);
    assert!(regular.advance_at('W', 40.128).unwrap() > regular.advance('W', 40).unwrap());
    assert_eq!(regular.advance_at('W', f32::NAN), Err(Error::GlyphLimit));
    assert_eq!(
        container::decode_with_scratch(&input, &mut output, &mut [0; 32]),
        Err(Error::Storage)
    );
    assert_eq!(
        container::decode_with_scratch(&input[..input.len() - 1], &mut output, &mut scratch),
        Err(Error::Malformed)
    );
}

#[test]
#[ignore = "uses two explicitly supplied advertised static faces, never repository font substitutions"]
fn runtime_woff2_static_faces_have_distinct_real_metrics_and_pixels() {
    let inputs = [
        std::env::var("MINIK_FONT_REGULAR").expect("set MINIK_FONT_REGULAR"),
        std::env::var("MINIK_FONT_SEMIBOLD").expect("set MINIK_FONT_SEMIBOLD"),
    ];
    let mut widths = Vec::new();
    let mut pixels = Vec::new();
    for (path, weight) in inputs.iter().zip([400, 600]) {
        let input = std::fs::read(path).unwrap();
        let mut output = vec![0; container::decoded_size(&input).unwrap()];
        let mut scratch = vec![0; container::WOFF2_SCRATCH];
        let (length, peak) = container::decode_with_dictionary(
            &input,
            &mut output,
            &mut scratch,
            include_bytes!(concat!(env!("OUT_DIR"), "/brotli-dictionary.bin")),
        )
        .unwrap();
        let font = Font::parse_web(&output[..length])
            .unwrap()
            .design_at(weight, 56.)
            .unwrap();
        assert!(font.advance_at('i', 56.).unwrap() < font.advance_at('W', 56.).unwrap());
        let mut edges = vec![Edge::EMPTY; EDGES];
        let mut pixels_for_face = vec![0; GLYPH_PIXELS];
        let glyph = font
            .rasterize_at('W', 56., &mut pixels_for_face, &mut edges)
            .unwrap();
        pixels_for_face.truncate(usize::from(glyph.width) * usize::from(glyph.height));
        assert!(pixels_for_face.iter().any(|v| *v != 0));
        widths.push(font.advance_at('W', 56.).unwrap());
        pixels.push(pixels_for_face);
        std::println!(
            "static face weight={weight} input={} decoded={length} peak={peak} W={glyph:?}",
            input.len()
        );
    }
    assert_ne!(widths[0], widths[1]);
    assert_ne!(pixels[0], pixels[1]);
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

#[test]
fn woff1_reconstructs_real_original_font_and_rejects_bad_compression() {
    let sfnt = fixture();
    let count = 7;
    let mut input = vec![0; 44 + count * 20];
    input[..4].copy_from_slice(b"wOFF");
    u32_at(&mut input, 4, 0x10000);
    u16_at(&mut input, 12, count as u16);
    u32_at(&mut input, 16, sfnt.len() as u32);
    let compressed = [
        120, 156, 99, 96, 100, 96, 96, 96, 101, 192, 9, 0, 0, 198, 0, 7,
    ];
    let mut compressed_start = 0;
    for index in 0..count {
        let record = &sfnt[12 + index * 16..28 + index * 16];
        let offset = u32::from_be_bytes(record[8..12].try_into().unwrap()) as usize;
        let original = u32::from_be_bytes(record[12..16].try_into().unwrap()) as usize;
        let data = if &record[..4] == b"maxp" {
            &compressed[..]
        } else {
            &sfnt[offset..offset + original]
        };
        let at = 44 + index * 20;
        input[at..at + 4].copy_from_slice(&record[..4]);
        let start = input.len();
        if &record[..4] == b"maxp" {
            compressed_start = start;
        }
        u32_at(&mut input, at + 4, start as u32);
        u32_at(&mut input, at + 8, data.len() as u32);
        u32_at(&mut input, at + 12, original as u32);
        input.extend_from_slice(data);
        while input.len() % 4 != 0 {
            input.push(0);
        }
    }
    let length = input.len();
    u32_at(&mut input, 8, length as u32);
    let mut output = vec![0; sfnt.len()];
    assert_eq!(container::decode(&input, &mut output), Ok(sfnt.len()));
    let font = Font::parse_web(&output).unwrap();
    assert_eq!(font.advance('A', 20).unwrap(), 22.);
    assert_eq!(font.advance('B', 20).unwrap(), 14.);
    assert_eq!(container::decode(&input, &mut [0; 16]), Err(Error::Storage));
    input[compressed_start + compressed.len() - 1] ^= 1;
    assert_eq!(
        container::decode(&input, &mut output),
        Err(Error::Malformed)
    );
    u32_at(&mut input, 16, FONT_BYTES as u32 + 1);
    assert_eq!(container::decoded_size(&input), Err(Error::FontLimit));
}
