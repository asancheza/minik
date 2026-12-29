//! Clipped retained GUI surface sampling; not part of the kernel-shared UI module.
use crate::ui::rgb565;

/// One clipped row with validated view scale and RGB565 surface dimensions.
/// The callback uses logical x; sampling stays relative to the original destination.
pub fn surface_row(
    destination: crate::wm::Rect,
    source: (u16, u16),
    bytes: &[u8],
    y: i32,
    clip: core::ops::Range<i32>,
    scale: i32,
    paint: impl FnMut(i32, u32),
) {
    surface_row_impl::<false>(destination, source, bytes, y, clip, scale, paint);
}
/// Optional diagnostics count decoded RGB565 samples, not replicated physical pixels.
pub fn surface_row_traced(
    destination: crate::wm::Rect,
    source: (u16, u16),
    bytes: &[u8],
    y: i32,
    clip: core::ops::Range<i32>,
    scale: i32,
    trace: Option<&crate::paint_trace::Trace>,
    paint: impl FnMut(i32, u32),
) {
    if let Some(trace) = trace {
        let samples = surface_row_impl::<true>(destination, source, bytes, y, clip, scale, paint);
        trace.surface_samples(samples);
    } else {
        surface_row(destination, source, bytes, y, clip, scale, paint);
    }
}
fn surface_row_impl<const COUNT: bool>(
    destination: crate::wm::Rect,
    source: (u16, u16),
    bytes: &[u8],
    y: i32,
    clip: core::ops::Range<i32>,
    scale: i32,
    mut paint: impl FnMut(i32, u32),
) -> usize {
    let mut samples = 0;
    let r = destination;
    if clip.start >= clip.end || y < r.y || y >= r.y + r.h {
        return samples;
    }
    let left = r.x.max(clip.start.div_euclid(scale));
    let right = (r.x + r.w).min((clip.end + scale - 1).div_euclid(scale));
    if left >= right {
        return samples;
    }
    for x in left..right {
        let at = if (i32::from(source.0), i32::from(source.1)) == (r.w, r.h) {
            ((y - r.y) as usize * usize::from(source.0) + (x - r.x) as usize) * 2
        } else {
            minik_gui::surface_sample_offset(
                source, (r.w as u16, r.h as u16), ((x-r.x) as u16, (y-r.y) as u16),
            ).expect("validated scaled GUI surface pixel")
        };
        let color = rgb565(u16::from_le_bytes([bytes[at], bytes[at + 1]]));
        if COUNT {
            samples += 1;
        }
        paint(x, color);
    }
    samples
}

#[cfg(test)]
#[path = "retained_surface_tests.rs"]
mod tests;
