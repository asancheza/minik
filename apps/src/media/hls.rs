//! HLS VOD subset: clear MPEG-TS/MPEG-1 video, independent segments.
//! Fetching is explicit: call `next_segment` from a network owner, never a WM tick.
use super::{Error, Player, INPUT_LIMIT};

pub const PLAYLIST_LIMIT: usize = 8192;
pub const VARIANT_LIMIT: usize = 4;
pub const SEGMENT_LIMIT: usize = 32;
#[derive(Clone, Copy, Default, Debug)]
pub struct Variant<'a> {
    pub bandwidth: u64,
    pub uri: &'a str,
}
#[derive(Clone, Copy, Default, Debug)]
pub struct Segment<'a> {
    pub duration_ms: u64,
    pub uri: &'a str,
}
pub struct Master<'a> {
    pub variants: [Variant<'a>; VARIANT_LIMIT],
    pub count: usize,
}
pub struct Playlist<'a> {
    pub segments: [Segment<'a>; SEGMENT_LIMIT],
    pub count: usize,
    pub sequence: u64,
}

fn lines(input: &str) -> Result<impl Iterator<Item = &str>, Error> {
    if input.len() > PLAYLIST_LIMIT
        || !input.starts_with("#EXTM3U\n") && !input.starts_with("#EXTM3U\r\n")
    {
        return Err(Error::Format);
    }
    if input
        .bytes()
        .any(|b| b < 32 && b != b'\r' && b != b'\n' || b == 127)
    {
        return Err(Error::Format);
    }
    Ok(input
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .skip(1))
}
pub fn uri(input: &str) -> Result<&str, Error> {
    if input.is_empty()
        || input.len() > 768
        || input.bytes().any(|b| !(33..=126).contains(&b))
        || input.starts_with("//")
        || input.contains('#')
        || input.contains('\\')
        || input.contains(':') && !input.starts_with("https://")
    {
        return Err(Error::Format);
    }
    Ok(input)
}
fn number(input: &str) -> Result<u64, Error> {
    if input.is_empty() || !input.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Error::Format);
    }
    input.parse().map_err(|_| Error::Limit)
}
impl<'a> Master<'a> {
    pub fn parse(input: &'a str) -> Result<Self, Error> {
        let mut master = Self {
            variants: [Variant::default(); VARIANT_LIMIT],
            count: 0,
        };
        let mut pending = None;
        let mut independent = false;
        for line in lines(input)? {
            if line == "#EXT-X-INDEPENDENT-SEGMENTS" {
                independent = true;
            } else if let Some(attributes) = line.strip_prefix("#EXT-X-STREAM-INF:") {
                if pending.is_some() {
                    return Err(Error::Format);
                }
                let bandwidth = attributes
                    .split(',')
                    .find_map(|p| p.strip_prefix("BANDWIDTH="))
                    .ok_or(Error::Format)?;
                let bandwidth = number(bandwidth)?;
                if bandwidth == 0 || bandwidth > 20_000_000 {
                    return Err(Error::Limit);
                }
                if attributes.contains("CODECS=") {
                    return Err(Error::Format);
                }
                pending = Some(bandwidth);
            } else if !line.starts_with('#') {
                if master.count == VARIANT_LIMIT {
                    return Err(Error::Limit);
                }
                master.variants[master.count] = Variant {
                    bandwidth: pending.take().ok_or(Error::Format)?,
                    uri: uri(line)?,
                };
                master.count += 1;
            } else if line.starts_with("#EXT-X-") && !line.starts_with("#EXT-X-VERSION:") {
                return Err(Error::Format);
            }
        }
        if master.count == 0 || pending.is_some() || !independent {
            return Err(Error::Format);
        }
        master.variants[..master.count].sort_unstable_by_key(|v| v.bandwidth);
        Ok(master)
    }
}
impl<'a> Playlist<'a> {
    pub fn parse(input: &'a str) -> Result<Self, Error> {
        let mut playlist = Self {
            segments: [Segment::default(); SEGMENT_LIMIT],
            count: 0,
            sequence: 0,
        };
        let (mut pending, mut target, mut ended, mut vod) = (None, None, false, false);
        for line in lines(input)? {
            if ended {
                return Err(Error::Format);
            }
            if let Some(value) = line.strip_prefix("#EXTINF:") {
                if pending.is_some() {
                    return Err(Error::Format);
                }
                let seconds = value.split(',').next().ok_or(Error::Format)?;
                let (whole, fraction) = seconds.split_once('.').unwrap_or((seconds, ""));
                if fraction.len() > 3 || !fraction.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(Error::Format);
                }
                let mut ms = number(whole)?.checked_mul(1000).ok_or(Error::Limit)?;
                if !fraction.is_empty() {
                    ms += number(fraction)? * 10u64.pow((3 - fraction.len()) as u32);
                }
                if ms == 0 || ms > 10_000 {
                    return Err(Error::Limit);
                }
                pending = Some(ms);
            } else if let Some(value) = line.strip_prefix("#EXT-X-TARGETDURATION:") {
                if target.is_some() {
                    return Err(Error::Format);
                }
                target = Some(number(value)?.checked_mul(1000).ok_or(Error::Limit)?);
            } else if let Some(value) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
                playlist.sequence = number(value)?;
            } else if line == "#EXT-X-PLAYLIST-TYPE:VOD" {
                vod = true;
            } else if line == "#EXT-X-ENDLIST" {
                ended = true;
            } else if !line.starts_with('#') {
                if playlist.count == SEGMENT_LIMIT {
                    return Err(Error::Limit);
                }
                playlist.segments[playlist.count] = Segment {
                    duration_ms: pending.take().ok_or(Error::Format)?,
                    uri: uri(line)?,
                };
                playlist.count += 1;
            } else if line.starts_with("#EXT-X-")
                && line != "#EXT-X-INDEPENDENT-SEGMENTS"
                && !line.starts_with("#EXT-X-VERSION:")
            {
                return Err(Error::Format);
            }
        }
        let target = target.ok_or(Error::Format)?;
        if !vod
            || !ended
            || pending.is_some()
            || playlist.count == 0
            || target == 0
            || target > 10_000
            || playlist.segments[..playlist.count]
                .iter()
                .any(|s| s.duration_ms > target)
        {
            return Err(Error::Format);
        }
        Ok(playlist)
    }
}
#[derive(Clone, Copy, Debug, Default)]
pub struct AdaptiveStats {
    pub downloaded_bytes: u64,
    pub download_ms: u64,
    pub bandwidth_bps: u64,
    pub switches: u64,
    pub buffer_budget_overruns: u64,
    pub variant: usize,
    pub segments: u64,
}
pub struct Adaptive {
    bandwidths: [u64; VARIANT_LIMIT],
    count: usize,
    stats: AdaptiveStats,
    next: usize,
    sequence: Option<u64>,
    durations: [u64; SEGMENT_LIMIT],
    segment_count: usize,
}
impl Adaptive {
    pub fn new(master: &Master<'_>) -> Self {
        let mut bandwidths = [0; VARIANT_LIMIT];
        for (out, variant) in bandwidths.iter_mut().zip(&master.variants[..master.count]) {
            *out = variant.bandwidth;
        }
        Self {
            bandwidths,
            count: master.count,
            stats: AdaptiveStats::default(),
            next: 0,
            sequence: None,
            durations: [0; SEGMENT_LIMIT],
            segment_count: 0,
        }
    }
    pub fn stats(&self) -> AdaptiveStats {
        self.stats
    }
    pub fn last_duration_ms(&self) -> u64 {
        if self.next == 0 {
            0
        } else {
            self.durations[self.next - 1]
        }
    }
    /// Uses measured throughput with 25% headroom; low buffer forces lowest quality.
    pub fn choose(&mut self, buffer_ms: u64) -> usize {
        let budget = self.stats.bandwidth_bps.saturating_mul(3) / 4;
        let mut next = 0;
        if buffer_ms >= 1000 {
            for i in 0..self.count {
                if self.bandwidths[i] <= budget {
                    next = i;
                }
            }
        }
        if next != self.stats.variant {
            self.stats.switches += 1;
        }
        self.stats.variant = next;
        next
    }
    /// Only accepts a measurement after the actual downloaded segment decoded.
    pub fn downloaded(
        &mut self,
        bytes: &[u8],
        elapsed_ms: u64,
        buffer_ms: u64,
    ) -> Result<Player, Error> {
        if bytes.len() > INPUT_LIMIT || elapsed_ms == 0 {
            return Err(Error::Limit);
        }
        if bytes.first() != Some(&0x47) {
            return Err(Error::Format);
        }
        let mut player = Player::open_bytes(bytes)?;
        player.seek_ms(0, 0)?;
        let sample = (bytes.len() as u64).saturating_mul(8000) / elapsed_ms;
        self.stats.bandwidth_bps = if self.stats.segments == 0 {
            sample
        } else {
            self.stats.bandwidth_bps.saturating_mul(3) / 4 + sample / 4
        };
        self.stats.downloaded_bytes += bytes.len() as u64;
        self.stats.download_ms += elapsed_ms;
        self.stats.segments += 1;
        if self.stats.segments > 1 && elapsed_ms > buffer_ms {
            self.stats.buffer_budget_overruns += 1;
        }
        Ok(player)
    }
    /// Fetches an actual playlist and segment at the chosen quality, then decodes it.
    /// Renditions must have identical sequence, count and declared segment durations.
    pub fn next_segment(
        &mut self,
        master: &Master<'_>,
        base: &str,
        transport: &mut impl Transport,
        playlist_buffer: &mut [u8],
        segment_buffer: &mut [u8],
        buffer_ms: u64,
    ) -> Result<Option<Player>, Error> {
        if master.count != self.count
            || playlist_buffer.len() > PLAYLIST_LIMIT
            || segment_buffer.len() > INPUT_LIMIT
        {
            return Err(Error::Limit);
        }
        let variant = self.choose(buffer_ms);
        let mut playlist_url = Address::default();
        transport.resolve(base, master.variants[variant].uri, &mut playlist_url)?;
        let playlist_download = transport.fetch(playlist_url.text(), playlist_buffer)?;
        if let Some(url) = &playlist_download.final_url {
            playlist_url.set(url.text())?;
        }
        let text = core::str::from_utf8(
            playlist_buffer
                .get(..playlist_download.bytes)
                .ok_or(Error::Limit)?,
        )
        .map_err(|_| Error::Format)?;
        let playlist = Playlist::parse(text)?;
        if let Some(sequence) = self.sequence {
            if sequence != playlist.sequence
                || playlist.count != self.segment_count
                || playlist.segments[..playlist.count]
                    .iter()
                    .zip(self.durations)
                    .any(|(s, d)| s.duration_ms != d)
            {
                return Err(Error::Format);
            }
        } else {
            self.sequence = Some(playlist.sequence);
            self.segment_count = playlist.count;
            for (dest, segment) in self
                .durations
                .iter_mut()
                .zip(&playlist.segments[..playlist.count])
            {
                *dest = segment.duration_ms;
            }
        }
        if self.next == playlist.count {
            return Ok(None);
        }
        let mut segment_url = Address::default();
        transport.resolve(
            playlist_url.text(),
            playlist.segments[self.next].uri,
            &mut segment_url,
        )?;
        let downloaded = transport.fetch(segment_url.text(), segment_buffer)?;
        let bytes = segment_buffer.get(..downloaded.bytes).ok_or(Error::Limit)?;
        let player = self.downloaded(bytes, downloaded.elapsed_ms, buffer_ms)?;
        let duration = playlist.segments[self.next].duration_ms;
        let actual_rate = (downloaded.bytes as u64)
            .saturating_mul(8000)
            .div_ceil(duration);
        self.bandwidths[variant] = self.bandwidths[variant].max(actual_rate);
        self.next += 1;
        Ok(Some(player))
    }
}

pub struct Address {
    bytes: [u8; 1100],
    length: usize,
}
impl Default for Address {
    fn default() -> Self {
        Self {
            bytes: [0; 1100],
            length: 0,
        }
    }
}
impl Address {
    pub fn set(&mut self, value: &str) -> Result<(), Error> {
        if !value.starts_with("https://")
            || value.len() > self.bytes.len()
            || value.bytes().any(|b| !(33..=126).contains(&b))
        {
            return Err(Error::Format);
        }
        self.bytes[..value.len()].copy_from_slice(value.as_bytes());
        self.length = value.len();
        Ok(())
    }
    pub fn text(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.length]).unwrap()
    }
}
pub struct Download {
    pub bytes: usize,
    pub elapsed_ms: u64,
    pub final_url: Option<Address>,
}
pub trait Transport {
    fn resolve(&mut self, base: &str, reference: &str, output: &mut Address) -> Result<(), Error>;
    fn fetch(&mut self, url: &str, output: &mut [u8]) -> Result<Download, Error>;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strict_playlists() {
        let master = Master::parse("#EXTM3U\n#EXT-X-INDEPENDENT-SEGMENTS\n#EXT-X-STREAM-INF:BANDWIDTH=200000\nlow.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=800000\nhigh.m3u8\n").unwrap();
        assert_eq!(master.count, 2);
        let playlist = Playlist::parse("#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXTINF:1.250,\na.ts\n#EXT-X-ENDLIST\n").unwrap();
        assert_eq!(playlist.segments[0].duration_ms, 1250);
        for extra in [
            "#EXT-X-KEY:METHOD=AES-128,URI=k\n",
            "#EXT-X-MAP:URI=x\n",
            "#EXT-X-BYTERANGE:4\n",
        ] {
            extern crate std;
            assert!(Playlist::parse(&std::format!("#EXTM3U\n{extra}#EXT-X-TARGETDURATION:2\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXTINF:1,\na.ts\n#EXT-X-ENDLIST\n")).is_err());
        }
        assert!(uri("file:///secret").is_err());
        assert!(uri("http://host/a.ts").is_err());
        assert!(uri("//other/a.ts").is_err());
    }
}
