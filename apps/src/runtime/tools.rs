use super::*;
use crate::calculator;

pub fn calc(args: &str) -> Result {
    if args.is_empty() || args == "--help" {
        os::println!("usage: calc EXPRESSION | checked signed integers, + - * / % and parentheses");
        return Ok(());
    }
    match calculator::evaluate(args) {
        Ok(value) => {
            os::println!("{value}");
            Ok(())
        }
        Err(e) => {
            os::eprintln!("calc: {e:?}");
            Err("invalid integer expression".into())
        }
    }
}

pub fn mdview(args: &str) -> Result {
    let mut document = Document::default();
    load(args, &mut document, false)?;
    let text =
        core::str::from_utf8(&document.bytes[..document.len]).map_err(|_| "file is not UTF-8")?;
    let mut out = Output::new();
    crate::markdown::render(&mut out, text)?;
    out.flush()
}

pub fn json(args: &str) -> Result {
    let mut parts = args.split_whitespace();
    let path = parts
        .next()
        .ok_or("usage: json /absolute/file [--check | .key.0]")?;
    let action = parts.next();
    if parts.next().is_some() {
        return Err("too many arguments".into());
    }
    let mut document = Document::default();
    load(path, &mut document, false)?;
    let text =
        core::str::from_utf8(&document.bytes[..document.len]).map_err(|_| "file is not UTF-8")?;
    let mut tokens = [minik_json::Token::EMPTY; 512];
    let parsed = minik_json::Document::parse(
        text,
        &mut tokens,
        minik_json::Limits {
            tokens: 512,
            ..Default::default()
        },
    )
    .map_err(|e| {
        os::eprintln!("json: {e:?}");
        Error::Message("invalid JSON or parser limit exceeded")
    })?;
    if action == Some("--check") {
        os::println!("valid JSON");
        return Ok(());
    }
    let value = match action {
        Some(path) => crate::json::lookup(parsed.root(), path)?,
        None => parsed.root(),
    };
    let mut out = Output::new();
    crate::json::pretty(&mut out, value, 0)?;
    out.write_char('\n')?;
    out.flush()
}

fn snapshot(out: &mut impl Write) -> Result {
    let memory = os::memory_info()?;
    writeln!(
        out,
        "MINIK SYSMON | free {}/{} pages | processes {}",
        memory.free_pages, memory.total_pages, memory.processes
    )?;
    writeln!(out, "PID    PPID   STATE NAME (no per-process CPU/RSS ABI)")?;
    let mut index = 0;
    while let Some(process) = os::process_info(index)? {
        write!(
            out,
            "{:<6} {:<6} {:<5} ",
            process.pid, process.parent, process.state
        )?;
        let len = process
            .name
            .iter()
            .position(|b| *b == 0)
            .unwrap_or(process.name.len());
        safe(out, &process.name[..len])?;
        out.write_char('\n')?;
        index += 1;
    }
    Ok(())
}

pub fn sysmon(args: &str) -> Result {
    if args == "--once" {
        let mut out = Output::new();
        snapshot(&mut out)?;
        return out.flush();
    }
    if !args.is_empty() {
        return Err("usage: sysmon [--once]".into());
    }
    let _screen = console()?;
    let mut keys = Keys::default();
    let mut next = 0;
    loop {
        let now = os::monotonic_ms()?;
        if now >= next {
            let mut out = Output::new();
            out.write_str("\x1b[2J\x1b[H")?;
            snapshot(&mut out)?;
            out.write_str("q/Ctrl-C: quit | Space: refresh | 1 second interval\r\n")?;
            out.flush()?;
            next = now + 1000;
        }
        if let Some(b) = os::poll_key()? {
            if let Some(key) = keys.decode_key(b) {
                if quit(key) {
                    break;
                }
                if key == Key::Byte(b' ') {
                    next = 0;
                }
            }
        } else {
            os::thread::sleep_ms(20)?;
        }
    }
    Ok(())
}
