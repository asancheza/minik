//! Bounded UTF-8 documents for Minik Docs, independent of UI and storage.
//!
//! Native records contain `MDOC`, a little-endian u16 version, zero u16 flags,
//! a u32 text length, a u32 FNV-1a checksum, then text and one style byte per
//! text byte. The checksum covers the header excluding itself and both payloads.
//! All bytes of a UTF-8 character must carry the same style. TXT is exact UTF-8.
use core::{ops::Range, ptr, str};

pub const CAPACITY: usize = 4096;
pub const HISTORY_LIMIT: usize = 8;
pub const VERSION: u16 = 2;
pub const HEADER_BYTES: usize = 16;
pub const RECORD_BYTES: usize = HEADER_BYTES + CAPACITY * 2;
pub const MAGIC: &[u8; 4] = b"MDOC";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Oversize,
    InvalidUtf8,
    InvalidPosition,
    InvalidStyle,
    Corrupt,
    UnsupportedVersion,
    BufferTooSmall,
    NoUndo,
    NoRedo,
    NotFound,
    EmptyQuery,
    ClipboardEmpty,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Heading {
    None,
    H1,
    H2,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum List {
    None,
    Bullet,
    Numbered,
}

/// Compact, validated per-character formatting; headings/lists are exclusive
/// within their respective groups, but can be combined with bold.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Style {
    pub bold: bool,
    pub underline: bool,
    /// 0 = normal ink, 1 = blue, 2 = red, 3 = green.
    pub color: u8,
    /// 0 = normal, 1 = H1, 2 = H2.
    pub heading: u8,
    pub list: bool,
    /// Distinguishes numbered native lists from bullet lists.
    pub numbered: bool,
}

impl Style {
    pub const NORMAL: Self = Self::from_raw(0);
    pub const BOLD: Self = Self::from_raw(1);
    pub const H1: Self = Self::from_raw(2);
    pub const H2: Self = Self::from_raw(4);
    pub const BULLET: Self = Self::from_raw(8);
    pub const NUMBERED: Self = Self::from_raw(16);

    const fn from_raw(bits: u8) -> Self {
        Self {
            bold: bits & 1 != 0,
            underline: bits & 32 != 0,
            color: bits >> 6,
            heading: match bits & 6 {
                2 => 1,
                4 => 2,
                _ => 0,
            },
            list: bits & 24 != 0,
            numbered: bits & 16 != 0,
        }
    }

    pub fn from_bits(bits: u8) -> Result<Self, Error> {
        if bits & 6 == 6 || bits & 24 == 24 {
            Err(Error::InvalidStyle)
        } else {
            Ok(Self::from_raw(bits))
        }
    }

    pub const fn bits(self) -> u8 {
        self.bold as u8
            | (self.underline as u8 * 32)
            | if self.color <= 3 { self.color * 64 } else { 6 }
            | match self.heading {
                0 => 0,
                1 => 2,
                2 => 4,
                _ => 6,
            }
            | match (self.list, self.numbered) {
                (false, false) => 0,
                (true, false) => 8,
                (true, true) => 16,
                (false, true) => 24,
            }
    }

    pub const fn bold(self) -> bool {
        self.bold
    }

    pub const fn heading(self) -> Heading {
        match self.heading {
            1 => Heading::H1,
            2 => Heading::H2,
            _ => Heading::None,
        }
    }

    pub const fn list(self) -> List {
        match (self.list, self.numbered) {
            (true, false) => List::Bullet,
            (true, true) => List::Numbered,
            _ => List::None,
        }
    }

    pub const fn with_bold(self, bold: bool) -> Self {
        Self { bold, ..self }
    }

    pub const fn with_heading(self, heading: Heading) -> Self {
        Self {
            heading: match heading {
                Heading::None => 0,
                Heading::H1 => 1,
                Heading::H2 => 2,
            },
            ..self
        }
    }

    pub const fn with_list(self, list: List) -> Self {
        Self {
            list: !matches!(list, List::None),
            numbered: matches!(list, List::Numbered),
            ..self
        }
    }
}

// Only zero-valid scalar/array fields: init_at can initialize the entire object
// without constructing a document or a snapshot on the native stack.
struct Snapshot {
    bytes: [u8; CAPACITY],
    styles: [u8; CAPACITY],
    len: usize,
    cursor: usize,
    anchor: usize,
    typing: u8,
    revision: u64,
}

pub struct Document {
    state: Snapshot,
    history: [Snapshot; HISTORY_LIMIT],
    history_len: usize,
    history_pos: usize,
    next_revision: u64,
    saved_revision: u64,
    /// UTF-8 byte offsets. Prefer set_cursor/select over direct assignment.
    pub cursor: usize,
    pub anchor: usize,
    pub dirty: bool,
    clipboard: [u8; CAPACITY],
    clipboard_styles: [u8; CAPACITY],
    clipboard_len: usize,
    scratch: [u8; CAPACITY],
    scratch_styles: [u8; CAPACITY],
}

/// Alternative name for callers already importing another Document type.
pub type Docs = Document;

impl Document {
    /// Initialize directly in a native memory mapping or host allocation.
    ///
    /// # Safety
    /// `pointer` must be aligned, writable for `size_of::<Document>()` bytes,
    /// and exclusively owned. No reference to its previous contents may be used
    /// during initialization. The model owns no heap allocations or resources.
    pub unsafe fn init_at(pointer: *mut Self) {
        unsafe { ptr::write_bytes(pointer, 0, 1) };
    }

    /// Reset to a clean, empty document, dropping all history, in place.
    pub fn clear(&mut self) {
        unsafe {
            ptr::addr_of_mut!(self.state).write_bytes(0, 1);
        }
        self.clear_history();
        self.next_revision = 0;
        self.saved_revision = 0;
        self.cursor = 0;
        self.anchor = 0;
        self.dirty = false;
    }

    pub fn clear_history(&mut self) {
        unsafe { ptr::addr_of_mut!(self.history).write_bytes(0, 1) };
        self.history_len = 0;
        self.history_pos = 0;
    }

    pub fn text(&self) -> &str {
        // Only validated UTF-8 enters state; editing uses character boundaries.
        str::from_utf8(&self.state.bytes[..self.state.len]).expect("Docs UTF-8 invariant")
    }

    pub fn len(&self) -> usize {
        self.state.len
    }

    pub fn is_empty(&self) -> bool {
        self.state.len == 0
    }

    /// Continuation bytes return the same style as their character's first byte.
    pub fn style_at_checked(&self, byte: usize) -> Option<Style> {
        (byte < self.len()).then(|| Style::from_raw(self.state.styles[byte]))
    }

    /// Render-facing style; EOF (and out-of-range offsets) use insertion style.
    pub fn style_at(&self, byte: usize) -> Style {
        self.style_at_checked(byte)
            .unwrap_or_else(|| self.typing_style())
    }

    pub fn characters(&self) -> impl Iterator<Item = (usize, char, Style)> + '_ {
        self.text()
            .char_indices()
            .map(|(byte, ch)| (byte, ch, Style::from_raw(self.state.styles[byte])))
    }

    pub fn typing_style(&self) -> Style {
        Style::from_raw(self.state.typing)
    }

    pub fn set_typing_style(&mut self, style: Style) -> Result<(), Error> {
        Style::from_bits(style.bits())?;
        self.state.typing = style.bits();
        Ok(())
    }

    pub fn selection(&self) -> Range<usize> {
        self.cursor.min(self.anchor)..self.cursor.max(self.anchor)
    }

    fn check_position(&self, byte: usize) -> Result<(), Error> {
        if self.text().is_char_boundary(byte) {
            Ok(())
        } else {
            Err(Error::InvalidPosition)
        }
    }

    fn check_selection(&self) -> Result<(), Error> {
        self.check_position(self.cursor)?;
        self.check_position(self.anchor)
    }

    pub fn select(&mut self, anchor: usize, cursor: usize) -> Result<(), Error> {
        self.check_position(anchor)?;
        self.check_position(cursor)?;
        self.anchor = anchor;
        self.cursor = cursor;
        Ok(())
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.cursor = self.len();
    }

    pub fn set_cursor(&mut self, byte: usize, extend: bool) -> Result<(), Error> {
        self.check_position(byte)?;
        if extend {
            self.check_position(self.anchor)?;
        } else {
            self.anchor = byte;
        }
        self.cursor = byte;
        Ok(())
    }

    pub fn move_cursor(&mut self, byte: usize, extend: bool) -> Result<(), Error> {
        self.set_cursor(byte, extend)
    }

    fn previous(&self, byte: usize) -> usize {
        self.text()[..byte]
            .char_indices()
            .next_back()
            .map_or(0, |(p, _)| p)
    }

    fn next(&self, byte: usize) -> usize {
        self.text()[byte..]
            .chars()
            .next()
            .map_or(byte, |ch| byte + ch.len_utf8())
    }

    pub fn left(&mut self, extend: bool) -> Result<(), Error> {
        self.check_selection()?;
        let byte = if !extend && self.cursor != self.anchor {
            self.selection().start
        } else {
            self.previous(self.cursor)
        };
        self.set_cursor(byte, extend)
    }

    pub fn right(&mut self, extend: bool) -> Result<(), Error> {
        self.check_selection()?;
        let byte = if !extend && self.cursor != self.anchor {
            self.selection().end
        } else {
            self.next(self.cursor)
        };
        self.set_cursor(byte, extend)
    }

    /// Position by zero-based logical line and Unicode-scalar column. Columns
    /// clamp to line end; lines past EOF clamp to EOF. No font metrics/wrapping.
    pub fn position_at(&self, line: usize, column: usize) -> usize {
        let mut start = 0;
        for _ in 0..line {
            match self.text()[start..].find('\n') {
                Some(end) => start += end + 1,
                None => return self.len(),
            }
        }
        let end = self.text()[start..]
            .find('\n')
            .map_or(self.len(), |p| start + p);
        self.text()[start..end]
            .char_indices()
            .nth(column)
            .map_or(end, |(p, _)| start + p)
    }

    pub fn click_position(
        &mut self,
        line: usize,
        column: usize,
        extend: bool,
    ) -> Result<(), Error> {
        self.set_cursor(self.position_at(line, column), extend)
    }

    pub fn line_column(&self) -> Result<(usize, usize), Error> {
        self.check_position(self.cursor)?;
        let prefix = &self.text()[..self.cursor];
        let line = prefix.bytes().filter(|b| *b == b'\n').count();
        let start = prefix.rfind('\n').map_or(0, |p| p + 1);
        Ok((line, prefix[start..].chars().count()))
    }

    pub fn up(&mut self, extend: bool) -> Result<(), Error> {
        self.check_selection()?;
        let (line, column) = self.line_column()?;
        if line > 0 {
            self.click_position(line - 1, column, extend)
        } else {
            self.set_cursor(self.cursor, extend)
        }
    }

    pub fn down(&mut self, extend: bool) -> Result<(), Error> {
        self.check_selection()?;
        let (line, column) = self.line_column()?;
        if self.text()[self.cursor..].contains('\n') {
            self.click_position(line + 1, column, extend)
        } else {
            self.set_cursor(self.cursor, extend)
        }
    }

    pub fn vertical(&mut self, down: bool, extend: bool) -> Result<(), Error> {
        if down {
            self.down(extend)
        } else {
            self.up(extend)
        }
    }

    /// Current logical paragraph, excluding its newline. Callers can select
    /// this range before heading/list formatting when the caret has no selection.
    pub fn paragraph_range(&self) -> Result<Range<usize>, Error> {
        self.check_position(self.cursor)?;
        let start = self.text()[..self.cursor].rfind('\n').map_or(0, |p| p + 1);
        let end = self.text()[self.cursor..]
            .find('\n')
            .map_or(self.len(), |p| self.cursor + p);
        Ok(start..end)
    }

    fn record_edit(&mut self) {
        self.state.cursor = self.cursor;
        self.state.anchor = self.anchor;
        self.history_len = self.history_pos;
        if self.history_len == HISTORY_LIMIT {
            // Move snapshots in place; never copy an 8 KiB value via the stack.
            unsafe {
                let base = self.history.as_mut_ptr();
                ptr::copy(base.add(1), base, HISTORY_LIMIT - 1);
            }
            self.history_len -= 1;
        }
        unsafe {
            ptr::copy_nonoverlapping(
                &self.state,
                self.history.as_mut_ptr().add(self.history_len),
                1,
            );
        }
        self.history_len += 1;
        self.history_pos = self.history_len;
        self.next_revision = self.next_revision.wrapping_add(1);
        self.state.revision = self.next_revision;
        self.dirty = self.state.revision != self.saved_revision;
    }

    pub fn insert(&mut self, text: &str) -> Result<(), Error> {
        self.check_selection()?;
        let range = self.selection();
        let new_len = self.len() - range.len() + text.len();
        if new_len > CAPACITY {
            return Err(Error::Oversize);
        }
        if text.is_empty() && range.is_empty() {
            return Ok(());
        }
        self.replace(range, text);
        Ok(())
    }

    pub fn insert_bytes(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let text = str::from_utf8(bytes).map_err(|_| Error::InvalidUtf8)?;
        self.insert(text)
    }

    fn replace(&mut self, range: Range<usize>, text: &str) {
        let start = range.start;
        self.resize_range(range, text.len());
        let end = start + text.len();
        self.state.bytes[start..end].copy_from_slice(text.as_bytes());
        self.state.styles[start..end].fill(self.state.typing);
    }

    fn resize_range(&mut self, range: Range<usize>, inserted: usize) {
        self.record_edit();
        let old_len = self.len();
        let end = range.start + inserted;
        self.state.bytes.copy_within(range.end..old_len, end);
        self.state.styles.copy_within(range.end..old_len, end);
        self.state.len = old_len - range.len() + inserted;
        self.state.bytes[self.state.len..old_len.max(self.state.len)].fill(0);
        self.state.styles[self.state.len..old_len.max(self.state.len)].fill(0);
        self.cursor = end;
        self.anchor = end;
    }

    pub fn copy_selection(&mut self) -> Result<(), Error> {
        self.check_selection()?;
        let range = self.selection();
        if range.is_empty() {
            return Err(Error::ClipboardEmpty);
        }
        self.clipboard[..range.len()].copy_from_slice(&self.state.bytes[range.clone()]);
        self.clipboard_styles[..range.len()].copy_from_slice(&self.state.styles[range.clone()]);
        self.clipboard_len = range.len();
        Ok(())
    }

    pub fn cut_selection(&mut self) -> Result<(), Error> {
        self.copy_selection()?;
        self.insert("")
    }

    pub fn paste(&mut self) -> Result<(), Error> {
        self.check_selection()?;
        if self.clipboard_len == 0 {
            return Err(Error::ClipboardEmpty);
        }
        let range = self.selection();
        if self.len() - range.len() + self.clipboard_len > CAPACITY {
            return Err(Error::Oversize);
        }
        let start = range.start;
        self.resize_range(range, self.clipboard_len);
        let end = start + self.clipboard_len;
        self.state.bytes[start..end].copy_from_slice(&self.clipboard[..self.clipboard_len]);
        self.state.styles[start..end].copy_from_slice(&self.clipboard_styles[..self.clipboard_len]);
        self.state.typing = self.clipboard_styles[self.clipboard_len - 1];
        Ok(())
    }

    pub fn replace_all(&mut self, query: &str, replacement: &str) -> Result<usize, Error> {
        self.check_selection()?;
        if query.is_empty() {
            return Err(Error::EmptyQuery);
        }
        let count = self.text().matches(query).count();
        if count == 0 {
            return Err(Error::NotFound);
        }
        let len = self
            .len()
            .checked_sub(count * query.len())
            .and_then(|len| {
                replacement
                    .len()
                    .checked_mul(count)
                    .and_then(|n| len.checked_add(n))
            })
            .filter(|&len| len <= CAPACITY)
            .ok_or(Error::Oversize)?;
        let mut source = 0;
        let mut target = 0;
        while let Some(found) = str::from_utf8(&self.state.bytes[source..self.len()])
            .expect("validated document")
            .find(query)
        {
            let at = source + found;
            self.scratch[target..target + found].copy_from_slice(&self.state.bytes[source..at]);
            self.scratch_styles[target..target + found]
                .copy_from_slice(&self.state.styles[source..at]);
            target += found;
            self.scratch[target..target + replacement.len()]
                .copy_from_slice(replacement.as_bytes());
            self.scratch_styles[target..target + replacement.len()].fill(self.state.styles[at]);
            target += replacement.len();
            source = at + query.len();
        }
        let old_len = self.len();
        self.scratch[target..len].copy_from_slice(&self.state.bytes[source..old_len]);
        self.scratch_styles[target..len].copy_from_slice(&self.state.styles[source..old_len]);
        self.record_edit();
        self.state.bytes[..len].copy_from_slice(&self.scratch[..len]);
        self.state.styles[..len].copy_from_slice(&self.scratch_styles[..len]);
        self.state.len = len;
        self.cursor = 0;
        self.anchor = 0;
        Ok(count)
    }

    pub fn backspace(&mut self) -> Result<(), Error> {
        self.check_selection()?;
        let mut range = self.selection();
        if range.is_empty() {
            range.start = self.previous(self.cursor);
        }
        if !range.is_empty() {
            self.replace(range, "");
        }
        Ok(())
    }

    pub fn delete(&mut self) -> Result<(), Error> {
        self.check_selection()?;
        let mut range = self.selection();
        if range.is_empty() {
            range.end = self.next(self.cursor);
        }
        if !range.is_empty() {
            self.replace(range, "");
        }
        Ok(())
    }

    /// Format the selection, or change insertion formatting at an empty caret.
    /// Insertion formatting alone is not a document edit or persisted content.
    pub fn apply_style(&mut self, style: Style) -> Result<(), Error> {
        Style::from_bits(style.bits())?;
        self.format(|_| style)
    }

    pub fn set_style(&mut self, style: Style) -> Result<(), Error> {
        self.apply_style(style)
    }

    pub fn set_bold(&mut self, bold: bool) -> Result<(), Error> {
        self.format(|style| style.with_bold(bold))
    }

    /// Mixed selections become bold; an entirely bold selection becomes normal.
    pub fn toggle_bold(&mut self) -> Result<(), Error> {
        self.check_selection()?;
        let range = self.selection();
        let bold = if range.is_empty() {
            self.typing_style().bold()
        } else {
            self.state.styles[range]
                .iter()
                .all(|b| Style::from_raw(*b).bold())
        };
        self.set_bold(!bold)
    }

    pub fn toggle_underline(&mut self) -> Result<(), Error> {
        self.check_selection()?;
        let range = self.selection();
        let underline = if range.is_empty() {
            self.typing_style().underline
        } else {
            self.state.styles[range]
                .iter()
                .all(|bits| Style::from_raw(*bits).underline)
        };
        self.format(|style| Style {
            underline: !underline,
            ..style
        })
    }

    pub fn set_color(&mut self, color: u8) -> Result<(), Error> {
        if color > 3 {
            return Err(Error::InvalidStyle);
        }
        self.format(|style| Style { color, ..style })
    }

    pub fn numbered_list(&mut self) -> Result<(), Error> {
        self.format_paragraphs(|style| style.with_list(List::Numbered))
    }

    pub fn set_heading(&mut self, heading: Heading) -> Result<(), Error> {
        self.format(|style| style.with_heading(heading))
    }

    pub fn set_list(&mut self, list: List) -> Result<(), Error> {
        self.format(|style| style.with_list(list))
    }

    /// Apply a heading to the current paragraph or every selected paragraph.
    /// Level 0 removes headings; 1/2 select H1/H2.
    pub fn heading(&mut self, level: u8) -> Result<(), Error> {
        let heading = match level {
            0 => Heading::None,
            1 => Heading::H1,
            2 => Heading::H2,
            _ => return Err(Error::InvalidStyle),
        };
        self.format_paragraphs(|style| style.with_heading(heading))
    }

    /// Toggle bullet lists for the current/selected paragraphs, preserving
    /// headings and bold. An entirely listed range becomes unlisted.
    pub fn toggle_list(&mut self) -> Result<(), Error> {
        let range = self.selected_paragraphs()?;
        let listed = if range.is_empty() {
            self.typing_style().list
        } else {
            self.state.styles[range]
                .iter()
                .all(|b| Style::from_raw(*b).list)
        };
        let list = if listed { List::None } else { List::Bullet };
        self.format_paragraphs(|style| style.with_list(list))
    }

    fn selected_paragraphs(&self) -> Result<Range<usize>, Error> {
        self.check_selection()?;
        let range = self.selection();
        let start = self.text()[..range.start].rfind('\n').map_or(0, |p| p + 1);
        // An exclusive selection end at the next paragraph's start must not
        // accidentally format that next paragraph.
        let last = if range.is_empty() {
            range.end
        } else {
            self.previous(range.end)
        };
        let end = self.text()[last..]
            .find('\n')
            .map_or(self.len(), |p| last + p + 1);
        Ok(start..end)
    }

    fn format_paragraphs(&mut self, change: impl Fn(Style) -> Style) -> Result<(), Error> {
        let range = self.selected_paragraphs()?;
        let caret = self.cursor == self.anchor;
        self.format_range(range, &change)?;
        if caret {
            self.state.typing = change(self.typing_style()).bits();
        }
        Ok(())
    }

    fn format(&mut self, change: impl Fn(Style) -> Style) -> Result<(), Error> {
        self.check_selection()?;
        let range = self.selection();
        self.format_range(range, change)
    }

    fn format_range(
        &mut self,
        range: Range<usize>,
        change: impl Fn(Style) -> Style,
    ) -> Result<(), Error> {
        if range.is_empty() {
            self.state.typing = change(self.typing_style()).bits();
        } else if self.state.styles[range.clone()]
            .iter()
            .any(|b| change(Style::from_raw(*b)).bits() != *b)
        {
            self.record_edit();
            for byte in &mut self.state.styles[range] {
                *byte = change(Style::from_raw(*byte)).bits();
            }
        }
        Ok(())
    }

    pub fn can_undo(&self) -> bool {
        self.history_pos > 0
    }

    pub fn can_redo(&self) -> bool {
        self.history_pos < self.history_len
    }

    fn swap_history(&mut self, index: usize) {
        self.state.cursor = self.cursor;
        self.state.anchor = self.anchor;
        let other = &mut self.history[index];
        for (a, b) in self.state.bytes.iter_mut().zip(other.bytes.iter_mut()) {
            core::mem::swap(a, b);
        }
        for (a, b) in self.state.styles.iter_mut().zip(other.styles.iter_mut()) {
            core::mem::swap(a, b);
        }
        core::mem::swap(&mut self.state.len, &mut other.len);
        core::mem::swap(&mut self.state.cursor, &mut other.cursor);
        core::mem::swap(&mut self.state.anchor, &mut other.anchor);
        core::mem::swap(&mut self.state.typing, &mut other.typing);
        core::mem::swap(&mut self.state.revision, &mut other.revision);
        self.cursor = self.state.cursor;
        self.anchor = self.state.anchor;
        self.dirty = self.state.revision != self.saved_revision;
    }

    pub fn undo(&mut self) -> Result<(), Error> {
        self.check_selection()?;
        if !self.can_undo() {
            return Err(Error::NoUndo);
        }
        self.history_pos -= 1;
        self.swap_history(self.history_pos);
        Ok(())
    }

    pub fn redo(&mut self) -> Result<(), Error> {
        self.check_selection()?;
        if !self.can_redo() {
            return Err(Error::NoRedo);
        }
        self.swap_history(self.history_pos);
        self.history_pos += 1;
        Ok(())
    }

    pub fn mark_saved(&mut self) {
        self.saved_revision = self.state.revision;
        self.dirty = false;
    }

    /// Case-sensitive UTF-8 search from a byte boundary, without wrapping.
    /// Empty queries match at `from`; invalid `from` returns an explicit error.
    pub fn find_from(&self, query: &str, from: usize) -> Result<Option<Range<usize>>, Error> {
        self.check_position(from)?;
        Ok(self.text()[from..].find(query).map(|p| {
            let start = from + p;
            start..start + query.len()
        }))
    }

    /// Select the next exact match at or after the cursor, wrapping once.
    /// No match or an empty query leaves all state unchanged.
    pub fn find(&mut self, query: &str) -> Result<(), Error> {
        self.check_selection()?;
        if query.is_empty() {
            return Err(Error::EmptyQuery);
        }
        let range = self
            .find_from(query, self.cursor)?
            .or(self.find_from(query, 0)?)
            .ok_or(Error::NotFound)?;
        self.select(range.start, range.end)
    }

    pub fn export_txt(&self, out: &mut [u8]) -> Result<usize, Error> {
        if out.len() < self.len() {
            return Err(Error::BufferTooSmall);
        }
        out[..self.len()].copy_from_slice(self.text().as_bytes());
        Ok(self.len())
    }

    /// Replace the document with exact UTF-8 TXT, clean and without history.
    /// Any error leaves text, styles, selection, dirty state and history intact.
    pub fn import_txt(&mut self, bytes: &[u8]) -> Result<(), Error> {
        if bytes.len() > CAPACITY {
            return Err(Error::Oversize);
        }
        str::from_utf8(bytes).map_err(|_| Error::InvalidUtf8)?;
        self.clear();
        self.state.bytes[..bytes.len()].copy_from_slice(bytes);
        self.state.len = bytes.len();
        self.cursor = bytes.len();
        self.anchor = self.cursor;
        Ok(())
    }

    pub fn encoded_len(&self) -> usize {
        HEADER_BYTES + self.len() * 2
    }

    /// Encode without truncation. A short output buffer is left unchanged.
    pub fn encode_into(&self, out: &mut [u8]) -> Result<usize, Error> {
        let size = self.encoded_len();
        if out.len() < size {
            return Err(Error::BufferTooSmall);
        }
        out[..4].copy_from_slice(MAGIC);
        out[4..6].copy_from_slice(&VERSION.to_le_bytes());
        out[6..8].fill(0);
        out[8..12].copy_from_slice(&(self.len() as u32).to_le_bytes());
        let text_end = HEADER_BYTES + self.len();
        out[HEADER_BYTES..text_end].copy_from_slice(self.text().as_bytes());
        out[text_end..size].copy_from_slice(&self.state.styles[..self.len()]);
        let checksum = checksum(&out[..12], &out[HEADER_BYTES..size]);
        out[12..16].copy_from_slice(&checksum.to_le_bytes());
        Ok(size)
    }

    /// Decode a complete native record transactionally, clean and with no
    /// history. Cursor/anchor reset to EOF; insertion formatting resets to normal.
    pub fn decode(&mut self, record: &[u8]) -> Result<(), Error> {
        if record.len() < HEADER_BYTES || &record[..4] != MAGIC {
            return Err(Error::Corrupt);
        }
        let version = u16::from_le_bytes([record[4], record[5]]);
        if version != 1 && version != VERSION {
            return Err(Error::UnsupportedVersion);
        }
        if record[6..8] != [0, 0] {
            return Err(Error::Corrupt);
        }
        let len = u32::from_le_bytes([record[8], record[9], record[10], record[11]]) as usize;
        if len > CAPACITY {
            return Err(Error::Oversize);
        }
        if record.len() != HEADER_BYTES + len * 2 {
            return Err(Error::Corrupt);
        }
        let expected = u32::from_le_bytes([record[12], record[13], record[14], record[15]]);
        if checksum(&record[..12], &record[HEADER_BYTES..]) != expected {
            return Err(Error::Corrupt);
        }
        let text = str::from_utf8(&record[HEADER_BYTES..HEADER_BYTES + len])
            .map_err(|_| Error::InvalidUtf8)?;
        let styles = &record[HEADER_BYTES + len..];
        for (byte, ch) in text.char_indices() {
            if version == 1 && styles[byte] & !31 != 0 {
                return Err(Error::InvalidStyle);
            }
            Style::from_bits(styles[byte])?;
            if styles[byte..byte + ch.len_utf8()]
                .iter()
                .any(|b| *b != styles[byte])
            {
                return Err(Error::InvalidStyle);
            }
        }
        self.clear();
        self.state.bytes[..len].copy_from_slice(text.as_bytes());
        self.state.styles[..len].copy_from_slice(styles);
        self.state.len = len;
        self.cursor = len;
        self.anchor = len;
        Ok(())
    }
}

fn checksum(header: &[u8], payload: &[u8]) -> u32 {
    header
        .iter()
        .chain(payload)
        .fold(0x811c9dc5u32, |hash, byte| {
            (hash ^ u32::from(*byte)).wrapping_mul(0x01000193)
        })
}

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod tests {
    use super::*;
    use std::{boxed::Box, vec, vec::Vec};

    fn document() -> Box<Document> {
        let mut uninit = Box::<Document>::new_uninit();
        unsafe {
            Document::init_at(uninit.as_mut_ptr());
            uninit.assume_init()
        }
    }

    fn encode(doc: &Document) -> Vec<u8> {
        let mut out = vec![0; doc.encoded_len()];
        doc.encode_into(&mut out).unwrap();
        out
    }

    fn rechecksum(record: &mut [u8]) {
        let hash = checksum(&record[..12], &record[HEADER_BYTES..]);
        record[12..16].copy_from_slice(&hash.to_le_bytes());
    }

    #[test]
    fn styled_clipboard_survives_new_and_pastes_as_one_undoable_edit() {
        let mut doc = document();
        doc.insert("café\n東京").unwrap();
        doc.select_all();
        doc.toggle_underline().unwrap();
        doc.set_color(2).unwrap();
        doc.heading(2).unwrap();
        doc.numbered_list().unwrap();
        doc.copy_selection().unwrap();
        doc.clear();
        doc.paste().unwrap();
        assert_eq!(doc.text(), "café\n東京");
        assert!(doc.characters().all(|(_, _, style)| style.underline
            && style.color == 2
            && style.heading == 2
            && style.numbered));
        doc.undo().unwrap();
        assert!(doc.is_empty());
        assert!(!doc.dirty);
        doc.redo().unwrap();
        let record = encode(&doc);
        assert_eq!(&record[4..6], &2u16.to_le_bytes());
        let mut loaded = document();
        loaded.decode(&record).unwrap();
        assert_eq!(encode(&loaded), record);
        loaded.select_all();
        loaded.cut_selection().unwrap();
        assert!(loaded.is_empty());
        loaded.undo().unwrap();
        assert_eq!(loaded.text(), "café\n東京");
        loaded.move_cursor(loaded.len(), false).unwrap();
        assert_eq!(loaded.copy_selection(), Err(Error::ClipboardEmpty));
        loaded.paste().unwrap();
        assert_eq!(loaded.text(), "café\n東京café\n東京");
    }
    #[test]
    fn replace_all_is_atomic_styled_utf8_and_one_history_step() {
        let mut doc = document();
        doc.insert("aé aé").unwrap();
        doc.select_all();
        doc.toggle_underline().unwrap();
        doc.mark_saved();
        let original = encode(&doc);
        assert_eq!(doc.replace_all("é", "東京"), Ok(2));
        assert_eq!(doc.text(), "a東京 a東京");
        assert!(doc.characters().all(|(_, _, style)| style.underline));
        doc.undo().unwrap();
        assert_eq!(encode(&doc), original);
        assert!(!doc.dirty);
        doc.redo().unwrap();
        let before = encode(&doc);
        assert_eq!(doc.replace_all("", "x"), Err(Error::EmptyQuery));
        assert_eq!(doc.replace_all("missing", "x"), Err(Error::NotFound));
        assert_eq!(
            doc.replace_all("a", &"x".repeat(CAPACITY)),
            Err(Error::Oversize)
        );
        assert_eq!(encode(&doc), before);
        assert_eq!(doc.replace_all("東京", ""), Ok(2));
        assert_eq!(doc.text(), "a a");
        doc.select_all();
        doc.copy_selection().unwrap();
        doc.import_txt(&vec![b'x'; CAPACITY]).unwrap();
        let full = encode(&doc);
        assert_eq!(doc.paste(), Err(Error::Oversize));
        assert_eq!(encode(&doc), full);
        assert!(!doc.dirty);
    }
    #[test]
    fn legacy_v1_loads_but_rejects_v2_style_bits_without_losing_current_data() {
        let mut doc = document();
        doc.insert("hello").unwrap();
        let mut legacy = encode(&doc);
        legacy[4..6].copy_from_slice(&1u16.to_le_bytes());
        rechecksum(&mut legacy);
        doc.decode(&legacy).unwrap();
        assert_eq!(doc.text(), "hello");
        assert_eq!(&encode(&doc)[4..6], &2u16.to_le_bytes());
        let before = encode(&doc);
        legacy[HEADER_BYTES + 5..].fill(32);
        rechecksum(&mut legacy);
        assert_eq!(doc.decode(&legacy), Err(Error::InvalidStyle));
        assert_eq!(encode(&doc), before);
    }
    #[test]
    fn utf8_selection_editing_and_boundary_errors() {
        let mut doc = document();
        doc.insert("aé🦀z").unwrap();
        assert_eq!(doc.cursor, 8);
        doc.left(false).unwrap();
        assert_eq!(doc.cursor, 7);
        doc.left(true).unwrap();
        assert_eq!(doc.selection(), 3..7);
        doc.insert("中").unwrap();
        assert_eq!(doc.text(), "aé中z");
        doc.backspace().unwrap();
        assert_eq!(doc.text(), "aéz");
        doc.left(false).unwrap();
        doc.delete().unwrap();
        assert_eq!(doc.text(), "az");
        doc.select(2, 0).unwrap();
        doc.insert("é").unwrap();
        let saved = encode(&doc);
        assert_eq!(doc.set_cursor(1, false), Err(Error::InvalidPosition));
        assert_eq!(doc.insert_bytes(&[0xff]), Err(Error::InvalidUtf8));
        doc.cursor = 1;
        assert_eq!(doc.backspace(), Err(Error::InvalidPosition));
        assert_eq!(doc.delete(), Err(Error::InvalidPosition));
        assert_eq!(encode(&doc), saved);
        doc.select(0, 0).unwrap();
        doc.backspace().unwrap();
        doc.right(false).unwrap();
        doc.delete().unwrap();
        assert_eq!(doc.text(), "é");
    }

    #[test]
    fn logical_vertical_and_click_positions_use_characters() {
        let mut doc = document();
        doc.import_txt("é🦀x\n中\nlast\n".as_bytes()).unwrap();
        doc.click_position(0, 2, false).unwrap();
        assert_eq!(doc.cursor, 6);
        assert_eq!(doc.line_column(), Ok((0, 2)));
        doc.down(true).unwrap();
        assert_eq!(doc.line_column(), Ok((1, 1)));
        assert_eq!(doc.anchor, 6);
        doc.down(false).unwrap();
        assert_eq!(doc.line_column(), Ok((2, 1)));
        doc.up(false).unwrap();
        assert_eq!(doc.line_column(), Ok((1, 1)));
        assert_eq!(doc.position_at(0, usize::MAX), 7);
        assert_eq!(doc.position_at(3, 4), doc.len());
        assert_eq!(doc.position_at(usize::MAX, 0), doc.len());
        doc.click_position(0, 0, false).unwrap();
        doc.up(false).unwrap();
        assert_eq!(doc.cursor, 0);
        doc.click_position(3, 0, false).unwrap();
        doc.down(false).unwrap();
        assert_eq!(doc.cursor, doc.len());
        assert!(!doc.dirty);
    }

    #[test]
    fn formatting_is_per_character_composable_and_undoable() {
        let mut doc = document();
        doc.insert("é alpha\nbeta").unwrap();
        doc.mark_saved();
        doc.select(0, 2).unwrap();
        doc.set_bold(true).unwrap();
        doc.set_heading(Heading::H1).unwrap();
        doc.set_list(List::Bullet).unwrap();
        let style = Style::BOLD
            .with_heading(Heading::H1)
            .with_list(List::Bullet);
        assert_eq!(doc.style_at(0), style);
        assert_eq!(doc.style_at(1), style);
        assert_eq!(doc.style_at(2), Style::NORMAL);
        assert_eq!(doc.characters().next(), Some((0, 'é', style)));
        doc.undo().unwrap();
        assert_eq!(doc.style_at(0).list(), List::None);
        doc.undo().unwrap();
        assert_eq!(doc.style_at(0), Style::BOLD);
        doc.undo().unwrap();
        assert!(!doc.dirty);
        doc.redo().unwrap();
        assert!(doc.dirty);
        doc.redo().unwrap();
        doc.redo().unwrap();
        doc.set_cursor(2, false).unwrap();
        doc.apply_style(style).unwrap();
        doc.insert("中").unwrap();
        for byte in 2..5 {
            assert_eq!(doc.style_at(byte), style);
        }
        assert_eq!(doc.style_at(5), Style::NORMAL);
        doc.undo().unwrap();
        assert_eq!(doc.text(), "é alpha\nbeta");
        assert_eq!((doc.anchor, doc.cursor), (2, 2));
        doc.redo().unwrap();
        assert_eq!(doc.text(), "é中 alpha\nbeta");
    }

    #[test]
    fn history_is_bounded_and_new_edits_discard_redo() {
        let mut doc = document();
        for _ in 0..12 {
            doc.insert("x").unwrap();
        }
        doc.mark_saved();
        for _ in 0..HISTORY_LIMIT {
            doc.undo().unwrap();
        }
        assert_eq!(doc.text(), "xxxx");
        assert_eq!(doc.undo(), Err(Error::NoUndo));
        for _ in 0..HISTORY_LIMIT {
            doc.redo().unwrap();
        }
        assert!(!doc.dirty);
        assert_eq!(doc.redo(), Err(Error::NoRedo));
        doc.undo().unwrap();
        doc.insert("z").unwrap();
        assert_eq!(doc.redo(), Err(Error::NoRedo));
        assert_eq!(doc.text(), "xxxxxxxxxxxz");
        doc.clear_history();
        assert!(doc.dirty);
        assert!(!doc.can_undo());
        doc.clear();
        assert!(doc.is_empty());
        assert!(!doc.dirty);
        assert!(!doc.can_redo());
    }

    #[test]
    fn utf8_find_returns_byte_ranges_and_validates_start() {
        let mut doc = document();
        doc.import_txt("é中 abc é中".as_bytes()).unwrap();
        assert_eq!(doc.find_from("é中", 0), Ok(Some(0..5)));
        assert_eq!(doc.find_from("é中", 5), Ok(Some(10..15)));
        assert_eq!(doc.find_from("ABC", 0), Ok(None));
        assert_eq!(doc.find_from("", doc.len()), Ok(Some(doc.len()..doc.len())));
        assert_eq!(doc.find_from("x", 1), Err(Error::InvalidPosition));
        assert_eq!(
            doc.find_from("x", doc.len() + 1),
            Err(Error::InvalidPosition)
        );
    }

    #[test]
    fn ui_find_selects_next_wraps_and_preserves_state_on_errors() {
        let mut doc = document();
        doc.import_txt("é中 abc é中".as_bytes()).unwrap();
        doc.find("é中").unwrap();
        assert_eq!((doc.anchor, doc.cursor), (0, 5));
        doc.find("é中").unwrap();
        assert_eq!((doc.anchor, doc.cursor), (10, 15));
        doc.find("é中").unwrap();
        assert_eq!((doc.anchor, doc.cursor), (0, 5));
        assert!(!doc.dirty);
        assert!(!doc.can_undo());
        assert_eq!(doc.find("missing"), Err(Error::NotFound));
        assert_eq!(doc.find(""), Err(Error::EmptyQuery));
        assert_eq!((doc.anchor, doc.cursor), (0, 5));
        doc.cursor = 1;
        assert_eq!(doc.find("é中"), Err(Error::InvalidPosition));
        assert_eq!((doc.anchor, doc.cursor), (0, 1));
    }

    #[test]
    fn ui_paragraph_heading_and_list_toggle_preserve_selection_and_undo() {
        let mut doc = document();
        doc.import_txt("one\né two\nthree\n".as_bytes()).unwrap();
        doc.move_cursor(6, false).unwrap();
        doc.heading(2).unwrap();
        assert_eq!((doc.anchor, doc.cursor), (6, 6));
        assert_eq!(doc.style_at(4).heading, 2);
        assert_eq!(doc.style_at(5).heading, 2);
        assert_eq!(doc.style_at(10).heading, 2);
        assert_eq!(doc.style_at(11).heading, 0);
        assert_eq!(doc.style_at(doc.len()).heading, 2);
        doc.toggle_list().unwrap();
        assert!(doc.style_at(4).list);
        assert_eq!(doc.style_at(4).heading, 2);
        assert!(doc.style_at(doc.len()).list);
        doc.undo().unwrap();
        assert!(!doc.style_at(4).list);
        assert!(!doc.style_at(doc.len()).list);
        doc.redo().unwrap();
        doc.toggle_list().unwrap();
        assert!(!doc.style_at(4).list);
        doc.select(2, 11).unwrap();
        doc.heading(1).unwrap();
        assert_eq!((doc.anchor, doc.cursor), (2, 11));
        assert_eq!(doc.style_at(0).heading, 1);
        assert_eq!(doc.style_at(10).heading, 1);
        assert_eq!(doc.style_at(11).heading, 0);
        doc.toggle_list().unwrap();
        assert!(doc.style_at(0).list);
        assert!(doc.style_at(10).list);
        assert!(!doc.style_at(11).list);
        let before = encode(&doc);
        assert_eq!(doc.heading(3), Err(Error::InvalidStyle));
        assert_eq!(encode(&doc), before);
        doc.select_all();
        doc.heading(0).unwrap();
        assert!(doc.characters().all(|(_, _, style)| style.heading == 0));
        doc.move_cursor(doc.len(), false).unwrap();
        doc.heading(2).unwrap();
        doc.toggle_list().unwrap();
        doc.toggle_bold().unwrap();
        doc.insert("new").unwrap();
        let style = doc.style_at(doc.len() - 1);
        assert!(style.bold && style.list);
        assert_eq!(style.heading, 2);
    }

    #[test]
    fn ui_style_fields_are_validated_before_mutation() {
        let mut doc = document();
        doc.insert("é").unwrap();
        doc.select_all();
        let before = encode(&doc);
        for style in [
            Style {
                heading: 3,
                ..Style::NORMAL
            },
            Style {
                numbered: true,
                ..Style::NORMAL
            },
        ] {
            assert_eq!(doc.set_style(style), Err(Error::InvalidStyle));
            assert_eq!(doc.set_typing_style(style), Err(Error::InvalidStyle));
            assert_eq!(encode(&doc), before);
        }
        assert_eq!(doc.style_at_checked(doc.len()), None);
        doc.move_cursor(doc.len(), false).unwrap();
        doc.toggle_bold().unwrap();
        assert!(doc.style_at(doc.len()).bold);
        assert!(doc.style_at(usize::MAX).bold);
        doc.insert("中").unwrap();
        assert!(doc.style_at(2).bold);
        assert!(doc.style_at(3).bold);
        assert!(doc.style_at(4).bold);
    }

    #[test]
    fn native_and_txt_roundtrip_preserve_unicode_styles_and_exact_bytes() {
        let mut doc = document();
        let text = "\u{feff}é\r\n中\t\0tail\n";
        doc.import_txt(text.as_bytes()).unwrap();
        doc.select_all();
        doc.apply_style(
            Style::BOLD
                .with_heading(Heading::H2)
                .with_list(List::Numbered),
        )
        .unwrap();
        let mut loaded = document();
        let record = encode(&doc);
        loaded.decode(&record).unwrap();
        assert_eq!(loaded.text(), text);
        assert_eq!(encode(&loaded), record);
        assert_eq!(loaded.cursor, loaded.len());
        assert!(!loaded.dirty);
        assert!(!loaded.can_undo());
        let mut out = vec![42; text.len()];
        assert_eq!(loaded.export_txt(&mut out), Ok(text.len()));
        assert_eq!(out, text.as_bytes());
        loaded.import_txt(&out).unwrap();
        assert!(loaded
            .characters()
            .all(|(_, _, style)| style == Style::NORMAL));
        loaded.clear();
        let empty = encode(&loaded);
        assert_eq!(empty.len(), HEADER_BYTES);
        loaded.decode(&empty).unwrap();
        assert!(loaded.is_empty());
    }

    #[test]
    fn capacity_and_short_outputs_never_truncate_or_mutate() {
        let mut doc = document();
        let full = "é".repeat(CAPACITY / 2);
        doc.insert(&full).unwrap();
        doc.mark_saved();
        let before = encode(&doc);
        assert_eq!(before.len(), RECORD_BYTES);
        assert_eq!(doc.insert("x"), Err(Error::Oversize));
        assert!(!doc.dirty);
        assert_eq!(encode(&doc), before);
        let mut loaded = document();
        loaded.decode(&before).unwrap();
        assert_eq!(loaded.text(), full);
        let mut short = vec![42; CAPACITY - 1];
        assert_eq!(doc.export_txt(&mut short), Err(Error::BufferTooSmall));
        assert!(short.iter().all(|b| *b == 42));
        let mut short = vec![42; RECORD_BYTES - 1];
        assert_eq!(doc.encode_into(&mut short), Err(Error::BufferTooSmall));
        assert!(short.iter().all(|b| *b == 42));
        doc.select(0, 2).unwrap();
        doc.insert("x").unwrap();
        assert_eq!(doc.len(), CAPACITY - 1);
        doc.undo().unwrap();
        assert_eq!(doc.text(), full);
        assert!(!doc.dirty);
    }

    #[test]
    fn malformed_imports_preserve_every_observable_state_and_history() {
        let mut doc = document();
        doc.insert("keep é").unwrap();
        doc.mark_saved();
        doc.select(5, 7).unwrap();
        doc.set_bold(true).unwrap();
        doc.undo().unwrap();
        let before = encode(&doc);
        let positions = (doc.anchor, doc.cursor);
        let mut source = document();
        source.insert("é").unwrap();
        let valid = encode(&source);
        let mut bad = Vec::new();
        bad.push((vec![], Error::Corrupt));
        bad.push((valid[..valid.len() - 1].to_vec(), Error::Corrupt));
        let mut record = valid.clone();
        record.push(0);
        bad.push((record, Error::Corrupt));
        let mut record = valid.clone();
        record[0] = b'X';
        bad.push((record, Error::Corrupt));
        let mut record = valid.clone();
        record[4..6].copy_from_slice(&3u16.to_le_bytes());
        bad.push((record, Error::UnsupportedVersion));
        let mut record = valid.clone();
        record[6] = 1;
        rechecksum(&mut record);
        bad.push((record, Error::Corrupt));
        let mut record = valid.clone();
        record[8..12].copy_from_slice(&((CAPACITY + 1) as u32).to_le_bytes());
        bad.push((record, Error::Oversize));
        let mut record = valid.clone();
        record[HEADER_BYTES] ^= 1;
        bad.push((record, Error::Corrupt));
        let mut record = valid.clone();
        record[HEADER_BYTES] = 0xff;
        rechecksum(&mut record);
        bad.push((record, Error::InvalidUtf8));
        for bits in [6, 24] {
            let mut record = valid.clone();
            record[HEADER_BYTES + 2..].fill(bits);
            rechecksum(&mut record);
            bad.push((record, Error::InvalidStyle));
        }
        let mut record = valid;
        record[HEADER_BYTES + 3] = Style::BOLD.bits();
        rechecksum(&mut record);
        bad.push((record, Error::InvalidStyle));
        for (record, error) in bad {
            assert_eq!(doc.decode(&record), Err(error));
            assert_eq!(encode(&doc), before);
            assert_eq!((doc.anchor, doc.cursor), positions);
            assert!(!doc.dirty);
            assert!(doc.can_undo());
            assert!(doc.can_redo());
        }
        assert_eq!(doc.import_txt(&[0xff]), Err(Error::InvalidUtf8));
        assert_eq!(
            doc.import_txt(&vec![b'x'; CAPACITY + 1]),
            Err(Error::Oversize)
        );
        assert_eq!(encode(&doc), before);
        assert_eq!((doc.anchor, doc.cursor), positions);
        assert!(!doc.dirty);
        doc.redo().unwrap();
        assert_eq!(doc.style_at(5), Style::BOLD);
        assert!(doc.dirty);
    }

    #[test]
    fn paragraph_formatting_and_mixed_bold_toggle_keep_other_styles() {
        let mut doc = document();
        doc.import_txt("first\né second\n".as_bytes()).unwrap();
        doc.move_cursor(8, false).unwrap();
        assert_eq!(doc.paragraph_range(), Ok(6..15));
        doc.vertical(true, false).unwrap();
        assert_eq!(doc.paragraph_range(), Ok(16..16));
        doc.vertical(false, false).unwrap();
        let range = doc.paragraph_range().unwrap();
        doc.select(range.start, range.end).unwrap();
        doc.set_style(Style::H2.with_list(List::Numbered)).unwrap();
        doc.toggle_bold().unwrap();
        assert!(doc
            .characters()
            .filter(|(p, _, _)| range.contains(p))
            .all(|(_, _, s)| s.bold()));
        doc.toggle_bold().unwrap();
        assert!(doc
            .characters()
            .filter(|(p, _, _)| range.contains(p))
            .all(|(_, _, s)| {
                !s.bold() && s.heading() == Heading::H2 && s.list() == List::Numbered
            }));
        doc.select(6, 8).unwrap();
        doc.set_bold(true).unwrap();
        doc.select(range.start, range.end).unwrap();
        doc.toggle_bold().unwrap();
        assert!(doc
            .characters()
            .filter(|(p, _, _)| range.contains(p))
            .all(|(_, _, s)| s.bold()));
    }

    #[test]
    fn model_operations_fit_a_small_native_sized_stack() {
        std::thread::Builder::new()
            .stack_size(32 * 1024)
            .spawn(|| {
                let mut doc = document();
                let full = vec![b'a'; CAPACITY];
                doc.import_txt(&full).unwrap();
                doc.select_all();
                doc.set_bold(true).unwrap();
                let record = encode(&doc);
                doc.insert("é").unwrap();
                doc.undo().unwrap();
                doc.redo().unwrap();
                doc.clear_history();
                doc.decode(&record).unwrap();
                doc.clear();
                assert!(doc.is_empty());
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
