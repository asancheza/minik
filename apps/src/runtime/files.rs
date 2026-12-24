use super::*;

fn filename(args: &str) -> Result<&str> {
    if args.is_empty() || args.split_whitespace().count() != 1 {
        return Err("supply exactly one absolute filename".into());
    }
    absolute(args)?;
    Ok(args)
}

fn row_start(bytes: &[u8], row: usize) -> usize {
    let mut start = 0;
    for _ in 0..row {
        match bytes[start..].iter().position(|b| *b == b'\n') {
            Some(end) => start += end + 1,
            None => return bytes.len(),
        }
    }
    start
}

fn clipped(out: &mut impl Write, bytes: &[u8]) -> fmt::Result {
    let mut width = 0;
    for &byte in bytes {
        let n = match byte {
            b'\t' => 4,
            0x20..=0x7e => 1,
            _ => 4,
        };
        if width + n > 72 {
            break;
        }
        safe(out, &[byte])?;
        width += n;
    }
    Ok(())
}

fn document_frame(
    document: &Document,
    title: &str,
    status: &str,
    top: usize,
    horizontal: usize,
    cursor: bool,
) -> Result {
    let mut out = Buffer::<4096>::default();
    out.write_str("\x1b[H")?;
    clipped(&mut out, title.as_bytes())?;
    line(
        &mut out,
        format_args!(
            " | {} | {} bytes",
            if document.dirty { "MODIFIED" } else { "clean" },
            document.len
        ),
    )?;
    let bytes = &document.bytes[..document.len];
    let mut start = row_start(bytes, top);
    for _ in 0..19 {
        let len = bytes[start..]
            .iter()
            .position(|b| *b == b'\n')
            .unwrap_or(bytes.len() - start);
        let begin = start + horizontal.min(len);
        clipped(&mut out, &bytes[begin..start + len])?;
        line(&mut out, format_args!(""))?;
        start = (start + len + 1).min(bytes.len());
    }
    line(&mut out, format_args!("{status}"))?;
    line(
        &mut out,
        format_args!(
            "{}",
            if cursor {
                "Ctrl-S save | Ctrl-Q/Ctrl-C quit (confirm if modified) | arrows | Ctrl-D delete"
            } else {
                "j/k vertical h/l horizontal | Space/b page | g/G | / search n next | q quit"
            }
        ),
    )?;
    if cursor {
        let row = bytes[..document.cursor]
            .iter()
            .filter(|b| **b == b'\n')
            .count();
        let col = document.cursor - document.line_start();
        // Tabs are rendered as four spaces; count their display width.
        let start = document.line_start() + horizontal.min(col);
        let visual = bytes[start..document.cursor]
            .iter()
            .map(|b| if *b == b'\t' { 4 } else { 1 })
            .sum::<usize>();
        write!(
            out,
            "\x1b[{};{}H\x1b[?25h",
            row - top + 2,
            visual.min(70) + 1
        )?;
    } else {
        out.write_str("\x1b[?25l")?;
    }
    frame(&out)
}

pub fn edit(args: &str) -> Result {
    let path = filename(args)?;
    let mut document = Document::default();
    load(path, &mut document, true)?;
    if !crate::document::supported(&document.bytes[..document.len]) {
        return Err("editor supports ASCII, LF and tab only; original file unchanged".into());
    }
    let _screen = console()?;
    let mut keys = Keys::default();
    let mut status = Buffer::<192>::default();
    let mut confirm = false;
    loop {
        let row = document.bytes[..document.cursor]
            .iter()
            .filter(|b| **b == b'\n')
            .count();
        let column = document.cursor - document.line_start();
        let mut horizontal = column.saturating_sub(60);
        while document.bytes[document.line_start() + horizontal..document.cursor]
            .iter()
            .map(|b| if *b == b'\t' { 4 } else { 1 })
            .sum::<usize>()
            > 60
        {
            horizontal += 1;
        }
        document_frame(
            &document,
            path,
            status.text(),
            row.saturating_sub(18),
            horizontal,
            true,
        )?;
        let key = next_key(&mut keys)?;
        if matches!(key, Key::Byte(17 | 3)) {
            if !document.dirty || confirm {
                break;
            }
            status.clear();
            status.write_str(
                "UNSAVED: Ctrl-Q/Ctrl-C again discards changes; any other key cancels",
            )?;
            confirm = true;
            continue;
        }
        confirm = false;
        status.clear();
        match key {
            Key::Byte(19) => status_error(&mut status, save(path, &mut document)),
            Key::Left => document.cursor = document.cursor.saturating_sub(1),
            Key::Right => document.cursor = (document.cursor + 1).min(document.len),
            Key::Up => document.vertical(false),
            Key::Down => document.vertical(true),
            Key::Byte(1) => document.cursor = document.line_start(),
            Key::Byte(5) => {
                document.cursor += document.bytes[document.cursor..document.len]
                    .iter()
                    .position(|b| *b == b'\n')
                    .unwrap_or(document.len - document.cursor);
            }
            Key::Byte(8 | 127) => document.backspace(),
            Key::Byte(4) => document.delete(),
            Key::Byte(byte @ (b'\r' | b'\n' | b'\t' | 0x20..=0x7e)) => {
                if !document.insert(if byte == b'\r' { b'\n' } else { byte }) {
                    status.write_str("FULL: 8192-byte limit; input rejected, buffer retained")?;
                }
            }
            Key::Byte(0x80..=0xff) => {
                status.write_str("Unsupported non-ASCII input rejected; buffer unchanged")?;
            }
            _ => {}
        }
    }
    Ok(())
}

pub fn less(args: &str) -> Result {
    let path = filename(args)?;
    let mut document = Document::default();
    load(path, &mut document, false)?;
    let _screen = console()?;
    let bytes = &document.bytes[..document.len];
    let lines = bytes.iter().filter(|b| **b == b'\n').count() + 1;
    let mut top = 0usize;
    let mut horizontal = 0usize;
    let mut keys = Keys::default();
    let mut query = Buffer::<160>::default();
    let mut status = "Ready";
    loop {
        document_frame(&document, path, status, top, horizontal, false)?;
        let key = next_key(&mut keys)?;
        if quit(key) {
            break;
        }
        let mut search = false;
        match key {
            Key::Left | Key::Byte(b'h') => horizontal = horizontal.saturating_sub(32),
            Key::Right | Key::Byte(b'l') => horizontal = (horizontal + 32).min(CAPACITY),
            Key::Down | Key::Byte(b'j' | b'\r') => top = (top + 1).min(lines - 1),
            Key::Up | Key::Byte(b'k') => top = top.saturating_sub(1),
            Key::PageDown | Key::Byte(b' ') => top = (top + 19).min(lines - 1),
            Key::PageUp | Key::Byte(b'b') => top = top.saturating_sub(19),
            Key::Byte(b'g') => top = 0,
            Key::Byte(b'G') => top = lines.saturating_sub(19),
            Key::Byte(b'/') => {
                search = prompt("Search (ASCII, Ctrl-C cancel): ", &mut query)?;
            }
            Key::Byte(b'n') => search = true,
            _ => {}
        }
        if search && !query.bytes().is_empty() {
            let after = row_start(bytes, top + 1);
            let find = |slice: &[u8]| {
                slice
                    .windows(query.bytes().len())
                    .position(|w| w == query.bytes())
            };
            let found = find(&bytes[after..])
                .map(|p| p + after)
                .or_else(|| find(&bytes[..after]));
            if let Some(offset) = found {
                top = bytes[..offset].iter().filter(|b| **b == b'\n').count();
                horizontal = (offset - row_start(bytes, top)).saturating_sub(24);
                status = "Match (n for next; wraps)";
            } else {
                status = "Pattern not found";
            }
        }
    }
    Ok(())
}

fn note_offsets(document: &Document, index: usize) -> Option<(usize, usize)> {
    let bytes = &document.bytes[..document.len];
    let start = row_start(bytes, index);
    if start == bytes.len() {
        return None;
    }
    let end = start + bytes[start..].iter().position(|b| *b == b'\n')?;
    Some((start, end))
}

pub fn notes(args: &str) -> Result {
    let path = if args.is_empty() {
        "/data/notes.db"
    } else {
        filename(args)?
    };
    let mut document = Document::default();
    load(path, &mut document, true)?;
    let mut count = 0;
    let mut offset = 0;
    while offset < document.len {
        let (start, end) =
            note_offsets(&document, count).ok_or("invalid notes file: missing LF")?;
        let record = &document.bytes[start..end];
        if record.len() < 5
            || !matches!(&record[..4], b"[ ] " | b"[x] ")
            || record.len() > 164
            || !record[4..].iter().all(|b| matches!(b, 0x20..=0x7e))
        {
            return Err("invalid notes file; nothing changed".into());
        }
        count += 1;
        offset = end + 1;
    }
    let _screen = console()?;
    let mut keys = Keys::default();
    let mut selected = 0usize;
    let mut status = Buffer::<192>::default();
    let mut confirm = false;
    loop {
        let mut out = Buffer::<4096>::default();
        out.write_str("\x1b[H")?;
        line(
            &mut out,
            format_args!(
                "MINIK NOTES | {} tasks | {}",
                count,
                if document.dirty { "MODIFIED" } else { "clean" }
            ),
        )?;
        let top = selected.saturating_sub(17);
        for row in top..top + 18 {
            if let Some((start, end)) = note_offsets(&document, row) {
                write!(out, "{} ", if row == selected { '>' } else { ' ' })?;
                safe(&mut out, &document.bytes[start..end.min(start + 70)])?;
            }
            line(&mut out, format_args!(""))?;
        }
        line(&mut out, format_args!("{}", status.text()))?;
        line(
            &mut out,
            format_args!("a add | Space toggle | v view | Ctrl-S save | q/Ctrl-C quit | arrows"),
        )?;
        frame(&out)?;
        let key = next_key(&mut keys)?;
        if quit(key) {
            if !document.dirty || confirm {
                break;
            }
            status.clear();
            status.write_str("UNSAVED: q/Ctrl-C again discards changes; any other key cancels")?;
            confirm = true;
            continue;
        }
        confirm = false;
        status.clear();
        match key {
            Key::Down | Key::Byte(b'j') => selected = (selected + 1).min(count.saturating_sub(1)),
            Key::Up | Key::Byte(b'k') => selected = selected.saturating_sub(1),
            Key::Byte(19) => status_error(&mut status, save(path, &mut document)),
            Key::Byte(b' ') => {
                if let Some((start, _)) = note_offsets(&document, selected) {
                    document.bytes[start + 1] = if document.bytes[start + 1] == b'x' {
                        b' '
                    } else {
                        b'x'
                    };
                    document.dirty = true;
                }
            }
            Key::Byte(b'v') => {
                if let Some((start, end)) = note_offsets(&document, selected) {
                    let mut view = Buffer::<4096>::default();
                    view.write_str("\x1b[2J\x1b[HNote:\r\n")?;
                    for chunk in document.bytes[start + 4..end].chunks(70) {
                        safe(&mut view, chunk)?;
                        view.write_str("\r\n")?;
                    }
                    view.write_str("Any key: return (q/Ctrl-C exits view)\r\n")?;
                    frame(&view)?;
                    next_key(&mut keys)?;
                    os::write_all(1, b"\x1b[2J")?;
                }
            }
            Key::Byte(b'a') => {
                let mut input = Buffer::<160>::default();
                if prompt("New task (1-160 ASCII; Ctrl-C cancel): ", &mut input)?
                    && !input.bytes().is_empty()
                {
                    if document.len + input.bytes().len() + 5 > CAPACITY {
                        status.write_str("FULL: no task added; 8192-byte limit")?;
                    } else {
                        document.cursor = document.len;
                        for &b in b"[ ] ".iter().chain(input.bytes()).chain(b"\n") {
                            document.insert(b);
                        }
                        count += 1;
                        selected = count - 1;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}
