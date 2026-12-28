//! Bounded, allocation-free Sheets model. CSV is deliberately inert text; native
//! files retain cell types and formulas. All row/column arguments are zero-based.
use crate::office_decimal::{self as decimal};
pub use crate::office_decimal::{Decimal, Number};
use core::ptr;

pub const ROWS: usize = 32;
pub const COLS: usize = 16;
pub const INPUT_LIMIT: usize = 96;
pub const HISTORY_LIMIT: usize = 8;
pub const DEPTH_LIMIT: usize = 32;
pub const RANGE_LIMIT: usize = 64;
const CELLS: usize = ROWS * COLS;
const MAGIC: &[u8] = b"MNSH\x01\x10\x20";
pub const NATIVE_CAPACITY: usize = MAGIC.len() + CELLS * (INPUT_LIMIT + 2);
pub const CSV_CAPACITY: usize = CELLS * (INPUT_LIMIT * 2 + 3);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Bounds,
    InputLimit,
    Syntax,
    Precision,
    MissingReference,
    Type,
    Cycle,
    Depth,
    DivideByZero,
    Overflow,
    InvalidNative,
    InvalidCsv,
    InvalidUtf8,
    OutputLimit,
    ClipboardEmpty,
    HistoryEmpty,
    RangeLimit,
}
impl Error {
    pub fn message(self) -> &'static str {
        match self {
            Self::Bounds => "#REF!",
            Self::InputLimit => "#INPUT!",
            Self::Syntax => "#SYNTAX!",
            Self::Precision => "#PRECISION!",
            Self::MissingReference => "#MISSING!",
            Self::Type => "#TYPE!",
            Self::Cycle => "#CYCLE!",
            Self::Depth => "#DEPTH!",
            Self::DivideByZero => "#DIV/0!",
            Self::Overflow => "#OVERFLOW!",
            Self::InvalidNative => "Invalid Sheets file",
            Self::InvalidCsv => "Invalid CSV",
            Self::InvalidUtf8 => "Invalid UTF-8",
            Self::OutputLimit => "Output buffer too small",
            Self::ClipboardEmpty => "Clipboard is empty",
            Self::HistoryEmpty => "No undo/redo history",
            Self::RangeLimit => "Range exceeds 64 cells",
        }
    }
}
impl From<decimal::Error> for Error {
    fn from(error: decimal::Error) -> Self {
        match error {
            decimal::Error::DivideByZero => Self::DivideByZero,
            decimal::Error::Overflow => Self::Overflow,
            decimal::Error::Precision => Self::Precision,
            decimal::Error::InvalidNumber => Self::Syntax,
            decimal::Error::OutputLimit => Self::OutputLimit,
        }
    }
}

pub fn address(text: &str) -> Result<(usize, usize), Error> {
    if text.len() > INPUT_LIMIT {
        return Err(Error::InputLimit);
    }
    let text = text.trim();
    let mut at = 0;
    let index = reference(text.as_bytes(), &mut at)?;
    if at != text.len() {
        return Err(Error::Syntax);
    }
    Ok((index / COLS, index % COLS))
}

fn reference(input: &[u8], at: &mut usize) -> Result<usize, Error> {
    let mut col = 0usize;
    let start = *at;
    while let Some(&b) = input.get(*at) {
        if !b.is_ascii_alphabetic() {
            break;
        }
        col = col
            .checked_mul(26)
            .and_then(|v| v.checked_add((b.to_ascii_uppercase() - b'A' + 1) as usize))
            .ok_or(Error::Bounds)?;
        *at += 1;
    }
    if *at == start {
        return Err(Error::Syntax);
    }
    let start = *at;
    let mut row = 0usize;
    while let Some(&b) = input.get(*at) {
        if !b.is_ascii_digit() {
            break;
        }
        row = row
            .checked_mul(10)
            .and_then(|v| v.checked_add((b - b'0') as usize))
            .ok_or(Error::Bounds)?;
        *at += 1;
    }
    if start == *at {
        return Err(Error::Syntax);
    }
    if row == 0 || col == 0 {
        return Err(Error::Bounds);
    }
    Sheets::index(row - 1, col - 1)
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellKind {
    Blank = 0,
    Text = 1,
    Number = 2,
    Formula = 3,
}
pub type Kind = CellKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    bytes: [u8; INPUT_LIMIT],
    len: u8,
    kind: CellKind,
}
impl Cell {
    const BLANK: Self = Self {
        bytes: [0; INPUT_LIMIT],
        len: 0,
        kind: CellKind::Blank,
    };
    pub fn input(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len as usize]).expect("validated cell")
    }
    pub fn kind(&self) -> CellKind {
        self.kind
    }
    fn new(input: &str, kind: CellKind) -> Result<Self, Error> {
        if input.len() > INPUT_LIMIT {
            return Err(Error::InputLimit);
        }
        let mut cell = Self::BLANK;
        cell.bytes[..input.len()].copy_from_slice(input.as_bytes());
        cell.len = input.len() as u8;
        cell.kind = kind;
        Ok(cell)
    }
    fn edited(input: &str) -> Result<Self, Error> {
        if input.len() > INPUT_LIMIT {
            return Err(Error::InputLimit);
        }
        let kind = if input.is_empty() {
            CellKind::Blank
        } else if input.starts_with('=') {
            CellKind::Formula
        } else if numeric_syntax(input) && !leading_zero(input) {
            Number::parse(input)?;
            CellKind::Number
        } else {
            CellKind::Text
        };
        Self::new(input, kind)
    }
}

fn numeric_syntax(input: &str) -> bool {
    let input = input.strip_prefix(['-', '+']).unwrap_or(input);
    let mut dot = false;
    let mut digit = false;
    for b in input.bytes() {
        if b.is_ascii_digit() {
            digit = true;
        } else if b == b'.' && !dot {
            dot = true;
        } else {
            return false;
        }
    }
    digit
}
fn leading_zero(input: &str) -> bool {
    let input = input.strip_prefix(['-', '+']).unwrap_or(input).as_bytes();
    input.len() > 1 && input[0] == b'0' && input[1].is_ascii_digit()
}

#[derive(Clone, Copy)]
struct Change {
    index: usize,
    before: Cell,
    after: Cell,
}
impl Change {
    const EMPTY: Self = Self {
        index: 0,
        before: Cell::BLANK,
        after: Cell::BLANK,
    };
}

#[derive(Clone, Copy)]
struct Batch {
    changes: [Change; RANGE_LIMIT],
    len: usize,
    before_revision: u64,
    after_revision: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellRange {
    pub top: usize,
    pub left: usize,
    pub bottom: usize,
    pub right: usize,
}
impl CellRange {
    pub fn new(row: usize, col: usize, other_row: usize, other_col: usize) -> Result<Self, Error> {
        Sheets::index(row, col)?;
        Sheets::index(other_row, other_col)?;
        Ok(Self {
            top: row.min(other_row),
            left: col.min(other_col),
            bottom: row.max(other_row),
            right: col.max(other_col),
        })
    }
    pub fn contains(self, row: usize, col: usize) -> bool {
        (self.top..=self.bottom).contains(&row) && (self.left..=self.right).contains(&col)
    }
    pub fn count(self) -> usize {
        (self.bottom - self.top + 1) * (self.right - self.left + 1)
    }
    fn validate(self) -> Result<Self, Error> {
        if self.top > self.bottom || self.left > self.right {
            return Err(Error::Bounds);
        }
        Sheets::index(self.top, self.left)?;
        Sheets::index(self.bottom, self.right)?;
        if self.count() > RANGE_LIMIT {
            return Err(Error::RangeLimit);
        }
        Ok(self)
    }
}

pub struct Sheets {
    cells: [Cell; CELLS],
    results: [Result<Number, Error>; CELLS],
    history: [Batch; HISTORY_LIMIT],
    history_len: usize,
    history_cursor: usize,
    revision: u64,
    next_revision: u64,
    saved_revision: u64,
    clipboard: [Cell; RANGE_LIMIT],
    clip_rows: usize,
    clip_cols: usize,
    pub dirty: bool,
}
pub type Sheet = Sheets;

impl Sheets {
    /// Initialize directly in native/static or heap storage, without a grid-sized
    /// stack temporary.
    ///
    /// # Safety
    /// `target` must be aligned, writable storage for one Sheets, exclusively
    /// owned by the caller. Do not create a reference until initialization ends.
    pub unsafe fn init_at(target: *mut Self) {
        let cells = ptr::addr_of_mut!((*target).cells).cast::<Cell>();
        let results = ptr::addr_of_mut!((*target).results).cast::<Result<Number, Error>>();
        for index in 0..CELLS {
            cells.add(index).write(Cell::BLANK);
            results.add(index).write(Err(Error::MissingReference));
        }
        let batches = ptr::addr_of_mut!((*target).history).cast::<Batch>();
        for index in 0..HISTORY_LIMIT {
            let batch = batches.add(index);
            let changes = ptr::addr_of_mut!((*batch).changes).cast::<Change>();
            for change in 0..RANGE_LIMIT {
                changes.add(change).write(Change::EMPTY);
            }
            ptr::addr_of_mut!((*batch).len).write(0);
            ptr::addr_of_mut!((*batch).before_revision).write(0);
            ptr::addr_of_mut!((*batch).after_revision).write(0);
        }
        ptr::addr_of_mut!((*target).history_len).write(0);
        ptr::addr_of_mut!((*target).history_cursor).write(0);
        ptr::addr_of_mut!((*target).revision).write(0);
        ptr::addr_of_mut!((*target).next_revision).write(1);
        ptr::addr_of_mut!((*target).saved_revision).write(0);
        let clipboard = ptr::addr_of_mut!((*target).clipboard).cast::<Cell>();
        for index in 0..RANGE_LIMIT {
            clipboard.add(index).write(Cell::BLANK);
        }
        ptr::addr_of_mut!((*target).clip_rows).write(0);
        ptr::addr_of_mut!((*target).clip_cols).write(0);
        ptr::addr_of_mut!((*target).dirty).write(false);
    }
    fn index(row: usize, col: usize) -> Result<usize, Error> {
        if row >= ROWS || col >= COLS {
            Err(Error::Bounds)
        } else {
            Ok(row * COLS + col)
        }
    }
    pub fn cell(&self, row: usize, col: usize) -> Result<&Cell, Error> {
        Ok(&self.cells[Self::index(row, col)?])
    }
    pub fn set(&mut self, row: usize, col: usize, input: &str) -> Result<(), Error> {
        let index = Self::index(row, col)?;
        let cell = Cell::edited(input)?;
        self.change(index, cell);
        Ok(())
    }
    pub fn copy_cell(&self, row: usize, col: usize) -> Result<Cell, Error> {
        Ok(self.cells[Self::index(row, col)?])
    }
    pub fn copy(&mut self, row: usize, col: usize) -> Result<(), Error> {
        self.copy_range(CellRange::new(row, col, row, col)?)
    }
    pub fn paste(&mut self, row: usize, col: usize) -> Result<(), Error> {
        Self::index(row, col)?;
        self.paste_range(row, col)
    }
    /// Paste an internal cell token without reclassifying or executing CSV text.
    pub fn paste_cell(&mut self, row: usize, col: usize, cell: &Cell) -> Result<(), Error> {
        let index = Self::index(row, col)?;
        self.change(index, *cell);
        Ok(())
    }
    fn change(&mut self, index: usize, cell: Cell) {
        if self.cells[index] == cell {
            return;
        }
        self.begin_batch();
        self.push_change(index, cell);
        self.finish_batch();
    }
    fn begin_batch(&mut self) {
        self.history_len = self.history_cursor;
        if self.history_len == HISTORY_LIMIT {
            self.history.copy_within(1..HISTORY_LIMIT, 0);
            self.history_len -= 1;
        }
        let next = self.new_revision();
        let batch = &mut self.history[self.history_len];
        batch.len = 0;
        batch.before_revision = self.revision;
        batch.after_revision = next;
    }
    fn push_change(&mut self, index: usize, cell: Cell) {
        if self.cells[index] == cell {
            return;
        }
        let batch = &mut self.history[self.history_len];
        batch.changes[batch.len] = Change {
            index,
            before: self.cells[index],
            after: cell,
        };
        batch.len += 1;
        self.cells[index] = cell;
    }
    fn finish_batch(&mut self) {
        self.revision = self.history[self.history_len].after_revision;
        self.history_len += 1;
        self.history_cursor = self.history_len;
        self.recalculate();
    }
    pub fn clipboard_shape(&self) -> Option<(usize, usize)> {
        (self.clip_rows != 0).then_some((self.clip_rows, self.clip_cols))
    }
    pub fn copy_range(&mut self, range: CellRange) -> Result<(), Error> {
        let range = range.validate()?;
        let mut at = 0;
        for row in range.top..=range.bottom {
            for col in range.left..=range.right {
                self.clipboard[at] = self.cells[row * COLS + col];
                at += 1;
            }
        }
        self.clip_rows = range.bottom - range.top + 1;
        self.clip_cols = range.right - range.left + 1;
        Ok(())
    }
    pub fn paste_range(&mut self, row: usize, col: usize) -> Result<(), Error> {
        Self::index(row, col)?;
        let (rows, cols) = self.clipboard_shape().ok_or(Error::ClipboardEmpty)?;
        if row + rows > ROWS || col + cols > COLS {
            return Err(Error::Bounds);
        }
        let different = (0..rows * cols)
            .any(|at| self.cells[(row + at / cols) * COLS + col + at % cols] != self.clipboard[at]);
        if !different {
            return Ok(());
        }
        self.begin_batch();
        for at in 0..rows * cols {
            self.push_change(
                (row + at / cols) * COLS + col + at % cols,
                self.clipboard[at],
            );
        }
        self.finish_batch();
        Ok(())
    }
    pub fn clear_range(&mut self, range: CellRange) -> Result<(), Error> {
        let range = range.validate()?;
        let different = (range.top..=range.bottom).any(|row| {
            (range.left..=range.right).any(|col| self.cells[row * COLS + col] != Cell::BLANK)
        });
        if !different {
            return Ok(());
        }
        self.begin_batch();
        for row in range.top..=range.bottom {
            for col in range.left..=range.right {
                self.push_change(row * COLS + col, Cell::BLANK);
            }
        }
        self.finish_batch();
        Ok(())
    }
    fn new_revision(&mut self) -> u64 {
        // Saturation would alias a save point. Exhaustion is unreachable in a
        // human-edited model; invalidate the save point if the counter wraps.
        let revision = self.next_revision;
        self.next_revision = self.next_revision.wrapping_add(1);
        if self.next_revision == 0 {
            self.saved_revision = u64::MAX;
        }
        revision
    }
    pub fn undo(&mut self) -> Result<(), Error> {
        if self.history_cursor == 0 {
            return Err(Error::HistoryEmpty);
        }
        self.history_cursor -= 1;
        let batch = &self.history[self.history_cursor];
        for change in &batch.changes[..batch.len] {
            self.cells[change.index] = change.before;
        }
        self.revision = batch.before_revision;
        self.recalculate();
        Ok(())
    }
    pub fn redo(&mut self) -> Result<(), Error> {
        if self.history_cursor == self.history_len {
            return Err(Error::HistoryEmpty);
        }
        let batch = &self.history[self.history_cursor];
        for change in &batch.changes[..batch.len] {
            self.cells[change.index] = change.after;
        }
        self.revision = batch.after_revision;
        self.history_cursor += 1;
        self.recalculate();
        Ok(())
    }
    pub fn dirty(&self) -> bool {
        self.dirty
    }
    pub fn mark_saved(&mut self) {
        self.saved_revision = self.revision;
        self.dirty = false;
    }
    /// Bulk replacement, like CSV import: clear history and mark dirty.
    pub fn clear(&mut self) {
        if self.cells.iter().all(|cell| cell.kind == CellKind::Blank) {
            return;
        }
        for cell in &mut self.cells {
            *cell = Cell::BLANK;
        }
        self.loaded(false);
    }
    pub fn evaluate(&self, row: usize, col: usize) -> Result<Number, Error> {
        self.results[Self::index(row, col)?]
    }
    pub fn format_into(&self, row: usize, col: usize, output: &mut [u8]) -> Result<usize, Error> {
        let index = Self::index(row, col)?;
        let cell = &self.cells[index];
        if matches!(cell.kind, CellKind::Blank | CellKind::Text) {
            return copy_output(cell.input().as_bytes(), output);
        }
        match self.results[index] {
            Ok(number) => Ok(number.format_into(output)?),
            Err(error) => copy_output(error.message().as_bytes(), output),
        }
    }
    pub fn display_into<'a>(
        &self,
        row: usize,
        col: usize,
        output: &'a mut [u8],
    ) -> Result<&'a str, Error> {
        let len = self.format_into(row, col, output)?;
        core::str::from_utf8(&output[..len]).map_err(|_| Error::InvalidUtf8)
    }
    pub fn recalculate(&mut self) {
        self.dirty = self.revision != self.saved_revision;
        // A fresh traversal per root makes depth errors independent of cache
        // order. With 512 cells, depth 32, and bounded input this remains finite.
        for index in 0..CELLS {
            let mut context = Evaluation {
                sheet: self,
                active: [false; CELLS],
                budget: 16_384,
            };
            let value = context.cell(index, 0);
            self.results[index] = value;
        }
    }
    /// Version 1: magic/version/dimensions, then 512 (kind, byte length, UTF-8)
    /// records in row-major order. No padding, trailing bytes, or unknown tags.
    pub fn encode_into(&self, output: &mut [u8]) -> Result<usize, Error> {
        let needed = MAGIC.len() + self.cells.iter().map(|c| 2 + c.len as usize).sum::<usize>();
        if output.len() < needed {
            return Err(Error::OutputLimit);
        }
        output[..MAGIC.len()].copy_from_slice(MAGIC);
        let mut at = MAGIC.len();
        for cell in &self.cells {
            output[at] = cell.kind as u8;
            output[at + 1] = cell.len;
            at += 2;
            let end = at + cell.len as usize;
            output[at..end].copy_from_slice(cell.input().as_bytes());
            at = end;
        }
        Ok(at)
    }
    /// Transactional: every record is validated before the first mutation.
    /// Successful loads establish a clean save point and discard edit history.
    pub fn decode(&mut self, input: &[u8]) -> Result<(), Error> {
        visit_native(input, |_, _| {})?;
        visit_native(input, |index, cell| self.cells[index] = cell)?;
        self.loaded(true);
        Ok(())
    }
    /// Transactional CSV replacement. Even `=SUM(A1:A2)` and `001` are text.
    /// Accept LF/CRLF records and quoted UTF-8, including embedded line breaks.
    pub fn import_csv(&mut self, input: &[u8]) -> Result<(), Error> {
        visit_csv(input, |_, _| {})?;
        for cell in &mut self.cells {
            *cell = Cell::BLANK;
        }
        visit_csv(input, |index, cell| self.cells[index] = cell)?;
        self.loaded(false);
        Ok(())
    }
    fn loaded(&mut self, saved: bool) {
        self.history_len = 0;
        self.history_cursor = 0;
        self.revision = self.new_revision();
        if saved {
            self.mark_saved();
        }
        self.recalculate();
    }
    /// Export raw inputs, never displayed/rounded results. CSV has no type
    /// metadata; reimport deliberately converts numbers/formulas to inert text.
    pub fn export_csv_into(&self, output: &mut [u8]) -> Result<usize, Error> {
        let needed = self
            .cells
            .iter()
            .map(|cell| 2 + cell.len as usize + cell.input().bytes().filter(|&b| b == b'"').count())
            .sum::<usize>()
            + CELLS;
        if output.len() < needed {
            return Err(Error::OutputLimit);
        }
        let mut at = 0;
        for (index, cell) in self.cells.iter().enumerate() {
            output[at] = b'"';
            at += 1;
            for byte in cell.input().bytes() {
                output[at] = byte;
                at += 1;
                if byte == b'"' {
                    output[at] = b'"';
                    at += 1;
                }
            }
            output[at] = b'"';
            at += 1;
            output[at] = if index % COLS == COLS - 1 {
                b'\n'
            } else {
                b','
            };
            at += 1;
        }
        Ok(at)
    }
    pub fn export_csv(&self, output: &mut [u8]) -> Result<usize, Error> {
        self.export_csv_into(output)
    }
}

fn copy_output(input: &[u8], output: &mut [u8]) -> Result<usize, Error> {
    if output.len() < input.len() {
        return Err(Error::OutputLimit);
    }
    output[..input.len()].copy_from_slice(input);
    Ok(input.len())
}

fn visit_native(input: &[u8], mut visit: impl FnMut(usize, Cell)) -> Result<(), Error> {
    if !input.starts_with(MAGIC) {
        return Err(Error::InvalidNative);
    }
    let mut at = MAGIC.len();
    for index in 0..CELLS {
        let header = input.get(at..at + 2).ok_or(Error::InvalidNative)?;
        let kind = match header[0] {
            0 => CellKind::Blank,
            1 => CellKind::Text,
            2 => CellKind::Number,
            3 => CellKind::Formula,
            _ => return Err(Error::InvalidNative),
        };
        let len = header[1] as usize;
        if len > INPUT_LIMIT {
            return Err(Error::InputLimit);
        }
        at += 2;
        let bytes = input.get(at..at + len).ok_or(Error::InvalidNative)?;
        let text = core::str::from_utf8(bytes).map_err(|_| Error::InvalidUtf8)?;
        match kind {
            CellKind::Blank if !text.is_empty() => return Err(Error::InvalidNative),
            CellKind::Text if text.is_empty() => return Err(Error::InvalidNative),
            CellKind::Number => {
                Number::parse(text).map_err(|_| Error::InvalidNative)?;
            }
            CellKind::Formula if !text.starts_with('=') => return Err(Error::InvalidNative),
            _ => {}
        }
        visit(index, Cell::new(text, kind)?);
        at += len;
    }
    if at != input.len() {
        return Err(Error::InvalidNative);
    }
    Ok(())
}

fn visit_csv(input: &[u8], mut visit: impl FnMut(usize, Cell)) -> Result<(), Error> {
    core::str::from_utf8(input).map_err(|_| Error::InvalidUtf8)?;
    if input.is_empty() {
        return Ok(());
    }
    let mut at = 0;
    let mut row = 0;
    let mut col = 0;
    loop {
        if row >= ROWS || col >= COLS {
            return Err(Error::Bounds);
        }
        let mut bytes = [0u8; INPUT_LIMIT];
        let mut len = 0;
        let quoted = input.get(at) == Some(&b'"');
        if quoted {
            at += 1;
            loop {
                let b = *input.get(at).ok_or(Error::InvalidCsv)?;
                at += 1;
                if b == b'"' {
                    if input.get(at) != Some(&b'"') {
                        break;
                    }
                    at += 1;
                }
                if len == INPUT_LIMIT {
                    return Err(Error::InputLimit);
                }
                bytes[len] = b;
                len += 1;
            }
        } else {
            while let Some(&b) = input.get(at) {
                if matches!(b, b',' | b'\r' | b'\n') {
                    break;
                }
                if b == b'"' {
                    return Err(Error::InvalidCsv);
                }
                if len == INPUT_LIMIT {
                    return Err(Error::InputLimit);
                }
                bytes[len] = b;
                len += 1;
                at += 1;
            }
        }
        let text = core::str::from_utf8(&bytes[..len]).map_err(|_| Error::InvalidUtf8)?;
        visit(
            row * COLS + col,
            Cell::new(
                text,
                if text.is_empty() {
                    CellKind::Blank
                } else {
                    CellKind::Text
                },
            )?,
        );
        match input.get(at) {
            None => break,
            Some(b',') => {
                col += 1;
                at += 1;
            }
            Some(b'\n') => {
                row += 1;
                col = 0;
                at += 1;
                if at == input.len() {
                    break;
                }
            }
            Some(b'\r') if input.get(at + 1) == Some(&b'\n') => {
                row += 1;
                col = 0;
                at += 2;
                if at == input.len() {
                    break;
                }
            }
            _ => return Err(Error::InvalidCsv),
        }
    }
    Ok(())
}

struct Evaluation<'a> {
    sheet: &'a Sheets,
    active: [bool; CELLS],
    budget: usize,
}
impl Evaluation<'_> {
    fn spend(&mut self) -> Result<(), Error> {
        if self.budget == 0 {
            return Err(Error::Depth);
        }
        self.budget -= 1;
        Ok(())
    }
    fn cell(&mut self, index: usize, depth: usize) -> Result<Number, Error> {
        self.spend()?;
        if self.active[index] {
            return Err(Error::Cycle);
        }
        if depth >= DEPTH_LIMIT {
            return Err(Error::Depth);
        }
        let cell = &self.sheet.cells[index];
        match cell.kind {
            CellKind::Blank => Err(Error::MissingReference),
            CellKind::Text => Err(Error::Type),
            CellKind::Number => Ok(Number::parse(cell.input())?),
            CellKind::Formula => {
                // Input is at most 96 bytes. Copying it avoids borrowing the
                // sheet through the mutable traversal context.
                let input = *cell;
                self.active[index] = true;
                let result = Parser {
                    input: input.input().as_bytes(),
                    at: 1,
                    context: self,
                }
                .complete(depth + 1);
                self.active[index] = false;
                result
            }
        }
    }
}

struct Parser<'a, 'b, 'c> {
    input: &'a [u8],
    at: usize,
    context: &'b mut Evaluation<'c>,
}
impl Parser<'_, '_, '_> {
    fn whitespace(&mut self) {
        while self.input.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }
    fn take(&mut self, byte: u8) -> bool {
        self.whitespace();
        if self.input.get(self.at) == Some(&byte) {
            self.at += 1;
            true
        } else {
            false
        }
    }
    fn complete(&mut self, depth: usize) -> Result<Number, Error> {
        let number = self.expression(depth)?;
        self.whitespace();
        if self.at != self.input.len() {
            return Err(Error::Syntax);
        }
        Ok(number)
    }
    fn expression(&mut self, depth: usize) -> Result<Number, Error> {
        let mut value = self.term(depth)?;
        loop {
            self.whitespace();
            let op = self.input.get(self.at).copied();
            if !matches!(op, Some(b'+' | b'-')) {
                break;
            }
            self.at += 1;
            value = value.binary(op.unwrap(), self.term(depth)?)?;
        }
        Ok(value)
    }
    fn term(&mut self, depth: usize) -> Result<Number, Error> {
        let mut value = self.atom(depth)?;
        loop {
            self.whitespace();
            let op = self.input.get(self.at).copied();
            if !matches!(op, Some(b'*' | b'/')) {
                break;
            }
            self.at += 1;
            value = value.binary(op.unwrap(), self.atom(depth)?)?;
        }
        Ok(value)
    }
    fn atom(&mut self, depth: usize) -> Result<Number, Error> {
        self.context.spend()?;
        if depth >= DEPTH_LIMIT {
            return Err(Error::Depth);
        }
        self.whitespace();
        if self.take(b'+') {
            return self.atom(depth + 1);
        }
        if self.take(b'-') {
            let mut value = self.atom(depth + 1)?;
            value.value = -value.value;
            return Ok(value);
        }
        if self.take(b'(') {
            let value = self.expression(depth + 1)?;
            if !self.take(b')') {
                return Err(Error::Syntax);
            }
            return Ok(value);
        }
        self.whitespace();
        let start = self.at;
        if self.input.get(self.at).is_some_and(u8::is_ascii_alphabetic) {
            while self.input.get(self.at).is_some_and(u8::is_ascii_alphabetic) {
                self.at += 1;
            }
            let name_end = self.at;
            if self.take(b'(') {
                return self.function(start, name_end, depth + 1);
            }
            self.at = start;
            let index = self.reference()?;
            return self.context.cell(index, depth);
        }
        while self
            .input
            .get(self.at)
            .is_some_and(|b| b.is_ascii_digit() || *b == b'.')
        {
            self.at += 1;
        }
        if start == self.at {
            return Err(Error::Syntax);
        }
        let text = core::str::from_utf8(&self.input[start..self.at]).map_err(|_| Error::Syntax)?;
        Ok(Number::parse(text)?)
    }
    fn reference(&mut self) -> Result<usize, Error> {
        self.whitespace();
        reference(self.input, &mut self.at)
    }
    fn function(&mut self, start: usize, end: usize, depth: usize) -> Result<Number, Error> {
        if depth >= DEPTH_LIMIT {
            return Err(Error::Depth);
        }
        let name = &self.input[start..end];
        let mode = if name.eq_ignore_ascii_case(b"SUM") {
            0
        } else if name.eq_ignore_ascii_case(b"AVERAGE") {
            1
        } else if name.eq_ignore_ascii_case(b"MIN") {
            2
        } else if name.eq_ignore_ascii_case(b"MAX") {
            3
        } else {
            return Err(Error::Syntax);
        };
        let mut total = 0i128;
        let mut extreme = Number::ZERO;
        let mut rounded = false;
        let mut count = 0i128;
        loop {
            self.whitespace();
            // A range is a distinct argument; ordinary references/expressions
            // are reparsed only when no colon follows.
            let saved = self.at;
            let first = if self.input.get(self.at).is_some_and(u8::is_ascii_alphabetic) {
                self.reference().ok()
            } else {
                None
            };
            let range = first.is_some() && self.take(b':');
            if range {
                let first = first.unwrap();
                let last = self.reference()?;
                let (r1, c1) = (first / COLS, first % COLS);
                let (r2, c2) = (last / COLS, last % COLS);
                if r1 > r2 || c1 > c2 {
                    return Err(Error::Bounds);
                }
                for row in r1..=r2 {
                    for col in c1..=c2 {
                        let index = row * COLS + col;
                        if self.context.sheet.cells[index].kind == CellKind::Blank {
                            self.context.spend()?;
                            continue;
                        }
                        let value = self.context.cell(index, depth)?;
                        accumulate(
                            value,
                            &mut total,
                            &mut extreme,
                            &mut rounded,
                            &mut count,
                            mode,
                        );
                    }
                }
            } else {
                self.at = saved;
                let value = self.expression(depth)?;
                accumulate(
                    value,
                    &mut total,
                    &mut extreme,
                    &mut rounded,
                    &mut count,
                    mode,
                );
            }
            if self.take(b')') {
                break;
            }
            if !self.take(b',') {
                return Err(Error::Syntax);
            }
        }
        let (value, loss) = match mode {
            0 => (decimal::bounded(total)?, false),
            1 => decimal::quotient(total, count)?,
            _ => (extreme.value, false),
        };
        Ok(Number {
            value,
            rounded: rounded || loss,
        })
    }
}

fn accumulate(
    value: Number,
    total: &mut i128,
    extreme: &mut Number,
    rounded: &mut bool,
    count: &mut i128,
    mode: u8,
) {
    *total += i128::from(value.value);
    if *count == 0
        || (mode == 2 && value.value < extreme.value)
        || (mode == 3 && value.value > extreme.value)
    {
        *extreme = value;
    }
    *rounded |= value.rounded;
    *count += 1;
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::{boxed::Box, vec};

    fn sheet() -> Box<Sheets> {
        let mut storage = Box::<Sheets>::new_uninit();
        unsafe {
            Sheets::init_at(storage.as_mut_ptr());
            storage.assume_init()
        }
    }
    fn text(sheet: &Sheets, row: usize, col: usize) -> std::string::String {
        let mut output = [0; INPUT_LIMIT];
        let len = sheet.format_into(row, col, &mut output).unwrap();
        std::string::String::from_utf8(output[..len].to_vec()).unwrap()
    }
    #[test]
    fn rectangular_copy_clear_and_paste_preserve_types_and_grouped_undo() {
        let mut s = sheet();
        s.import_csv(b"001,=1+1\n").unwrap();
        s.set(1, 0, "3").unwrap();
        s.set(1, 1, "=A2*2").unwrap();
        s.mark_saved();
        let mut original = vec![0; NATIVE_CAPACITY];
        let len = s.encode_into(&mut original).unwrap();
        original.truncate(len);
        let source = CellRange::new(0, 0, 1, 1).unwrap();
        s.copy_range(source).unwrap();
        s.paste_range(4, 4).unwrap();
        assert_eq!(s.cell(4, 4).unwrap().kind(), CellKind::Text);
        assert_eq!(s.cell(4, 5).unwrap().kind(), CellKind::Text);
        assert_eq!(s.cell(4, 5).unwrap().input(), "=1+1");
        assert_eq!(text(&s, 5, 5), "6");
        s.undo().unwrap();
        let mut restored = vec![0; NATIVE_CAPACITY];
        let len = s.encode_into(&mut restored).unwrap();
        restored.truncate(len);
        assert_eq!(restored, original);
        assert!(!s.dirty);
        s.redo().unwrap();
        s.clear_range(CellRange::new(4, 4, 5, 5).unwrap()).unwrap();
        assert_eq!(text(&s, 5, 5), "");
        s.undo().unwrap();
        assert_eq!(text(&s, 5, 5), "6");
        s.undo().unwrap();
        assert_eq!(text(&s, 5, 5), "");
        assert!(!s.dirty);
    }
    #[test]
    fn sixty_four_cell_operations_reject_large_or_outside_ranges_transactionally() {
        let mut s = sheet();
        for row in 0..8 {
            for col in 0..8 {
                s.set(row, col, "2").unwrap();
            }
        }
        s.mark_saved();
        s.copy_range(CellRange::new(0, 0, 7, 7).unwrap()).unwrap();
        s.paste_range(16, 8).unwrap();
        for row in 16..24 {
            for col in 8..16 {
                assert_eq!(text(&s, row, col), "2");
            }
        }
        s.undo().unwrap();
        assert!(!s.dirty);
        s.redo().unwrap();
        let mut before = vec![0; NATIVE_CAPACITY];
        let len = s.encode_into(&mut before).unwrap();
        before.truncate(len);
        let whole = CellRange::new(0, 0, ROWS - 1, COLS - 1).unwrap();
        assert_eq!(s.copy_range(whole), Err(Error::RangeLimit));
        assert_eq!(s.clipboard_shape(), Some((8, 8)));
        assert_eq!(s.clear_range(whole), Err(Error::RangeLimit));
        assert_eq!(s.paste_range(31, 15), Err(Error::Bounds));
        let mut after = vec![0; NATIVE_CAPACITY];
        let len = s.encode_into(&mut after).unwrap();
        after.truncate(len);
        assert_eq!(after, before);
        s.undo().unwrap();
        assert!(!s.dirty);
    }
    #[test]
    fn precedence_references_recalculation_and_ranges() {
        let mut s = sheet();
        s.set(0, 0, "2").unwrap();
        s.set(1, 0, "4").unwrap();
        s.set(0, 1, "=A1+A2*3").unwrap();
        assert_eq!(text(&s, 0, 1), "14");
        s.set(0, 0, "3").unwrap();
        assert_eq!(text(&s, 0, 1), "15");
        for (formula, expected) in [
            ("=SUM(A1:A2)", "7"),
            ("=AVERAGE(A1:A2)", "3.5"),
            ("=MIN(A1:A2)", "3"),
            ("=MAX(A1:A2)", "4"),
            ("=-(A1+2)*+A2", "-20"),
            ("=SUM(A1:A2,2*3,MIN(A1:A2))", "16"),
        ] {
            s.set(0, 1, formula).unwrap();
            assert_eq!(text(&s, 0, 1), expected, "{formula}");
        }
        s.set(1, 1, "5").unwrap();
        s.set(0, 1, "1").unwrap();
        s.set(0, 2, "=sum(a1:b2)").unwrap();
        assert_eq!(text(&s, 0, 2), "13");
    }
    #[test]
    fn range_functions_skip_blank_cells_without_coercing_text_or_direct_references() {
        let mut s = sheet();
        s.set(0, 0, "-5").unwrap();
        s.set(2, 0, "-1").unwrap();
        for (formula, expected) in [
            ("=SUM(A1:A3)", "-6"),
            ("=AVERAGE(A1:A3)", "-3"),
            ("=MIN(A1:A3)", "-5"),
            ("=MAX(A1:A3)", "-1"),
            ("=SUM(D1:D2)", "0"),
            ("=MIN(D1:D2)", "0"),
            ("=MAX(D1:D2)", "0"),
        ] {
            s.set(0, 1, formula).unwrap();
            assert_eq!(text(&s, 0, 1), expected, "{formula}");
        }
        s.set(0, 1, "=AVERAGE(D1:D2)").unwrap();
        assert_eq!(s.evaluate(0, 1), Err(Error::DivideByZero));
        s.set(0, 1, "=A2").unwrap();
        assert_eq!(s.evaluate(0, 1), Err(Error::MissingReference));
        s.set(1, 0, "hello").unwrap();
        s.set(0, 1, "=SUM(A1:A3)").unwrap();
        assert_eq!(s.evaluate(0, 1), Err(Error::Type));
    }
    #[test]
    fn explicit_errors_no_text_or_blank_zero_fallback() {
        let mut s = sheet();
        for (formula, error) in [
            ("=A1", Error::Cycle),
            ("=A2", Error::MissingReference),
            ("=Q1", Error::Bounds),
            ("=A0", Error::Bounds),
            ("=1/0", Error::DivideByZero),
            ("=999999999+1", Error::Overflow),
            ("=1.0000001", Error::Precision),
            ("=2+", Error::Syntax),
            ("=SUM()", Error::Syntax),
            ("=SUM(A2:A1)", Error::Bounds),
            ("=NOPE(1)", Error::Syntax),
            ("=1 2", Error::Syntax),
        ] {
            s.set(0, 0, formula).unwrap();
            assert_eq!(s.evaluate(0, 0), Err(error), "{formula}");
            assert_eq!(text(&s, 0, 0), error.message());
        }
        s.set(1, 0, "hello").unwrap();
        s.set(0, 0, "=A2*0").unwrap();
        assert_eq!(s.evaluate(0, 0), Err(Error::Type));
        s.set(0, 0, "=SUM(A2:A3)").unwrap();
        assert_eq!(s.evaluate(0, 0), Err(Error::Type));
        s.set(0, 0, "=B1").unwrap();
        s.set(0, 1, "=A1").unwrap();
        assert_eq!(s.evaluate(0, 0), Err(Error::Cycle));
        assert_eq!(s.evaluate(0, 1), Err(Error::Cycle));
        s.set(0, 1, "7").unwrap();
        assert_eq!(text(&s, 0, 0), "7");
    }
    #[test]
    fn decimal_precision_ties_and_rounding_propagation() {
        let mut s = sheet();
        for (formula, expected) in [
            ("=0.1+0.2", "0.3"),
            ("=1/3", "~0.333333"),
            ("=-0.000001/2", "~-0.000001"),
            ("=0.000001/3", "~0"),
            ("=(1/3)*0", "~0"),
            ("=AVERAGE(0,0.000001)", "~0.000001"),
            ("=999999999.999999", "999999999.999999"),
        ] {
            s.set(0, 0, formula).unwrap();
            assert_eq!(text(&s, 0, 0), expected);
        }
        s.set(0, 1, "=A1").unwrap();
        s.set(0, 0, "=1/3").unwrap();
        assert!(s.evaluate(0, 1).unwrap().rounded);
        assert_eq!(s.set(0, 0, "0.0000001"), Err(Error::Precision));
        assert_eq!(s.set(0, 0, "1000000000"), Err(Error::Overflow));
        assert_eq!(s.cell(0, 0).unwrap().input(), "=1/3");
    }
    #[test]
    fn input_limits_copy_types_and_history_save_points() {
        let mut s = sheet();
        s.set(0, 0, "001").unwrap();
        assert_eq!(s.cell(0, 0).unwrap().kind(), CellKind::Text);
        s.mark_saved();
        let unicode = "é".repeat(48);
        s.set(0, 0, &unicode).unwrap();
        assert_eq!(s.set(0, 0, &"é".repeat(49)), Err(Error::InputLimit));
        assert_eq!(s.set(ROWS, 0, "1"), Err(Error::Bounds));
        s.copy(0, 0).unwrap();
        s.paste(0, 1).unwrap();
        assert_eq!(s.cell(0, 1).unwrap().input(), unicode);
        assert!(s.undo().is_ok());
        assert!(s.undo().is_ok());
        assert!(!s.dirty());
        assert!(s.redo().is_ok());
        assert!(s.dirty());
        s.set(0, 0, "=1+2").unwrap();
        assert!(s.redo().is_err());
        s.copy(0, 0).unwrap();
        s.paste(1, 0).unwrap();
        assert_eq!(s.cell(1, 0).unwrap().kind(), CellKind::Formula);
        assert_eq!(text(&s, 1, 0), "3");
        for n in 0..10 {
            s.set(2, 0, &std::format!("{n}")).unwrap();
        }
        for _ in 0..HISTORY_LIMIT {
            assert!(s.undo().is_ok());
        }
        assert!(s.undo().is_err());
    }
    #[test]
    fn native_roundtrip_and_strict_transactional_failures() {
        let mut s = sheet();
        s.import_csv(b"001,=1+2\n").unwrap();
        s.set(1, 0, "0.25").unwrap();
        s.set(1, 1, "=A2*2").unwrap();
        s.set(2, 0, "héllo,\n\"x\"").unwrap();
        let mut data = vec![0; NATIVE_CAPACITY];
        let len = s.encode_into(&mut data).unwrap();
        data.truncate(len);
        let mut loaded = sheet();
        loaded.decode(&data).unwrap();
        assert!(!loaded.dirty());
        for row in 0..ROWS {
            for col in 0..COLS {
                assert_eq!(s.cell(row, col), loaded.cell(row, col));
            }
        }
        assert_eq!(text(&loaded, 1, 1), "0.5");
        loaded.set(3, 0, "sentinel").unwrap();
        for bad in [
            vec![],
            data[..len - 1].to_vec(),
            {
                let mut bad = data.clone();
                bad.push(0);
                bad
            },
            {
                let mut bad = data.clone();
                bad[4] = 2;
                bad
            },
            {
                let mut bad = data.clone();
                bad[MAGIC.len()] = 99;
                bad
            },
            {
                let mut bad = data.clone();
                bad[MAGIC.len() + 2] = 0xff;
                bad
            },
        ] {
            assert!(loaded.decode(&bad).is_err());
            assert_eq!(loaded.cell(3, 0).unwrap().input(), "sentinel");
            assert!(loaded.dirty());
        }
        assert!(loaded.undo().is_ok());
        assert_eq!(loaded.cell(3, 0).unwrap().kind(), CellKind::Blank);
        assert!(!loaded.dirty());
        let mut short = [42; 8];
        assert_eq!(s.encode_into(&mut short), Err(Error::OutputLimit));
        assert_eq!(short, [42; 8]);
    }
    #[test]
    fn csv_quoted_utf8_inert_roundtrip_and_transactional_rejection() {
        let mut s = sheet();
        s.import_csv("001,=A1+1,\"héllo, \"\"世界\"\"\nnext\"\r\n,,last\r\n".as_bytes())
            .unwrap();
        assert_eq!(s.cell(0, 0).unwrap().input(), "001");
        assert_eq!(s.cell(0, 1).unwrap().kind(), CellKind::Text);
        assert_eq!(s.evaluate(0, 1), Err(Error::Type));
        assert_eq!(s.cell(0, 2).unwrap().input(), "héllo, \"世界\"\nnext");
        s.copy(0, 1).unwrap();
        s.paste(2, 0).unwrap();
        assert_eq!(s.cell(2, 0).unwrap().kind(), CellKind::Text);
        let mut csv = vec![0; CSV_CAPACITY];
        let len = s.export_csv_into(&mut csv).unwrap();
        let mut loaded = sheet();
        loaded.import_csv(&csv[..len]).unwrap();
        for row in 0..ROWS {
            for col in 0..COLS {
                assert_eq!(s.cell(row, col), loaded.cell(row, col));
            }
        }
        let malformed: &[&[u8]] = &[
            b"\"unterminated",
            b"ab\"c",
            b"\"ok\"junk",
            b"\"ok\" \"bad\"",
            b"ok\rwrong",
            b"\xff",
            b"a,\xff",
        ];
        s.mark_saved();
        for input in malformed {
            assert!(s.import_csv(input).is_err(), "{input:?}");
            assert_eq!(s.cell(0, 0).unwrap().input(), "001");
            assert!(!s.dirty());
        }
        assert_eq!(
            s.import_csv("a,".repeat(COLS).as_bytes()),
            Err(Error::Bounds)
        );
        assert_eq!(
            s.import_csv("\n".repeat(ROWS + 1).as_bytes()),
            Err(Error::Bounds)
        );
        assert_eq!(
            s.import_csv("x".repeat(INPUT_LIMIT + 1).as_bytes()),
            Err(Error::InputLimit)
        );
        s.import_csv(b"a,").unwrap();
        assert_eq!(s.cell(0, 1).unwrap().kind(), CellKind::Blank);
        assert!(s.dirty());
        s.import_csv(b"").unwrap();
        assert_eq!(s.cell(0, 0).unwrap().kind(), CellKind::Blank);
    }
    #[test]
    fn bulk_clear_export_inputs_and_output_limits() {
        let mut s: Box<Sheet> = sheet();
        s.set(0, 0, "=1/3").unwrap();
        s.set(0, 1, "001").unwrap();
        let number: Decimal = s.evaluate(0, 0).unwrap();
        assert!(number.rounded);
        let mut small = [42; 8];
        assert_eq!(s.export_csv(&mut small), Err(Error::OutputLimit));
        assert_eq!(small, [42; 8]);
        assert_eq!(s.format_into(0, 0, &mut []), Err(Error::OutputLimit));
        let mut csv = vec![0; CSV_CAPACITY];
        let len = s.export_csv(&mut csv).unwrap();
        s.import_csv(&csv[..len]).unwrap();
        assert_eq!(s.cell(0, 0).unwrap().kind(), Kind::Text);
        assert_eq!(s.cell(0, 0).unwrap().input(), "=1/3");
        assert_eq!(s.cell(0, 1).unwrap().input(), "001");
        assert_eq!(s.evaluate(0, 0), Err(Error::Type));
        s.mark_saved();
        s.clear();
        assert!(s.dirty());
        assert_eq!(s.cell(0, 0).unwrap().kind(), CellKind::Blank);
        assert!(s.undo().is_err());
        s.mark_saved();
        s.clear();
        assert!(!s.dirty());
    }
    #[test]
    fn ui_borrowed_display_clipboard_and_public_dirty() {
        let mut s = sheet();
        assert!(!s.dirty);
        assert_eq!(s.cell(ROWS, 0), Err(Error::Bounds));
        assert_eq!(s.paste(0, 0), Err(Error::ClipboardEmpty));
        s.import_csv(b"=1/3,001").unwrap();
        s.mark_saved();
        s.copy(0, 0).unwrap();
        assert!(!s.dirty);
        assert_eq!(s.copy(ROWS, 0), Err(Error::Bounds));
        s.paste(1, 0).unwrap();
        assert!(s.dirty);
        let mut output = [0; INPUT_LIMIT];
        assert_eq!(s.display_into(1, 0, &mut output), Ok("=1/3"));
        assert_eq!(s.evaluate(1, 0), Err(Error::Type));
        s.undo().unwrap();
        assert!(!s.dirty);
        s.redo().unwrap();
        assert!(s.dirty);
        s.set(1, 0, "=1/3").unwrap();
        assert_eq!(s.display_into(1, 0, &mut output), Ok("~0.333333"));
        s.copy(1, 0).unwrap();
        s.paste(2, 0).unwrap();
        assert_eq!(s.cell(2, 0).unwrap().kind(), CellKind::Formula);
        s.set(2, 0, "=1/0").unwrap();
        assert_eq!(s.display_into(2, 0, &mut output), Ok("#DIV/0!"));
        assert_eq!(s.display_into(2, 0, &mut []), Err(Error::OutputLimit));
    }
    #[test]
    fn late_native_and_csv_errors_preserve_entire_model_and_history() {
        let mut s = sheet();
        s.set(0, 0, "old").unwrap();
        s.mark_saved();
        s.set(31, 15, "=1+2").unwrap();
        let mut original = vec![0; NATIVE_CAPACITY];
        let len = s.encode_into(&mut original).unwrap();
        original.truncate(len);
        let mut bad = original.clone();
        // A text tag is valid for a formula's raw input, but a blank tag is not.
        let last = len - 2 - s.cell(31, 15).unwrap().input().len();
        bad[last] = CellKind::Blank as u8;
        assert_eq!(s.decode(&bad), Err(Error::InvalidNative));
        assert!(s.import_csv(b"new,new\n\"late malformed").is_err());
        let mut current = vec![0; NATIVE_CAPACITY];
        let current_len = s.encode_into(&mut current).unwrap();
        assert_eq!(&current[..current_len], original.as_slice());
        assert!(s.dirty());
        assert!(s.undo().is_ok());
        assert!(!s.dirty());
        assert_eq!(s.cell(0, 0).unwrap().input(), "old");
        assert!(s.redo().is_ok());
        assert_eq!(text(&s, 31, 15), "3");
    }
    #[test]
    fn native_64k_stack_and_exponential_dependencies_are_bounded() {
        std::thread::Builder::new()
            .stack_size(64 * 1024)
            .spawn(|| {
                let mut s = sheet();
                for row in 0..ROWS - 1 {
                    s.set(row, 0, &std::format!("=A{0}+A{0}", row + 2)).unwrap();
                }
                s.set(ROWS - 1, 0, "1").unwrap();
                assert_eq!(s.evaluate(0, 0), Err(Error::Depth));
                assert_eq!(text(&s, ROWS - 2, 0), "2");
                let deep = std::format!("={}1{}", "(".repeat(32), ")".repeat(32));
                s.set(0, 1, &deep).unwrap();
                assert_eq!(s.evaluate(0, 1), Err(Error::Depth));
                s.clear();
                assert_eq!(s.evaluate(0, 0), Err(Error::MissingReference));
            })
            .unwrap()
            .join()
            .unwrap();
    }
    #[test]
    fn depth_and_traversal_are_bounded_without_poisoning_other_cells() {
        let mut s = sheet();
        let deep = std::format!("={}1{}", "(".repeat(32), ")".repeat(32));
        s.set(0, 0, &deep).unwrap();
        assert_eq!(s.evaluate(0, 0), Err(Error::Depth));
        for row in 0..ROWS - 1 {
            s.set(row, 1, &std::format!("=B{}", row + 2)).unwrap();
        }
        s.set(ROWS - 1, 1, "1").unwrap();
        assert_eq!(
            s.evaluate(0, 1),
            Ok(Number {
                value: decimal::SCALE,
                rounded: false
            })
        );
        s.set(ROWS - 1, 1, "=C32").unwrap();
        s.set(ROWS - 1, 2, "1").unwrap();
        assert_eq!(s.evaluate(0, 1), Err(Error::Depth));
        assert_eq!(text(&s, ROWS - 1, 1), "1");
        s.set(0, 2, "9").unwrap();
        assert_eq!(text(&s, 0, 2), "9");
    }
}
