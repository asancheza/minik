use crate::{self as os, Result, INVALID};
use core::fmt::Write;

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
            ) || (&text[index..end] == "&" && text[end..].trim().is_empty())
            {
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

pub fn command(text: &str) -> Result<(&str, bool)> {
    let mut from = 0;
    while let Some((begin, end)) = operator(text, from)? {
        if &text[begin..end] == "&" {
            if !text[end..].trim().is_empty() || text[..begin].trim().is_empty() {
                return Err(INVALID);
            }
            return Ok((text[..begin].trim_end(), true));
        }
        from = end;
    }
    Ok((text, false))
}

pub fn builtin_command(text: &str) -> Result<()> {
    if operator(text, 0)?.is_some() {
        Err(INVALID)
    } else {
        Ok(())
    }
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
            if op == "&" {
                return Err(INVALID);
            }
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
                if path.is_empty() || path.bytes().any(|b| b"'\"|<>".contains(&b)) {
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

pub struct TerminalInput {
    bytes: [u8; 8192],
    start: usize,
    end: usize,
}

impl TerminalInput {
    pub const EMPTY: Self = Self {
        bytes: [0; 8192],
        start: 0,
        end: 0,
    };

    pub fn pop(&mut self) -> Option<u8> {
        if self.start == self.end {
            return None;
        }
        let byte = self.bytes[self.start];
        self.start += 1;
        Some(byte)
    }

    fn recover(&mut self, slave: u64, pending: Option<u8>) -> Result<()> {
        let remaining = self.end - self.start;
        let tail = self.bytes.len() - remaining;
        self.bytes.copy_within(self.start..self.end, tail);
        let limit = tail
            .checked_sub(usize::from(pending.is_some()))
            .ok_or(os::TOO_LARGE)?;
        let mut used = 0;
        loop {
            if used == limit {
                let mut extra = [0];
                if os::read(slave, &mut extra)? != 0 {
                    return Err(os::TOO_LARGE);
                }
                break;
            }
            match os::read(slave, &mut self.bytes[used..limit])? {
                0 => break,
                count => used += count,
            }
        }
        if let Some(byte) = pending {
            self.bytes[used] = byte;
            used += 1;
        }
        self.bytes.copy_within(tail..tail + remaining, used);
        self.start = 0;
        self.end = used + remaining;
        Ok(())
    }
}

struct TerminalChild {
    master: Option<u64>,
    slave: Option<u64>,
    pid: Option<u64>,
}

impl Drop for TerminalChild {
    fn drop(&mut self) {
        for fd in [self.slave.take(), self.master.take()]
            .into_iter()
            .flatten()
        {
            if let Err(error) = os::close(fd) {
                os::eprintln!("sh: terminal cleanup: {}", os::error_message(error));
            }
        }
        if let Some(pid) = self.pid.take() {
            match os::runtime::wait_poll(pid) {
                Ok(Some(_)) => return,
                Ok(None) => {}
                Err(error) => {
                    os::eprintln!("sh: terminal child status: {}", os::error_message(error));
                    return;
                }
            }
            if let Err(error) = os::runtime::kill(pid) {
                os::eprintln!(
                    "sh: terminal child termination: {}",
                    os::error_message(error)
                );
            }
            if let Err(error) = os::wait(pid) {
                os::eprintln!("sh: terminal child cleanup: {}", os::error_message(error));
            }
        }
    }
}

pub fn foreground_terminal(command: &str, cooked: bool, queued: &mut TerminalInput) -> Result<i32> {
    let (stages, count) = parse(command)?;
    let direct = count == 1 && stages[0].count == 0;
    let argv = if direct {
        stage_arguments(command)?
    } else {
        let mut argv = os::ArgVector::EMPTY;
        for argument in ["/bin/sh", "-c", command] {
            argv.push(argument, os::MAX_ARGC)?;
        }
        argv
    };
    let environment = os::environment_extended()?;
    let path = environment.get("PATH").unwrap_or("/bin");
    if path.split(':').count() > 8 {
        return Err(os::TOO_LARGE);
    }
    let mut directory = [0; os::MAX_PATH];
    let cwd = os::getcwd(&mut directory)?;
    let size = os::pty::size(0)?;
    let pair = os::pty::open()?;
    let mut child = TerminalChild {
        master: Some(pair.master),
        slave: Some(pair.slave),
        pid: None,
    };
    os::pty::set(
        pair.slave,
        if cooked {
            os::Termios::COOKED
        } else {
            os::Termios::RAW
        },
    )?;
    os::pty::resize(pair.master, size)?;
    os::pty::flags(pair.master, Some(os::FD_NONBLOCK))?;
    let pid = resolve(argv.iter().next().ok_or(INVALID)?, path, |program| {
        os::pty::spawn_command_extended(
            program,
            if direct { command } else { "/bin/sh" },
            &argv,
            &environment,
            cwd,
            pair.slave,
        )
    })?;
    child.pid = Some(pid);
    let mut input = [0; 1];
    let mut pending = false;
    let outcome = (|| {
        let mut output = [0; 512];
        let mut open = true;
        loop {
            let status = os::runtime::wait_poll(pid)?;
            if status.is_some() {
                child.pid = None;
            }
            while open {
                match os::read(pair.master, &mut output) {
                    Ok(0) => open = false,
                    Ok(count) => os::write_all(1, &output[..count])?,
                    Err(os::WOULD_BLOCK) => break,
                    Err(error) => return Err(error),
                }
            }
            if let Some(status) = status {
                return i32::try_from(status).map_err(|_| os::INVALID);
            }
            if !pending {
                if let Some(byte) = queued.pop() {
                    input[0] = byte;
                    pending = true;
                }
            }
            let mut fds = [
                os::PollFd {
                    fd: if open && !pending { 0 } else { -1 },
                    events: os::POLL_READ,
                    revents: 0,
                },
                os::PollFd {
                    fd: if open { pair.master as i64 } else { -1 },
                    events: os::POLL_READ | if pending { os::POLL_WRITE } else { 0 },
                    revents: 0,
                },
            ];
            os::pty::poll(&mut fds, 20)?;
            if fds
                .iter()
                .any(|fd| fd.revents & (os::POLL_ERROR | os::POLL_INVALID) != 0)
            {
                return Err(os::BROKEN_PIPE);
            }
            if fds[1].revents & os::POLL_HUP != 0 {
                open = false;
                while let count @ 1.. = os::read(pair.master, &mut output)? {
                    os::write_all(1, &output[..count])?;
                }
                continue;
            }
            if pending {
                match os::write_fd(pair.master, &input) {
                    Ok(1) => pending = false,
                    Ok(_) => return Err(os::BROKEN_PIPE),
                    Err(os::WOULD_BLOCK) => {}
                    Err(os::TTY_HANGUP) => open = false,
                    Err(error) => return Err(error),
                }
            } else if fds[0].revents & os::POLL_READ != 0 {
                match os::read(0, &mut input) {
                    Ok(0) => return Err(os::BROKEN_PIPE),
                    Ok(_) => pending = true,
                    Err(os::WOULD_BLOCK) => {}
                    Err(error) => return Err(error),
                }
            }
        }
    })();
    // Hang up the private job before recovering its unread terminal input.
    let restored = os::close(child.master.take().expect("owned terminal master"))
        .and_then(|_| queued.recover(pair.slave, pending.then_some(input[0])));
    drop(child);
    if let Err(error) = restored {
        os::eprintln!("sh: terminal input recovery: {}", os::error_message(error));
        if outcome.is_ok() {
            return Err(error);
        }
    }
    outcome.map(|status| {
        if status != 0 && direct {
            os::println!("sh: exit status {}", status);
        }
        status
    })
}

#[derive(Clone, Copy)]
pub struct Pipeline {
    pub pids: [u64; STAGES],
    statuses: [i64; STAGES],
    count: usize,
}

impl Pipeline {
    pub fn done(&self) -> bool {
        self.pids[..self.count].iter().all(|&pid| pid == 0)
    }

    pub fn status(&self) -> i64 {
        self.statuses[self.count - 1]
    }

    pub fn poll(&mut self) -> Result<()> {
        for index in 0..self.count {
            if self.pids[index] == 0 {
                continue;
            }
            if let Some(code) = os::runtime::wait_poll(self.pids[index])? {
                self.statuses[index] = code;
                self.pids[index] = 0;
            }
        }
        Ok(())
    }

    pub fn cancel(&mut self) -> Result<()> {
        self.poll()?;
        let mut failure = None;
        for index in 0..self.count {
            let pid = self.pids[index];
            if pid == 0 {
                continue;
            }
            if let Err(error) = os::runtime::kill(pid) {
                // A child can become a zombie between the initial poll and kill.
                match os::runtime::wait_poll(pid) {
                    Ok(Some(code)) => {
                        self.statuses[index] = code;
                        self.pids[index] = 0;
                        if error != os::NO_PROCESS {
                            os::println!("sh: cancel {}: {}", pid, os::error_message(error));
                            failure = Some(error);
                        }
                    }
                    Ok(None) => {
                        os::println!("sh: cancel {}: {}", pid, os::error_message(error));
                        failure = Some(error);
                    }
                    Err(wait) => {
                        os::println!("sh: cancel {}: {}", pid, os::error_message(error));
                        os::println!("sh: reap {}: {}", pid, os::error_message(wait));
                        failure = Some(wait);
                    }
                }
            }
        }
        failure.map_or(Ok(()), Err)
    }

    pub fn wait(&mut self) -> Result<i64> {
        for index in 0..self.count {
            if self.pids[index] != 0 {
                self.statuses[index] = i64::from(os::wait(self.pids[index])?);
                self.pids[index] = 0;
            }
        }
        self.report();
        Ok(self.status())
    }

    pub fn report(&self) {
        for code in self.statuses[..self.count]
            .iter()
            .filter(|&&code| code != 0)
        {
            os::println!("sh: exit status {}", code);
        }
    }

    pub fn foreground(&mut self) -> Result<i64> {
        self.poll()?;
        let mut selected = None;
        let result: Result<i64> = (|| {
            while !self.done() {
                self.poll()?;
                let next = self.pids.iter().copied().find(|&pid| pid != 0);
                if selected != next {
                    if let Some(pid) = next {
                        match os::runtime::console_owner(pid) {
                            Ok(()) => selected = next,
                            Err(error) if error == os::NO_PROCESS => {
                                // A completed first stage must not strand later readers/loops.
                                self.poll()?;
                                selected = None;
                                if !self.done() {
                                    os::thread::sleep_ms(10)?;
                                }
                                continue;
                            }
                            Err(error) => return Err(error),
                        }
                    }
                }
                if self.done() {
                    break;
                }
                if os::terminal::poll_cancel()? {
                    self.cancel()?;
                }
                self.poll()?;
                if !self.done() {
                    os::thread::sleep_ms(10)?;
                }
            }
            self.report();
            Ok(self.status())
        })();
        let restored = os::runtime::console_owner(0);
        let status = result?;
        restored?;
        Ok(status)
    }
}

pub fn spawn(text: &str) -> Result<Pipeline> {
    let (stages, count) = parse(text)?;
    let environment = os::environment_extended()?;
    let path = environment.get("PATH").unwrap_or("/bin");
    if path.split(':').count() > 8 {
        return Err(os::TOO_LARGE);
    }
    let mut pipeline = Pipeline {
        pids: [0; STAGES],
        statuses: [0; STAGES],
        count,
    };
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
            let argv = stage_arguments(stage.command)?;
            let program = argv.iter().next().ok_or(INVALID)?;
            resolve(program, path, |program| {
                os::spawn_vector(program, stage.command, &argv, Some(stdio))
            })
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
                pipeline.pids[index] = pid;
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
    if let Some(error) = failure {
        // Partial pipelines may include a console reader or infinite producer.
        // Cancel every published child, then reap without leaking pipe ends.
        if let Err(cancel) = pipeline.cancel() {
            os::println!("sh: pipeline cleanup: {}", os::error_message(cancel));
        }
        pipeline.wait()?;
        return Err(error);
    }
    Ok(pipeline)
}

fn resolve<T>(program: &str, path: &str, mut spawn: impl FnMut(&str) -> Result<T>) -> Result<T> {
    if program.contains('/') {
        return spawn(program);
    }
    for directory in path.split(':') {
        let mut candidate = os::buffer::Buffer::<{ os::MAX_PATH }>::default();
        write!(
            candidate,
            "{}/{}",
            if directory.is_empty() { "." } else { directory },
            program
        )
        .map_err(|_| os::TOO_LARGE)?;
        match spawn(candidate.text()) {
            Err(os::NOT_FOUND) => {}
            result => return result,
        }
    }
    Err(os::NOT_FOUND)
}

fn stage_arguments(text: &str) -> Result<os::ArgVector> {
    let mut words = text.splitn(2, char::is_whitespace);
    let program = words.next().ok_or(INVALID)?;
    let rest = words.next().unwrap_or("").trim_start();
    if matches!(program, "python" | "/bin/python")
        && (rest == "-c"
            || rest
                .strip_prefix("-c")
                .is_some_and(|s| s.starts_with(char::is_whitespace)))
    {
        let mut argv = os::ArgVector::EMPTY;
        argv.push(program, os::MAX_ARGC)?;
        argv.push("-c", os::MAX_ARGC)?;
        argv.push(rest[2..].trim_start(), os::MAX_ARGC)?;
        Ok(argv)
    } else {
        os::arguments::parse(text)
    }
}

pub fn run(text: &str) -> Result<i32> {
    let pipeline = spawn(text)?;
    let mut status = 0;
    let mut failure = None;
    for pid in pipeline.pids.into_iter().filter(|&pid| pid != 0) {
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
