//! Streaming Matroska: uncompressed BGR24 desktop + optional S16LE PCM.
//! No heap, encoder, synthetic frames, silent padding or fixed-rate timeline.
pub const WIDTH: usize = 160;
pub const HEIGHT: usize = 100;
pub const FRAME_BYTES: usize = WIDTH * HEIGHT * 3;
pub const INTERVAL_MS: u64 = 500;
const BLOCK_OVERHEAD: u64 = 30;

pub trait Sink {
    fn write(&mut self, bytes: &[u8]) -> Result<usize, i64>;
    fn truncate(&mut self, length: u64) -> Result<(), i64>;
    fn finish(&mut self) -> Result<(), i64> {
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Io(i64),
    StorageUnavailable(i64),
    Recovery { write: i64, truncate: i64 },
    Cleanup { discard: i64, finish: i64 },
    Capacity,
    Invalid,
}

struct Header {
    bytes: [u8; 768],
    len: usize,
}
impl Header {
    fn new() -> Self {
        Self {
            bytes: [0; 768],
            len: 0,
        }
    }
    fn raw(&mut self, bytes: &[u8]) {
        let end = self.len + bytes.len();
        self.bytes[self.len..end].copy_from_slice(bytes);
        self.len = end;
    }
    fn id(&mut self, id: u32) {
        let bytes = id.to_be_bytes();
        self.raw(&bytes[(id.leading_zeros() / 8) as usize..]);
    }
    fn element(&mut self, id: u32, bytes: &[u8]) {
        self.id(id);
        self.raw(&size(bytes.len()));
        self.raw(bytes);
    }
    fn number(&mut self, id: u32, value: u64) {
        self.element(id, &value.to_be_bytes());
    }
    fn group(&mut self, id: u32, body: impl FnOnce(&mut Self)) {
        self.id(id);
        let at = self.len;
        self.raw(&[0; 4]);
        body(self);
        self.bytes[at..at + 4].copy_from_slice(&size(self.len - at - 4));
    }
}
fn size(length: usize) -> [u8; 4] {
    assert!(length < 0x0fff_ffff);
    (0x1000_0000 | length as u32).to_be_bytes()
}

pub struct Writer<S> {
    sink: S,
    committed: u64,
    capacity: u64,
    failed: bool,
    sources: u8,
    last: [Option<u64>; 3],
}
impl<S: Sink> Writer<S> {
    pub fn new(sink: S, capacity: u64, sources: u8) -> Result<Self, Error> {
        if sources > 3 {
            return Err(Error::Invalid);
        }
        let mut h = Header::new();
        h.group(0x1a45dfa3, |h| {
            h.number(0x4286, 1);
            h.number(0x42f7, 1);
            h.number(0x42f2, 4);
            h.number(0x42f3, 8);
            h.element(0x4282, b"matroska");
            h.number(0x4287, 4);
            h.number(0x4285, 2);
        });
        h.raw(&[
            0x18, 0x53, 0x80, 0x67, 0x01, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        ]);
        h.group(0x1549a966, |h| {
            h.number(0x2ad7b1, 1_000_000);
            h.element(0x4d80, b"Minik Recorder");
            h.element(0x5741, b"Minik Recorder");
        });
        h.group(0x1654ae6b, |h| {
            h.group(0xae, |h| {
                h.number(0xd7, 1);
                h.number(0x73c5, 1);
                h.number(0x83, 1);
                h.element(0x86, b"V_MS/VFW/FOURCC");
                let mut bitmap = [0u8; 40];
                bitmap[..4].copy_from_slice(&40u32.to_le_bytes());
                bitmap[4..8].copy_from_slice(&(WIDTH as i32).to_le_bytes());
                bitmap[8..12].copy_from_slice(&(-(HEIGHT as i32)).to_le_bytes());
                bitmap[12..14].copy_from_slice(&1u16.to_le_bytes());
                bitmap[14..16].copy_from_slice(&24u16.to_le_bytes());
                bitmap[20..24].copy_from_slice(&(FRAME_BYTES as u32).to_le_bytes());
                h.element(0x63a2, &bitmap);
                h.group(0xe0, |h| {
                    h.number(0xb0, WIDTH as u64);
                    h.number(0xba, HEIGHT as u64);
                });
            });
            for source in 0..2 {
                if sources & (1 << source) == 0 {
                    continue;
                }
                h.group(0xae, |h| {
                    h.number(0xd7, 2 + source);
                    h.number(0x73c5, 2 + source);
                    h.number(0x83, 2);
                    h.element(
                        0x536e,
                        if source == 0 {
                            b"Internal PCM"
                        } else {
                            b"Microphone"
                        },
                    );
                    h.element(0x86, b"A_PCM/INT/LIT");
                    h.group(0xe1, |h| {
                        h.element(0xb5, &48000f64.to_be_bytes());
                        h.number(0x9f, 2);
                        h.number(0x6264, 16);
                    });
                });
            }
        });
        if capacity < h.len as u64 + BLOCK_OVERHEAD + FRAME_BYTES as u64 {
            return Err(Error::Capacity);
        }
        let mut writer = Self {
            sink,
            committed: 0,
            capacity,
            failed: false,
            sources,
            last: [None; 3],
        };
        writer.unit(&h.bytes[..h.len], &[])?;
        Ok(writer)
    }
    fn unit(&mut self, prefix: &[u8], payload: &[u8]) -> Result<(), Error> {
        if self.failed {
            return Err(Error::Invalid);
        }
        let next = self
            .committed
            .checked_add((prefix.len() + payload.len()) as u64)
            .ok_or(Error::Capacity)?;
        if next > self.capacity {
            return Err(Error::Capacity);
        }
        let result = (|| {
            for mut bytes in [prefix, payload] {
                while !bytes.is_empty() {
                    let chunk = &bytes[..bytes.len().min(4096)];
                    let count = self.sink.write(chunk)?;
                    if count == 0 || count > chunk.len() {
                        return Err(-5);
                    }
                    bytes = &bytes[count..];
                }
            }
            Ok(())
        })();
        if let Err(write) = result {
            self.failed = true;
            return Err(match self.sink.truncate(self.committed) {
                Ok(()) => Error::Io(write),
                Err(truncate) => Error::Recovery { write, truncate },
            });
        }
        self.committed = next;
        Ok(())
    }
    pub fn block(&mut self, track: usize, timestamp_ms: u64, data: &[u8]) -> Result<(), Error> {
        if !(1..=3).contains(&track)
            || (track == 1 && data.len() != FRAME_BYTES)
            || (track >= 2
                && (self.sources & (1 << (track - 2)) == 0
                    || data.is_empty()
                    || data.len() > 4096
                    || data.len() % 4 != 0))
            || self.last[track - 1].is_some_and(|last| timestamp_ms < last)
        {
            return Err(Error::Invalid);
        }
        let mut prefix = Header::new();
        prefix.id(0x1f43b675);
        // Timestamp (ID + size + 8) and SimpleBlock (ID + size + 4 + payload).
        prefix.raw(&size(13 + 9 + data.len()));
        prefix.number(0xe7, timestamp_ms);
        prefix.id(0xa3);
        prefix.raw(&size(4 + data.len()));
        prefix.raw(&[0x80 | track as u8, 0, 0, 0x80]);
        self.unit(&prefix.bytes[..prefix.len], data)?;
        self.last[track - 1] = Some(timestamp_ms);
        Ok(())
    }
    pub fn bytes(&self) -> u64 {
        self.committed
    }
    pub fn finish(mut self) -> Result<u64, Error> {
        self.sink.finish().map_err(Error::Io)?;
        Ok(self.committed)
    }
    pub fn discard(mut self) -> Result<(), Error> {
        let discard = self.sink.truncate(0);
        let finish = self.sink.finish();
        match (discard, finish) {
            (Err(discard), Err(finish)) => Err(Error::Cleanup { discard, finish }),
            (Err(error), _) | (_, Err(error)) => Err(Error::Io(error)),
            _ => Ok(()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timeline {
    epoch: u64,
    segment: u64,
    pause: Option<u64>,
    removed: u64,
}
impl Timeline {
    pub fn new(now: u64) -> Self {
        Self {
            epoch: now,
            segment: now,
            pause: None,
            removed: 0,
        }
    }
    pub fn elapsed(&self, now: u64) -> u64 {
        self.pause
            .unwrap_or(now)
            .saturating_sub(self.epoch)
            .saturating_sub(self.removed)
    }
    pub fn pause(&mut self, now: u64) {
        if self.pause.is_none() {
            self.pause = Some(now);
        }
    }
    pub fn resume(&mut self, now: u64) {
        if let Some(start) = self.pause.take() {
            self.removed += now.saturating_sub(start);
            self.segment = now;
        }
    }
    pub fn paused(&self) -> bool {
        self.pause.is_some()
    }
    pub fn audio(&self, timestamp: u64, frames: usize) -> Option<(usize, u64)> {
        let skip = self
            .segment
            .saturating_sub(timestamp)
            .saturating_mul(48)
            .min(frames as u64) as usize;
        (skip < frames && !self.paused()).then(|| (skip, self.elapsed(timestamp.max(self.segment))))
    }
}

/// Update only the sampled coordinates touched by a successfully submitted span.
/// Top-down BGR matches the negative BITMAPINFOHEADER height.
pub fn sample_span(
    frame: &mut [u8],
    width: usize,
    height: usize,
    x: usize,
    y: usize,
    pixels: &[u32],
) {
    if frame.len() != FRAME_BYTES || width == 0 || height == 0 || y >= height {
        return;
    }
    for row in 0..HEIGHT {
        if row * height / HEIGHT != y {
            continue;
        }
        for column in 0..WIDTH {
            let source = column * width / WIDTH;
            if source >= x && source - x < pixels.len() {
                let rgb = pixels[source - x];
                let at = (row * WIDTH + column) * 3;
                frame[at..at + 3].copy_from_slice(&[
                    rgb as u8,
                    (rgb >> 8) as u8,
                    (rgb >> 16) as u8,
                ]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::{vec, vec::Vec};
    #[derive(Default)]
    struct Memory {
        bytes: Vec<u8>,
        fail: Option<usize>,
        rollback_error: bool,
    }
    impl Sink for Memory {
        fn write(&mut self, bytes: &[u8]) -> Result<usize, i64> {
            let n = bytes.len().min(37).min(
                self.fail
                    .unwrap_or(usize::MAX)
                    .saturating_sub(self.bytes.len()),
            );
            if n == 0 {
                return Err(-28);
            }
            self.bytes.extend_from_slice(&bytes[..n]);
            Ok(n)
        }
        fn truncate(&mut self, n: u64) -> Result<(), i64> {
            if self.rollback_error {
                return Err(-30);
            }
            self.bytes.truncate(n as usize);
            Ok(())
        }
    }
    #[test]
    fn short_writes_capacity_and_failed_block_reclaim() {
        let mut w = Writer::new(Memory::default(), 100_000, 1).unwrap();
        let before = w.bytes();
        w.sink.fail = Some(before as usize + 55);
        assert_eq!(w.block(2, 1, &[1; 100]), Err(Error::Io(-28)));
        assert_eq!(w.sink.bytes.len(), before as usize);
        assert_eq!(w.block(2, 2, &[1; 4]), Err(Error::Invalid));
        let header = Writer::new(Memory::default(), 100_000, 0).unwrap().bytes();
        let minimum = header + BLOCK_OVERHEAD + FRAME_BYTES as u64;
        assert_eq!(
            Writer::new(Memory::default(), minimum - 1, 0).err(),
            Some(Error::Capacity)
        );
        let mut w = Writer::new(Memory::default(), minimum, 0).unwrap();
        w.block(1, 0, &vec![0; FRAME_BYTES]).unwrap();
        assert_eq!(w.bytes(), minimum);
        assert_eq!(w.block(1, 1, &vec![0; FRAME_BYTES]), Err(Error::Capacity));
    }
    #[test]
    fn error_is_not_hidden_if_reclaim_fails() {
        let mut w = Writer::new(Memory::default(), 100_000, 1).unwrap();
        w.sink.fail = Some(w.bytes() as usize + 10);
        w.sink.rollback_error = true;
        assert_eq!(
            w.block(2, 0, &[1; 20]),
            Err(Error::Recovery {
                write: -28,
                truncate: -30
            })
        );
    }
    #[test]
    fn timestamped_tracks_pause_and_invalid_shapes() {
        let mut t = Timeline::new(100);
        assert_eq!(t.elapsed(110), 10);
        t.pause(200);
        t.pause(300);
        assert_eq!(t.elapsed(1000), 100);
        t.resume(1200);
        assert_eq!(t.elapsed(1250), 150);
        assert_eq!(t.audio(1190, 960), Some((480, 100)));
        assert_eq!(t.audio(1180, 960), None);
        let mut w = Writer::new(Memory::default(), 100_000, 1).unwrap();
        w.block(2, t.elapsed(1250), &[1, 0, 2, 0]).unwrap();
        assert_eq!(w.block(2, 149, &[0; 4]), Err(Error::Invalid));
        assert_eq!(w.block(0, 0, &[]), Err(Error::Invalid));
        assert_eq!(w.block(1, 0, &[]), Err(Error::Invalid));
        assert_eq!(w.block(2, 151, &[1; 3]), Err(Error::Invalid));
    }
    #[test]
    fn actual_submitted_pixels_partial_damage_and_top_down() {
        let mut frame = vec![0; FRAME_BYTES];
        sample_span(
            &mut frame,
            WIDTH * 2,
            HEIGHT * 2,
            0,
            0,
            &[0x123456, 0, 0xabcdef],
        );
        let at = 0;
        assert_eq!(&frame[at..at + 6], &[0x56, 0x34, 0x12, 0xef, 0xcd, 0xab]);
        sample_span(&mut frame, WIDTH * 2, HEIGHT * 2, 2, 0, &[0x010203]);
        assert_eq!(&frame[at..at + 6], &[0x56, 0x34, 0x12, 3, 2, 1]);
        assert_eq!(frame[(HEIGHT - 1) * WIDTH * 3], 0);
    }
}
