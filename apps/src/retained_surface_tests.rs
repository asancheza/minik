extern crate std;
use super::{surface_row, surface_row_traced};
use crate::ui::{blend, character_coverage, rgb565, text_advance, text_height};
use crate::wm::Rect;
use minik_gui::{Box2, Canvas, Frame, Op, View};
use std::vec::Vec;

const VIEW: View = View {
    width: 96,
    height: 112,
    scale: 1,
    focused: true,
    light: false,
};
const BODY: Box2 = Box2 {
    x: 8,
    y: 40,
    w: 72,
    h: 64,
};
const OVERLAY: Op<'_> = Op::Rect(
    Box2 {
        x: 20,
        y: 50,
        w: 6,
        h: 5,
    },
    0xffffff,
);
const SCREEN: usize = 128;

#[test]
fn trace_counts_actual_clipped_samples_without_changing_pixels_at_either_scale() {
    use crate::paint_trace::{Counts, Trace};
    let destination = Rect { x: -2, y: 3, w: 7, h: 5 };
    for scale in [1, 2] {
        for size in [(7, 5), (3, 2)] {
            for enabled in [false, true] {
                let bytes = source(size);
                let trace = Trace::new(enabled);
                trace.begin();
                let mut samples = 0;
                let mut writes = 0;
                let (result, counts) = trace.submit(|| {
                    for py in 2 * scale..9 * scale {
                        for clip in [-6..-3, -3..0, 0..3, 3..9, 8..8, 6..2] {
                            let mut expected = Vec::new();
                            surface_row(destination, size, &bytes, py / scale, clip.clone(),
                                scale, |x, color| expected.push((x, color)));
                            let mut actual = Vec::new();
                            surface_row_traced(destination, size, &bytes, py / scale, clip.clone(),
                                scale, trace.sampler(), |x, color| {
                                    actual.push((x, color));
                                    writes += (((x + 1) * scale).min(clip.end)
                                        - (x * scale).max(clip.start)) as usize;
                                });
                            samples += actual.len();
                            assert_eq!(actual, expected);
                        }
                    }
                    Ok::<_, ()>(())
                }, || Ok(()));
                assert_eq!(result, Ok(()));
                assert!(samples > 0);
                if scale == 2 {
                    assert!(writes > samples);
                }
                assert_eq!(counts, Counts {
                    surface_samples: if enabled { samples as u64 } else { 0 },
                    ..Counts::default()
                });
            }
        }
    }
}

#[test]
fn traced_sampler_rejects_disjoint_clips_before_reading_any_source() {
    use crate::paint_trace::{Counts, Trace};
    let trace = Trace::new(true);
    trace.begin();
    let (result, counts) = trace.submit(|| {
        for scale in [1, 2] {
            for (y, clip) in [(0, 0..128), (12, 0..128), (5, 0..4), (5, 40..50), (5, 8..8)] {
                surface_row_traced(Rect { x: 8, y: 4, w: 8, h: 8 }, (4, 4), &[],
                    y, clip, scale, trace.sampler(), |_, _| panic!("disjoint source sampled"));
            }
        }
        Ok::<_, ()>(())
    }, || Ok(()));
    assert_eq!(result, Ok(()));
    assert_eq!(counts, Counts::default());
}

fn frame<'a>(buffer: &'a mut [u8], view: View, background: u32, ops: &[Op<'_>]) -> Frame<'a> {
    let mut canvas = Canvas::new(buffer, view, background).unwrap();
    for op in ops {
        canvas.push(*op).unwrap();
    }
    Frame::validate(canvas.finish(), view).unwrap()
}
fn text(value: &str) -> Op<'_> {
    Op::Text {
        x: 8,
        y: 8,
        size: 8,
        color: 0xffffff,
        text: value,
    }
}
fn rect(b: Box2) -> Rect {
    Rect {
        x: i32::from(b.x),
        y: i32::from(b.y),
        w: i32::from(b.w),
        h: i32::from(b.h),
    }
}
fn source(size: (u16, u16)) -> Vec<u8> {
    (0..usize::from(size.0) * usize::from(size.1))
        .flat_map(|i| [0xf800u16, 0x07e0, 0x001f, 0xffe0][i % 4].to_le_bytes())
        .collect()
}

// Compose real production Frame damage, bitmap coverage and surface row sampling
// into a retained test framebuffer; the display ABI and window decoration are not modeled.
fn paint(image: &mut [u32], frame: &Frame<'_>, source: &[u8], scale: i32, clip: Box2) -> usize {
    let stride = SCREEN * scale as usize;
    let left = i32::from(clip.x) * scale;
    let right = i32::from(clip.x + clip.w) * scale;
    let mut surface_pixels = 0;
    for py in i32::from(clip.y) * scale..i32::from(clip.y + clip.h) * scale {
        let line = &mut image[py as usize * stride..(py as usize + 1) * stride];
        line[left as usize..right as usize].fill(frame.background);
        for op in frame.ops() {
            match op.unwrap() {
                Op::Surface(area)
                | Op::ScaledSurface {
                    destination: area, ..
                } => {
                    let size = match op.unwrap() {
                        Op::Surface(_) => (area.w, area.h),
                        Op::ScaledSurface { width, height, .. } => (width, height),
                        _ => unreachable!(),
                    };
                    surface_row(
                        rect(area),
                        size,
                        source,
                        py / scale,
                        left..right,
                        scale,
                        |x, color| {
                            surface_pixels += 1;
                            let start = (x * scale).max(left);
                            let end = ((x + 1) * scale).min(right);
                            line[start as usize..end as usize].fill(color);
                        },
                    );
                }
                Op::Rect(area, color) => {
                    let area = rect(area);
                    if py / scale >= area.y && py / scale < area.y + area.h {
                        let start = (area.x * scale).max(left);
                        let end = ((area.x + area.w) * scale).min(right);
                        if start < end {
                            line[start as usize..end as usize].fill(color);
                        }
                    }
                }
                Op::Text {
                    x,
                    y,
                    color,
                    size,
                    text,
                } => {
                    let height = text_height(u16::from(size));
                    let advance = text_advance(u16::from(size));
                    if py / scale < i32::from(y) || py / scale >= i32::from(y) + height {
                        continue;
                    }
                    for (i, character) in text.chars().enumerate() {
                        let start = (i32::from(x) + i as i32 * advance) * scale;
                        for px in start.max(left)..(start + advance * scale).min(right) {
                            let alpha = character_coverage(
                                character,
                                u16::from(size),
                                scale,
                                &[],
                                (px - start) as usize,
                                (py - i32::from(y) * scale) as usize,
                            );
                            line[px as usize] = blend(line[px as usize], color, alpha);
                        }
                    }
                }
                _ => panic!("unexpected operation in this compositor regression"),
            }
        }
    }
    surface_pixels
}

#[test]
fn retained_surface_partial_repaint_matches_full_for_upload_chrome_and_structural_changes() {
    for scale in [1, 2] {
        let view = View {
            scale: scale as u8,
            ..VIEW
        };
        for scaled in [false, true] {
            let size = if scaled { (3, 2) } else { (BODY.w, BODY.h) };
            let surface = |destination| {
                if scaled {
                    Op::ScaledSurface {
                        destination,
                        width: size.0,
                        height: size.1,
                    }
                } else {
                    Op::Surface(destination)
                }
            };
            let data = source(size);
            let mut changed_data = data.clone();
            changed_data[..2].copy_from_slice(&0xffffu16.to_le_bytes());
            let mut old_bytes = [0; 512];
            let old = frame(
                &mut old_bytes,
                view,
                0x20242c,
                &[surface(BODY), OVERLAY, text("file")],
            );
            old.validate_surface(minik_gui::CAP_SCALED_SURFACE, Some(size))
                .unwrap();
            let mut original = std::vec![0x123456; SCREEN*SCREEN*scale as usize*scale as usize];
            let whole = Box2 {
                x: 0,
                y: 0,
                w: VIEW.width,
                h: VIEW.height,
            };
            paint(&mut original, &old, &data, scale, whole);
            let moved = Box2 {
                x: BODY.x + 3,
                y: BODY.y + 2,
                ..BODY
            };
            let cases = [
                (
                    view,
                    0x20242c,
                    std::vec![surface(BODY), OVERLAY, text("filex")],
                    false,
                ),
                (
                    view,
                    0x20242c,
                    std::vec![surface(BODY), OVERLAY, text("file")],
                    true,
                ),
                (
                    view,
                    0x20242c,
                    std::vec![surface(moved), OVERLAY, text("file")],
                    false,
                ),
                (view, 0x20242c, std::vec![OVERLAY, text("file")], false),
                (
                    view,
                    0x20242c,
                    std::vec![OVERLAY, surface(BODY), text("file")],
                    false,
                ),
                (
                    view,
                    0x102030,
                    std::vec![surface(BODY), OVERLAY, text("file")],
                    false,
                ),
                (
                    View {
                        focused: false,
                        ..view
                    },
                    0x20242c,
                    std::vec![surface(BODY), OVERLAY, text("file")],
                    false,
                ),
                (
                    view,
                    0x20242c,
                    std::vec![
                        surface(BODY),
                        Op::Rect(
                            Box2 {
                                x: 20,
                                y: 50,
                                w: 6,
                                h: 5
                            },
                            0x123456
                        ),
                        text("file")
                    ],
                    false,
                ),
                (
                    View {
                        width: 100,
                        height: 116,
                        ..view
                    },
                    0x20242c,
                    std::vec![surface(BODY), OVERLAY, text("file")],
                    false,
                ),
            ];
            for (index, (current_view, background, ops, uploaded)) in cases.iter().enumerate() {
                let mut current_bytes = [0; 512];
                let current = frame(&mut current_bytes, *current_view, *background, ops);
                current
                    .validate_surface(minik_gui::CAP_SCALED_SURFACE, Some(size))
                    .unwrap();
                let pixels = if *uploaded { &changed_data } else { &data };
                let mut expected = original.clone();
                paint(
                    &mut expected,
                    &current,
                    pixels,
                    scale,
                    Box2 {
                        x: 0,
                        y: 0,
                        w: current_view.width,
                        h: current_view.height,
                    },
                );
                let mut actual = original.clone();
                let damage = current.damage_with_surface_update(Some(&old), *uploaded);
                let mut samples = 0;
                for region in damage.regions() {
                    samples += paint(&mut actual, &current, pixels, scale, *region);
                }
                assert_eq!(
                    actual, expected,
                    "scale={scale}, scaled={scaled}, case={index}"
                );
                if index == 0 {
                    assert_eq!(samples, 0, "chrome key sampled the retained page");
                    assert!(damage.regions().iter().all(|r| r.y + r.h <= BODY.y));
                    assert_ne!(actual, original, "the typed glyph must change real pixels");
                }
                if *uploaded {
                    assert!(samples > 0);
                    assert_ne!(
                        actual, original,
                        "new pixels with identical ops must be painted"
                    );
                }
                if index == 7 {
                    assert_eq!(
                        samples,
                        30 * scale as usize,
                        "an overlapping dirty overlay must replay the retained source in its clip"
                    );
                }
            }
        }
    }
}

#[test]
fn retained_surface_clip_skips_source_reads_and_preserves_original_sampling_at_scale_edges() {
    for destination in [
        Rect {
            x: 3,
            y: 5,
            w: 13,
            h: 9,
        },
        Rect {
            x: -3,
            y: -5,
            w: 13,
            h: 9,
        },
    ] {
        for scale in [1, 2] {
            for (y, clip) in [
                (destination.y - 1, 0..100),
                (destination.y + 9, 0..100),
                (destination.y, 0..destination.x * scale),
                (destination.y, (destination.x + 13) * scale..100),
                (destination.y, 7..7),
            ] {
                surface_row(destination, (3, 2), &[], y, clip, scale, |_, _| {
                    panic!("out-of-clip surface must not read or paint pixels")
                });
            }
            for size in [(3, 2), (13, 9)] {
                let data = source(size);
                for y in destination.y..destination.y + 9 {
                    for (left, right) in [(0, 40), (7, 23), (15, 16), (21, 22)] {
                        let mut actual = [0x123456; 40];
                        surface_row(
                            destination,
                            size,
                            &data,
                            y,
                            left..right,
                            scale,
                            |x, color| {
                                for px in (x * scale).max(left)..((x + 1) * scale).min(right) {
                                    actual[px as usize] = color;
                                }
                            },
                        );
                        for px in 0..40i32 {
                            let x = px / scale;
                            let expected = if (left..right).contains(&px)
                                && (destination.x..destination.x + 13).contains(&x)
                            {
                                let at = minik_gui::surface_sample_offset(
                                    size,
                                    (13, 9),
                                    ((x - destination.x) as u16, (y - destination.y) as u16),
                                )
                                .unwrap();
                                rgb565(u16::from_le_bytes([data[at], data[at + 1]]))
                            } else {
                                0x123456
                            };
                            assert_eq!(
                                actual[px as usize], expected,
                                "scale={scale}, x={px}, y={y}"
                            );
                        }
                    }
                }
            }
        }
    }
}
