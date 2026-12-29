//! Opt-in, display-owner-only PCM capture. No device addresses cross this ABI.
pub const AUDIO_CAPTURE_OPEN: u64 = 309;
pub const AUDIO_CAPTURE_READ: u64 = 310;
pub const AUDIO_CAPTURE_CLOSE: u64 = 311;
pub const CAPTURE_INTERNAL: u64 = 1;
pub const CAPTURE_MICROPHONE: u64 = 2;
pub const CAPTURE_BOTH: u64 = 3;
pub const CAPTURE_SAMPLES: usize = 2048;

#[derive(Clone, Copy)]
#[repr(C)]
pub struct AudioPacket {
    pub source: u64,
    /// Monotonic milliseconds of the first stereo frame, before codec gain.
    pub timestamp_ms: u64,
    pub frames: u64,
    /// Cumulative lost stereo frames since capture open.
    pub dropped_frames: u64,
    /// Hardware capture stalled; duration of missing input is not fabricated.
    pub overruns: u64,
    pub samples: [i16; CAPTURE_SAMPLES],
}
impl AudioPacket {
    pub const EMPTY: Self = Self {
        source: 0,
        timestamp_ms: 0,
        frames: 0,
        dropped_frames: 0,
        overruns: 0,
        samples: [0; CAPTURE_SAMPLES],
    };
}

/// Fixed ring; full capture drops new data, never blocks the playback owner.
pub struct CaptureRing {
    packets: [AudioPacket; 16],
    head: usize,
    len: usize,
    dropped: u64,
    pub owner: u64,
    pub overruns: u64,
}
impl CaptureRing {
    pub const EMPTY: Self = Self {
        packets: [AudioPacket::EMPTY; 16],
        head: 0,
        len: 0,
        dropped: 0,
        owner: 0,
        overruns: 0,
    };
    pub fn clear(&mut self, owner: u64) {
        for packet in &mut self.packets {
            *packet = AudioPacket::EMPTY;
        }
        self.head = 0;
        self.len = 0;
        self.dropped = 0;
        self.owner = owner;
        self.overruns = 0;
    }
    pub fn push(&mut self, source: u64, timestamp_ms: u64, bytes: &[u8]) {
        if self.owner == 0 || bytes.is_empty() || bytes.len() % 4 != 0 {
            return;
        }
        for (index, chunk) in bytes.chunks(CAPTURE_SAMPLES * 2).enumerate() {
            if self.len == self.packets.len() {
                self.dropped += (chunk.len() / 4) as u64;
                continue;
            }
            let packet = &mut self.packets[(self.head + self.len) % self.packets.len()];
            packet.source = source;
            packet.timestamp_ms = timestamp_ms + index as u64 * 1024 * 1000 / 48000;
            packet.frames = (chunk.len() / 4) as u64;
            for (sample, bytes) in packet.samples.iter_mut().zip(chunk.chunks_exact(2)) {
                *sample = i16::from_le_bytes([bytes[0], bytes[1]]);
            }
            self.len += 1;
        }
    }
    pub fn pop(&mut self) -> AudioPacket {
        let mut packet = AudioPacket::EMPTY;
        if self.len != 0 {
            packet = self.packets[self.head];
            self.packets[self.head] = AudioPacket::EMPTY;
            self.head = (self.head + 1) % self.packets.len();
            self.len -= 1;
        }
        packet.dropped_frames = self.dropped;
        packet.overruns = self.overruns;
        packet
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opt_in_overrun_order_and_reclaim() {
        let mut ring = CaptureRing::EMPTY;
        ring.push(CAPTURE_INTERNAL, 10, &[1, 0, 2, 0]);
        assert_eq!(ring.pop().frames, 0);
        ring.clear(7);
        for time in 0..18 {
            ring.push(CAPTURE_INTERNAL, time, &[1, 0, 2, 0]);
        }
        for time in 0..16 {
            let p = ring.pop();
            assert_eq!(p.timestamp_ms, time);
            assert_eq!(&p.samples[..2], &[1, 2]);
            assert_eq!(p.dropped_frames, 2);
        }
        ring.clear(0);
        assert_eq!(ring.pop().frames, 0);
        assert_eq!(ring.pop().dropped_frames, 0);
        assert!(ring
            .packets
            .iter()
            .all(|p| p.samples.iter().all(|s| *s == 0)));
    }
}
