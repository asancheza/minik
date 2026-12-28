use super::{insert, line, EditError};
use crate::{
    desktop::{valid_path, Text},
    document::{self, Document, CAPACITY},
    office_storage as storage,
};
use core::{fmt::Write, ptr::addr_of_mut};
use minik_user as os;

pub struct Editor {
    pub document: Document,
    scratch: [u8; CAPACITY],
    pub path: Text<127>,
    expected: Option<u64>,
    nonce: u32,
    pub loaded: bool,
    pub editable: bool,
    pub utf8_fallback: bool,
    pub scroll: usize,
    pub opening: bool,
    pub requested: Text<127>,
    pub status: Text<192>,
}
impl Editor {
    pub unsafe fn initialize(pointer: *mut Self) {
        unsafe {
            addr_of_mut!((*pointer).document).write(Document::default());
            addr_of_mut!((*pointer).scratch).write([0; CAPACITY]);
            addr_of_mut!((*pointer).path).write(Text::default());
            addr_of_mut!((*pointer).expected).write(None);
            addr_of_mut!((*pointer).nonce).write(0);
            addr_of_mut!((*pointer).loaded).write(false);
            addr_of_mut!((*pointer).editable).write(false);
            addr_of_mut!((*pointer).utf8_fallback).write(false);
            addr_of_mut!((*pointer).scroll).write(0);
            addr_of_mut!((*pointer).opening).write(false);
            addr_of_mut!((*pointer).requested).write(Text::default());
            addr_of_mut!((*pointer).status).write(Text::default());
        }
    }
    pub fn notice(&mut self, message: &str) {
        self.status.set(message).expect("bounded editor status");
        super::native::trace(format_args!("text-editor: {}", message));
    }
    fn error(&mut self, operation: &str, error: i64) {
        self.status.set("").expect("empty");
        write!(
            self.status,
            "{}: {} ({}); draft retained",
            operation,
            os::error_message(error),
            error
        )
        .expect("bounded error");
        super::native::trace(format_args!("text-editor: {}", self.status.as_str()));
    }
    pub fn open(&mut self, path: &str) {
        if self.document.dirty {
            self.notice("Save the current draft before opening another file.");
            return;
        }
        if !valid_path(path) || matches!(path, "/" | "/data") {
            self.notice("Use an absolute ASCII file path, without spaces or traversal.");
            return;
        }
        let (n, expected) = match storage::read(path, &mut self.scratch) {
            Ok(n) => (n, Some(storage::fingerprint(&self.scratch[..n]))),
            Err(os::NOT_FOUND) => (0, None),
            Err(error) => {
                self.error("Open failed; original file unchanged", error);
                return;
            }
        };
        if core::str::from_utf8(&self.scratch[..n]).is_err() {
            self.notice("Invalid UTF-8; original file unchanged and previous buffer retained.");
            return;
        }
        let readonly = if path.starts_with("/data/") {
            match os::storage_info() {
                Ok(info) => info.readonly != 0,
                Err(error) => {
                    self.error("Storage state unavailable", error);
                    return;
                }
            }
        } else {
            false
        };
        let readonly = match os::control::stat(path) {
            Ok(stat) => readonly || stat.mode & 0o222 == 0,
            Err(os::NOT_FOUND) if expected.is_none() => readonly,
            Err(error) => {
                self.error("File metadata unavailable", error);
                return;
            }
        };
        self.document.bytes[..n].copy_from_slice(&self.scratch[..n]);
        self.document.len = n;
        self.document.cursor = 0;
        self.document.dirty = false;
        self.path.set(path).expect("validated path");
        self.expected = expected;
        self.loaded = true;
        self.utf8_fallback = !document::supported(&self.scratch[..n]);
        self.editable = !readonly && !self.utf8_fallback;
        self.scroll = 0;
        self.opening = false;
        if self.utf8_fallback {
            self.notice(
                "UTF-8 preserved byte-for-byte. ASCII renderer: escaped read-only preview.",
            );
        } else if readonly {
            self.notice("Read-only file or volume. Editing and saving disabled.");
        } else {
            self.status.set("").expect("empty");
        }
        super::native::trace(format_args!(
            "text-editor: opened {} bytes={} editable={} hash={:016x}",
            path,
            n,
            self.editable,
            storage::fingerprint(&self.document.bytes[..n])
        ));
    }
    pub fn save(&mut self) -> bool {
        if !self.loaded || !self.editable {
            self.notice("Saving disabled; original file unchanged.");
            return false;
        }
        let Some(next) = self.nonce.checked_add(1) else {
            self.notice("Save nonce exhausted; draft retained.");
            return false;
        };
        self.nonce = next;
        match storage::save(
            self.path.as_str(),
            &self.document.bytes[..self.document.len],
            &mut self.expected,
            &mut self.scratch,
            self.nonce,
        ) {
            Ok(()) => {
                self.document.dirty = false;
                self.status.set("").expect("empty");
                super::native::trace(format_args!(
                    "text-editor: saved {} bytes={} hash={:016x}",
                    self.path.as_str(),
                    self.document.len,
                    self.expected.expect("successful save identity")
                ));
                true
            }
            Err(error) => {
                if error.committed {
                    self.notice(
                        "File replaced, but final flush failed. Draft retained; retry save.",
                    );
                } else if error.code == os::BUSY {
                    self.notice("File changed since open. Original not replaced; draft retained.");
                } else {
                    self.error("Save failed; original not replaced", error.code);
                }
                false
            }
        }
    }
    pub fn prompt(&mut self) {
        if self.document.dirty {
            self.notice("Save the current draft before opening another file.");
        } else {
            self.requested.set("").expect("empty");
            self.opening = true;
        }
    }
    fn boundary(&mut self) {
        while self.document.cursor != 0
            && self.document.cursor < self.document.len
            && self.document.bytes[self.document.cursor] & 0xc0 == 0x80
        {
            self.document.cursor -= 1;
        }
    }
    pub fn key(&mut self, scan: u32, bytes: &[u8], rows: usize) {
        if scan < 256 && scan & 128 != 0 {
            return;
        }
        if self.opening {
            for &byte in bytes {
                match byte {
                    27 => self.opening = false,
                    8 | 127 => self.requested.pop(),
                    b'\r' | b'\n' => {
                        let requested = self.requested.clone();
                        self.open(requested.as_str());
                        break;
                    }
                    32..=126 => {
                        if !self.requested.push(byte) {
                            self.notice("Open path exceeds 127 bytes.");
                        }
                    }
                    _ => self.notice("Open path input supports ASCII only."),
                }
            }
            return;
        }
        if bytes == [19] {
            self.save();
            return;
        }
        if bytes == [15] {
            self.prompt();
            return;
        }
        match scan {
            331 => self.document.cursor = self.document.cursor.saturating_sub(1),
            333 => {
                if self.document.cursor < self.document.len {
                    self.document.cursor += 1;
                    while self.document.cursor < self.document.len
                        && self.document.bytes[self.document.cursor] & 0xc0 == 0x80
                    {
                        self.document.cursor += 1;
                    }
                }
            }
            328 | 336 | 329 | 337 => {
                for _ in 0..if matches!(scan, 329 | 337) { rows } else { 1 } {
                    self.document.vertical(matches!(scan, 336 | 337));
                }
            }
            327 => self.document.cursor = self.document.line_start(),
            335 => {
                self.document.cursor += self.document.bytes
                    [self.document.cursor..self.document.len]
                    .iter()
                    .position(|&b| b == b'\n')
                    .unwrap_or(self.document.len - self.document.cursor);
            }
            339 if self.editable => self.document.delete(),
            _ if bytes == [4] && self.editable => self.document.delete(),
            _ if bytes == [27] => (),
            _ if bytes == [1] => self.document.cursor = self.document.line_start(),
            _ if bytes == [5] => {
                self.document.cursor += self.document.bytes
                    [self.document.cursor..self.document.len]
                    .iter()
                    .position(|&b| b == b'\n')
                    .unwrap_or(self.document.len - self.document.cursor);
            }
            _ if bytes == [8] || bytes == [127] => {
                if self.editable {
                    self.document.backspace();
                }
            }
            _ if !bytes.is_empty() && self.editable => match insert(&mut self.document, bytes) {
                Ok(()) => (),
                Err(EditError::Unsupported) => {
                    self.notice("ASCII, LF and tab input only; draft retained.")
                }
                Err(EditError::Full) => {
                    self.notice("8192-byte buffer full; additional input rejected.")
                }
            },
            _ => (),
        }
        self.boundary();
    }
    pub fn point(&mut self, row: usize, column: usize) {
        let Some((start, end)) = line(&self.document.bytes[..self.document.len], row) else {
            return;
        };
        let mut at = start;
        let mut cells = 0;
        while at < end {
            let width = if self.document.bytes[at] == b'\t' {
                4 - cells % 4
            } else {
                1
            };
            if cells + width > column {
                break;
            }
            cells += width;
            at += 1;
        }
        self.document.cursor = at;
        self.boundary();
    }
}
