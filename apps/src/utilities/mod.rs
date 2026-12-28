//! Bounded models shared by the independent native desktop utilities.
use crate::{desktop::Text, document::Document};
use core::fmt::Write;

#[cfg(target_os = "none")]
mod editor;
#[cfg(target_os = "none")]
mod monitor;
#[cfg(target_os = "none")]
mod native;
#[cfg(target_os = "none")]
mod view;
#[cfg(target_os = "none")]
pub use native::run;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Disk,
    Editor,
    Monitor,
}
impl Mode {
    pub fn title(self) -> &'static str {
        match self {
            Self::Disk => "Disk Utility",
            Self::Editor => "Text Editor",
            Self::Monitor => "App Monitor",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditError {
    Unsupported,
    Full,
}
pub fn insert(document: &mut Document, bytes: &[u8]) -> Result<(), EditError> {
    if !bytes
        .iter()
        .all(|b| matches!(b, b'\r' | b'\n' | b'\t' | 32..=126))
    {
        return Err(EditError::Unsupported);
    }
    if bytes.len() > crate::document::CAPACITY.saturating_sub(document.len) {
        return Err(EditError::Full);
    }
    for &byte in bytes {
        assert!(document.insert(if byte == b'\r' { b'\n' } else { byte }));
    }
    Ok(())
}
pub fn line_column(document: &Document) -> (usize, usize) {
    let before = &document.bytes[..document.cursor];
    let line = before.iter().filter(|&&b| b == b'\n').count();
    (line, document.cursor - document.line_start())
}
pub fn line(bytes: &[u8], number: usize) -> Option<(usize, usize)> {
    let mut start = 0;
    for _ in 0..number {
        start += bytes[start..].iter().position(|&b| b == b'\n')? + 1;
    }
    let end = start
        + bytes[start..]
            .iter()
            .position(|&b| b == b'\n')
            .unwrap_or(bytes.len() - start);
    Some((start, end))
}
pub fn columns(bytes: &[u8]) -> usize {
    bytes.iter().fold(0, |column, byte| {
        column + if *byte == b'\t' { 4 - column % 4 } else { 1 }
    })
}
/// ASCII renderer fallback escapes bytes; it never rewrites the document.
pub fn preview(bytes: &[u8], left: usize, width: usize) -> Text<96> {
    let mut expanded = Text::<96>::default();
    let mut column = 0;
    for &byte in bytes {
        let mut cell = Text::<4>::default();
        if byte == b'\t' {
            for _ in 0..(4 - column % 4) {
                assert!(cell.push(b' '));
            }
        } else if (32..=126).contains(&byte) {
            assert!(cell.push(byte));
        } else {
            write!(cell, "\\x{:02X}", byte).expect("four-byte escape");
        }
        for byte in cell.as_str().bytes() {
            if column >= left && expanded.as_str().len() < width.min(96) {
                assert!(expanded.push(byte));
            }
            column += 1;
        }
        if column >= left.saturating_add(width.min(96)) {
            break;
        }
    }
    expanded
}
pub fn matches(name: &[u8], query: &[u8]) -> bool {
    query.is_empty()
        || name
            .windows(query.len())
            .any(|window| window.eq_ignore_ascii_case(query))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejected_input_retains_the_entire_buffer_and_cursor() {
        let mut d = Document::default();
        insert(&mut d, b"a\tb\r\n").unwrap();
        let before = d.bytes;
        let position = d.cursor;
        assert_eq!(insert(&mut d, b"ok\xc3\xa9"), Err(EditError::Unsupported));
        assert_eq!(d.bytes, before);
        assert_eq!(d.cursor, position);
        d.len = crate::document::CAPACITY - 1;
        d.cursor = d.len;
        assert_eq!(insert(&mut d, b"xx"), Err(EditError::Full));
        assert_eq!(d.bytes, before);
        assert_eq!(d.cursor, d.len);
    }
    #[test]
    fn gutter_and_tab_preview_follow_real_document_positions() {
        let mut d = Document::default();
        insert(&mut d, b"a\tb\nlast\n").unwrap();
        d.cursor = 3;
        assert_eq!(line_column(&d), (0, 3));
        assert_eq!(columns(&d.bytes[..3]), 5);
        assert_eq!(preview(&d.bytes[..3], 2, 3).as_str(), "  b");
        assert_eq!(line(&d.bytes[..d.len], 2), Some((9, 9)));
        assert_eq!(line(&d.bytes[..d.len], 3), None);
    }
    #[test]
    fn unsupported_utf8_is_visible_without_changing_source_bytes() {
        let bytes = b"a\xc3\xa9\tz";
        assert_eq!(preview(bytes, 0, 96).as_str(), "a\\xC3\\xA9   z");
        assert!(matches(b"minikwm", b"NIK"));
        assert!(!matches(b"edit", b"editor"));
    }
}
