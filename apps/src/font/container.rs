//! Bounded TrueType/WOFF1/WOFF2 reconstruction into caller-owned SFNT storage.
use super::{Error, FONT_BYTES};
unsafe extern "C" {
    fn minik_font_inflate(input: *const u8, length: usize, output: *mut u8, capacity: usize)
        -> i32;
    #[cfg(any(not(target_os = "none"), feature = "web-fonts"))]
    fn minik_font_woff2(
        input: *const u8,
        length: usize,
        output: *mut u8,
        capacity: usize,
        scratch: *mut u8,
        scratch_size: usize,
        dictionary: *const u8,
        dictionary_size: usize,
        written: *mut usize,
        peak: *mut usize,
    ) -> i32;
}
pub const WOFF2_SCRATCH: usize = 2 * 1024 * 1024;
pub const DICTIONARY_BYTES: usize = 122784;
fn u16be(bytes: &[u8], at: usize) -> Result<u16, Error> {
    Ok(u16::from_be_bytes(
        bytes
            .get(at..at + 2)
            .ok_or(Error::Malformed)?
            .try_into()
            .map_err(|_| Error::Malformed)?,
    ))
}
fn u32be(bytes: &[u8], at: usize) -> Result<u32, Error> {
    Ok(u32::from_be_bytes(
        bytes
            .get(at..at + 4)
            .ok_or(Error::Malformed)?
            .try_into()
            .map_err(|_| Error::Malformed)?,
    ))
}
pub fn decoded_size(input: &[u8]) -> Result<usize, Error> {
    let size = match input.get(..4) {
        Some(b"wOFF" | b"wOF2") => {
            if input.get(4..8) != Some(&b"\0\x01\0\0"[..]) {
                return Err(Error::Format);
            }
            if u32be(input, 8)? as usize != input.len() || u16be(input, 14)? != 0 {
                return Err(Error::Malformed);
            }
            let count = u16be(input, 12)?;
            if count == 0 || count > 64 {
                return Err(Error::FontLimit);
            }
            u32be(input, 16)? as usize
        }
        Some(b"\0\x01\0\0" | b"true") => input.len(),
        _ => return Err(Error::Format),
    };
    if size == 0 || size > FONT_BYTES || input.len() > FONT_BYTES {
        return Err(Error::FontLimit);
    }
    Ok(size)
}
pub fn decode(input: &[u8], output: &mut [u8]) -> Result<usize, Error> {
    decode_with_scratch(input, output, &mut []).map(|(length, _)| length)
}
pub fn decode_with_scratch(
    input: &[u8],
    output: &mut [u8],
    scratch: &mut [u8],
) -> Result<(usize, usize), Error> {
    decode_with_dictionary(input, output, scratch, &[])
}
pub fn decode_with_dictionary(
    input: &[u8],
    output: &mut [u8],
    scratch: &mut [u8],
    dictionary: &[u8],
) -> Result<(usize, usize), Error> {
    #[cfg(all(target_os = "none", not(feature = "web-fonts")))]
    let _ = (scratch, dictionary);
    let size = decoded_size(input)?;
    if output.len() < size {
        return Err(Error::Storage);
    }
    if input.starts_with(b"wOF2") {
        #[cfg(all(target_os = "none", not(feature = "web-fonts")))]
        return Err(Error::Disabled);
        #[cfg(any(not(target_os = "none"), feature = "web-fonts"))]
        {
            if scratch.is_empty() || scratch.len() > WOFF2_SCRATCH {
                return Err(Error::Storage);
            }
            let mut written = 0;
            let mut peak = 0;
            let status = unsafe {
                minik_font_woff2(
                    input.as_ptr(),
                    input.len(),
                    output.as_mut_ptr(),
                    output.len(),
                    scratch.as_mut_ptr(),
                    scratch.len(),
                    dictionary.as_ptr(),
                    dictionary.len(),
                    &mut written,
                    &mut peak,
                )
            };
            return match status {
                0 if written <= output.len() => Ok((written, peak)),
                -2 => Err(Error::Storage),
                -3 => Err(Error::Dictionary),
                -4 => Err(Error::DecoderLimit),
                _ => Err(Error::Malformed),
            };
        }
    }
    if !input.starts_with(b"wOFF") {
        output[..size].copy_from_slice(input);
        return Ok((size, 0));
    }
    let count = usize::from(u16be(input, 12)?);
    if count == 0 || count > 64 {
        return Err(Error::FontLimit);
    }
    let directory = input.get(44..44 + count * 20).ok_or(Error::Malformed)?;
    let mut at = 12 + count * 16;
    if at > size {
        return Err(Error::Malformed);
    }
    output[..size].fill(0);
    output[..4].copy_from_slice(&input[4..8]);
    output[4..6].copy_from_slice(&(count as u16).to_be_bytes());
    let power = 1usize << (usize::BITS - count.leading_zeros() - 1);
    output[6..8].copy_from_slice(&((power * 16) as u16).to_be_bytes());
    output[8..10].copy_from_slice(&(power.trailing_zeros() as u16).to_be_bytes());
    output[10..12].copy_from_slice(&((count * 16 - power * 16) as u16).to_be_bytes());
    for (index, table) in directory.chunks_exact(20).enumerate() {
        let offset = u32be(table, 4)? as usize;
        let compressed = u32be(table, 8)? as usize;
        let original = u32be(table, 12)? as usize;
        if compressed > original
            || offset < 44 + count * 20
            || offset % 4 != 0
            || index != 0 && directory[(index - 1) * 20..(index - 1) * 20 + 4] >= table[..4]
        {
            return Err(Error::Malformed);
        }
        let data = input
            .get(offset..offset.checked_add(compressed).ok_or(Error::Malformed)?)
            .ok_or(Error::Malformed)?;
        let end = at.checked_add(original).ok_or(Error::Malformed)?;
        if end > size {
            return Err(Error::Malformed);
        }
        for other in directory[..index * 20].chunks_exact(20) {
            let begin = u32be(other, 4)? as usize;
            let length = u32be(other, 8)? as usize;
            if compressed != 0
                && length != 0
                && offset < begin + length
                && begin < offset + compressed
            {
                return Err(Error::Malformed);
            }
        }
        if compressed == original {
            output[at..end].copy_from_slice(data);
        } else {
            let decoded = unsafe {
                minik_font_inflate(
                    data.as_ptr(),
                    data.len(),
                    output[at..end].as_mut_ptr(),
                    original,
                )
            };
            if decoded < 0 || decoded as usize != original || data.len() < 6 {
                return Err(Error::Malformed);
            }
            let mut a = 1u32;
            let mut b = 0u32;
            for byte in &output[at..end] {
                a = (a + u32::from(*byte)) % 65521;
                b = (b + a) % 65521;
            }
            if (b << 16 | a) != u32be(data, data.len() - 4)? {
                return Err(Error::Malformed);
            }
        }
        let record = 12 + index * 16;
        output[record..record + 4].copy_from_slice(&table[..4]);
        output[record + 4..record + 8].copy_from_slice(&table[16..20]);
        output[record + 8..record + 12].copy_from_slice(&(at as u32).to_be_bytes());
        output[record + 12..record + 16].copy_from_slice(&(original as u32).to_be_bytes());
        at = end.checked_add(3).ok_or(Error::Malformed)? & !3;
    }
    if at != size {
        return Err(Error::Malformed);
    }
    Ok((size, 0))
}
