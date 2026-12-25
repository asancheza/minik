use crate::{self as os, Result, INVALID};

const STAGES: usize = 8;
const ACTIONS: usize = 4;

#[derive(Clone, Copy)]
enum Action<'a> {
    File(u64, &'a str, u64),
    Dup(u64, u64),
}

#[derive(Clone, Copy)]
struct Stage<'a> {
    command: &'a str,
    actions: [Action<'a>; ACTIONS],
    count: usize,
}

impl Stage<'_> {
    const EMPTY: Self = Self {
        command: "",
        actions: [Action::Dup(1, 1); ACTIONS],
        count: 0,
    };
}

// Quotes and balanced Python delimiters protect operator-looking tokens. They
// remain verbatim in argv: Minik's existing programs consume raw command text.
fn operator(text: &str, from: usize) -> Result<Option<(usize, usize)>> {
    let bytes = text.as_bytes();
    let (mut quote, mut escaped) = (0, false);
    let mut stack = [0; 32];
    let mut depth = 0;
    let mut index = from;
    while index < bytes.len() {
        let b = bytes[index];
        if escaped {
            escaped = false;
            index += 1;
            continue;
        }
        if b == b'\\' {
            escaped = true;
            index += 1;
            continue;
        }
        if quote != 0 {
            if b == quote {
                quote = 0;
            }
        } else if b == b'\'' || b == b'"' {
            quote = b;
        } else if b"([{".contains(&b) {
            if depth == stack.len() {
                return Err(INVALID);
            }
            stack[depth] = b;
            depth += 1;
        } else if b")]}".contains(&b) {
            if depth == 0
                || !matches!(
                    (stack[depth - 1], b),
                    (b'(', b')') | (b'[', b']') | (b'{', b'}')
                )
            {
                return Err(INVALID);
            }
            depth -= 1;
        } else if depth == 0 && (index == from || bytes[index - 1].is_ascii_whitespace()) {
            let end = bytes[index..]
                .iter()
                .position(u8::is_ascii_whitespace)
                .map_or(bytes.len(), |offset| index + offset);
            if matches!(
                &text[index..end],
                "|" | "<" | ">" | ">>" | "2>" | "2>>" | "2>&1" | "1>&2"
            ) {
                return Ok(Some((index, end)));
            }
        }
        index += 1;
    }
    if quote != 0 || depth != 0 || escaped {
        return Err(INVALID);
    }
    Ok(None)
}

fn parse(text: &str) -> Result<([Stage<'_>; STAGES], usize)> {
    let mut stages = [Stage::EMPTY; STAGES];
    let mut count = 0;
    let mut start = 0;
    loop {
        if count == STAGES {
            return Err(os::TOO_LARGE);
        }
        let mut stage = Stage::EMPTY;
        let first = operator(text, start)?;
        stage.command = text[start..first.map_or(text.len(), |(i, _)| i)].trim();
        if stage.command.is_empty() {
            return Err(INVALID);
        }
        let mut next = first;
        let mut pipe_end = None;
        while let Some((begin, end)) = next {
            let op = &text[begin..end];
            if op == "|" {
                pipe_end = Some(end);
                break;
            }
            if stage.count == ACTIONS {
                return Err(os::TOO_LARGE);
            }
            let rest = text[end..].trim_start();
            let (action, after) = if op == "2>&1" || op == "1>&2" {
                (
                    if op == "2>&1" {
                        Action::Dup(2, 1)
                    } else {
                        Action::Dup(1, 2)
                    },
                    end,
                )
            } else {
                let path_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                let path = &rest[..path_end];
                if !path.starts_with('/') || path.bytes().any(|b| b"'\"|<>".contains(&b)) {
                    return Err(INVALID);
                }
                let fd = if op.starts_with('2') {
                    2
                } else if op == "<" {
                    0
                } else {
                    1
                };
                let flags = if fd == 0 {
                    os::OPEN_READ
                } else {
                    os::OPEN_WRITE
                        | os::OPEN_CREATE
                        | if op.ends_with(">>") {
                            os::OPEN_APPEND
                        } else {
                            os::OPEN_TRUNCATE
                        }
                };
                (
                    Action::File(fd, path, flags),
                    text.len() - rest.len() + path_end,
                )
            };
            stage.actions[stage.count] = action;
            stage.count += 1;
            next = operator(text, after)?;
            let gap = &text[after..next.map_or(text.len(), |(i, _)| i)];
            if !gap.trim().is_empty() {
                return Err(INVALID);
            }
        }
        stages[count] = stage;
        count += 1;
        if let Some(end) = pipe_end {
            start = end;
        } else {
            break;
        }
    }
    Ok((stages, count))
}

fn close(fd: u64) {
    os::require(os::close(fd), "sh: close");
}

pub fn run(text: &str) -> Result<i32> {
    let (stages, count) = parse(text)?;
    let mut pids = [0; STAGES];
    let mut previous = None;
    let mut failure = None;
    for (index, stage) in stages[..count].iter().enumerate() {
        let mut owned = [0; ACTIONS + 2];
        let mut used = 0;
        let mut keep = None;
        let mut stdio = [previous.unwrap_or(0), 1, 2];
        let result = (|| {
            if index + 1 < count {
                let pair = os::pipe()?;
                owned[used..used + 2].copy_from_slice(&pair);
                used += 2;
                stdio[1] = pair[1];
                keep = Some(pair[0]);
            }
            for action in &stage.actions[..stage.count] {
                match *action {
                    Action::File(fd, path, flags) => {
                        let opened = os::open(path, flags)?;
                        owned[used] = opened;
                        used += 1;
                        stdio[fd as usize] = opened;
                    }
                    Action::Dup(to, from) => stdio[to as usize] = stdio[from as usize],
                }
            }
            os::spawn_io(stage.command, stdio)
        })();
        if let Some(fd) = previous.take() {
            close(fd);
        }
        for &fd in &owned[..used] {
            if result.is_err() || Some(fd) != keep {
                close(fd);
            }
        }
        match result {
            Ok(pid) => {
                pids[index] = pid;
                previous = keep;
            }
            Err(error) => {
                failure = Some(error);
                break;
            }
        }
    }
    if let Some(fd) = previous {
        close(fd);
    }
    let mut status = 0;
    for pid in pids.into_iter().filter(|&pid| pid != 0) {
        match os::wait(pid) {
            Ok(code) => {
                status = code;
                if code != 0 {
                    os::println!("sh: exit status {}", code);
                }
            }
            Err(error) => {
                failure = Some(error);
            }
        }
    }
    failure.map_or(Ok(status), Err)
}
