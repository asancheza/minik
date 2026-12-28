//! Local desktop notes; the console checklist database keeps its own format.
use crate::{desktop::Text, document::Document};
use core::fmt::{self, Write};

pub const RECORD_BYTES: usize = crate::document::CAPACITY + 128;
pub struct Note {
    pub title: Text<64>,
    pub body: Document,
    pub folder: u8,
    pub pinned: bool,
    pub modified: u64,
}
impl Default for Note {
    fn default() -> Self {
        Self {
            title: Text::default(),
            body: Document::default(),
            folder: 0,
            pinned: false,
            modified: 0,
        }
    }
}
impl Note {
    pub fn metadata(value: &str) -> Option<(&str, &str, u8, bool, u64)> {
        let value = value.strip_prefix("MNOTE1\n")?;
        let (metadata, text) = value.split_once('\n')?;
        let mut fields = metadata.split(' ');
        let folder = fields.next()?.parse::<u8>().ok()?;
        let pinned = match fields.next()? {
            "0" => false,
            "1" => true,
            _ => return None,
        };
        let modified = fields.next()?.parse::<u64>().ok()?;
        if folder > 2 || fields.next().is_some() {
            return None;
        }
        let (title, body) = text.split_once('\n')?;
        if title.len() > 64
            || !title.bytes().all(|b| (32..127).contains(&b))
            || body.len() > crate::document::CAPACITY
            || !crate::document::supported(body.as_bytes())
        {
            return None;
        }
        Some((title, body, folder, pinned, modified))
    }
    pub fn parse(value: &str) -> Option<Self> {
        let (title, body, folder, pinned, modified) = Self::metadata(value)?;
        let mut note = Self::default();
        note.title.set(title).ok()?;
        note.body.bytes[..body.len()].copy_from_slice(body.as_bytes());
        note.body.len = body.len();
        note.body.cursor = body.len();
        note.folder = folder;
        note.pinned = pinned;
        note.modified = modified;
        Some(note)
    }
    pub fn encode(&self) -> Result<Text<RECORD_BYTES>, fmt::Error> {
        let mut out = Text::default();
        self.write_record(&mut out)?;
        Ok(out)
    }
    pub fn encode_into(&self, bytes: &mut [u8; RECORD_BYTES]) -> Result<usize, fmt::Error> {
        struct Output<'a> {
            bytes: &'a mut [u8],
            len: usize,
        }
        impl Write for Output<'_> {
            fn write_str(&mut self, value: &str) -> fmt::Result {
                let end = self.len.checked_add(value.len()).ok_or(fmt::Error)?;
                self.bytes
                    .get_mut(self.len..end)
                    .ok_or(fmt::Error)?
                    .copy_from_slice(value.as_bytes());
                self.len = end;
                Ok(())
            }
        }
        let mut out = Output { bytes, len: 0 };
        self.write_record(&mut out)?;
        Ok(out.len)
    }
    fn write_record(&self, out: &mut impl Write) -> fmt::Result {
        if self.folder > 2
            || !self.title.as_str().bytes().all(|b| (32..127).contains(&b))
            || self.body.len > self.body.bytes.len()
            || !crate::document::supported(&self.body.bytes[..self.body.len])
        {
            return Err(fmt::Error);
        }
        write!(
            out,
            "MNOTE1\n{} {} {}\n{}\n{}",
            self.folder,
            u8::from(self.pinned),
            self.modified,
            self.title.as_str(),
            core::str::from_utf8(&self.body.bytes[..self.body.len]).map_err(|_| fmt::Error)?
        )
    }
}
pub fn matches(title: &str, preview: &str, query: &str) -> bool {
    query.is_empty()
        || [title, preview].iter().any(|value| {
            value
                .as_bytes()
                .windows(query.len())
                .any(|part| part.eq_ignore_ascii_case(query.as_bytes()))
        })
}
pub fn fingerprint(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn multiline_edit_roundtrip_keeps_folder_pin_and_clock() {
        let mut note = Note::default();
        note.title.set("Trip plans").unwrap();
        for b in b"First line\nSecond\tline" {
            assert!(note.body.insert(*b));
        }
        note.body.cursor = 10;
        note.body.backspace();
        note.folder = 1;
        note.pinned = true;
        note.modified = 1798288200;
        let encoded = note.encode().unwrap();
        let mut scratch = [0; RECORD_BYTES];
        let length = note.encode_into(&mut scratch).unwrap();
        assert_eq!(&scratch[..length], encoded.as_str().as_bytes());
        let loaded = Note::parse(encoded.as_str()).unwrap();
        assert_eq!(loaded.title.as_str(), "Trip plans");
        assert_eq!(
            &loaded.body.bytes[..loaded.body.len],
            b"First lin\nSecond\tline"
        );
        assert_eq!(
            (loaded.folder, loaded.pinned, loaded.modified),
            (1, true, 1798288200)
        );
        assert!(!loaded.body.dirty);
    }
    #[test]
    fn invalid_records_never_become_empty_success() {
        for input in [
            "MNOTE2\n0 0 0\nTitle\nbody",
            "MNOTE1\n3 0 0\nTitle\nbody",
            "MNOTE1\n0 2 0\nTitle\nbody",
            "MNOTE1\n0 0 -1\nTitle\nbody",
            "MNOTE1\n0 0 1 extra\nTitle\nbody",
            "MNOTE1\n0 0 0\nTitle\nbad\x1b",
            "MNOTE1\n0 0 0\nTitle",
            "MNOTE1\n0 0 0\nTitle\ncaf\u{e9}",
        ] {
            assert!(Note::parse(input).is_none(), "{input:?}");
        }
        let mut note = Note::default();
        note.title.set("bad\nheading").unwrap();
        assert!(note.encode().is_err());
        let mut scratch = [42; RECORD_BYTES];
        assert!(note.encode_into(&mut scratch).is_err());
        assert_eq!(scratch, [42; RECORD_BYTES]);
    }
    #[test]
    fn full_body_and_case_insensitive_search_are_bounded() {
        let mut note = Note::default();
        for _ in 0..crate::document::CAPACITY {
            assert!(note.body.insert(b'a'));
        }
        assert!(!note.body.insert(b'b'));
        let mut scratch = [0; RECORD_BYTES];
        let length = note.encode_into(&mut scratch).unwrap();
        assert_eq!(
            Note::parse(core::str::from_utf8(&scratch[..length]).unwrap())
                .unwrap()
                .body
                .len,
            8192
        );
        note.body.len = 1;
        let length = note.encode_into(&mut scratch).unwrap();
        assert_eq!(
            Note::parse(core::str::from_utf8(&scratch[..length]).unwrap())
                .unwrap()
                .body
                .len,
            1
        );
        note.body.len = 8192;
        assert_eq!(
            Note::parse(note.encode().unwrap().as_str())
                .unwrap()
                .body
                .len,
            8192
        );
        assert!(matches("Trip plans", "Book train", "TRAIN"));
        assert!(!matches("Trip plans", "Book train", "plane"));
        assert!(matches("", "", ""));
    }
}
