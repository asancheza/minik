#![no_std]
#![no_main]
use core::fmt::Write;
use minik_user as os;
use os::shellinput::{Completion, Error, History, Line, Variables, BUILTINS};
use os::terminal::{Key, Keys};
os::entry!(main);

fn error(error: Error) -> i64 {
    match error {
        Error::Invalid => os::INVALID,
        Error::TooLarge => os::TOO_LARGE,
        Error::Undefined => os::NOT_FOUND,
    }
}

fn redraw(old: usize, line: &Line) {
    for _ in 0..old {
        os::print!("\x08 \x08");
    }
    os::require(os::write(&line.bytes[..line.len]), "sh: echo");
}

fn complete(input: Line) -> os::Result<Line> {
    if input.len == 0
        || input
            .text()
            .bytes()
            .any(|b| !b.is_ascii_alphanumeric() && b != b'-')
    {
        return Err(os::INVALID);
    }
    let mut completion = Completion::new(input);
    for &name in BUILTINS {
        completion.candidate(name);
    }
    let mut index = 0;
    while let Some(entry) = os::read_dir("/bin", index)? {
        let end = entry
            .name
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(entry.name.len());
        let name = core::str::from_utf8(&entry.name[..end]).map_err(|_| os::INVALID)?;
        completion.candidate(name);
        index += 1;
    }
    if completion.matches == 0 {
        os::print!("\x07");
        Ok(input)
    } else {
        if completion.matches == 1 {
            completion.line.append(b" ").map_err(error)?;
        } else {
            os::print!("\x07");
        }
        Ok(completion.line)
    }
}

struct Shell {
    history: History,
    variables: Variables,
    jobs: [Option<Job>; 4],
    next_job: u64,
    console: bool,
    cooked: bool,
    interactive: bool,
    terminal_input: os::shell::TerminalInput,
}

#[derive(Clone, Copy)]
struct Job {
    id: u64,
    command: Line,
    pipeline: os::shell::Pipeline,
    announced: bool,
}

impl Shell {
    fn command_mode(&mut self, command: &str) -> i32 {
        let command = command.trim();
        let result = if command.is_empty() || command == "exit" {
            Ok(0)
        } else if let Some(rest) = command
            .strip_prefix("exit")
            .filter(|rest| rest.starts_with(char::is_whitespace))
        {
            let digits = rest.trim();
            if !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()) {
                digits.parse::<u8>().map(i32::from).map_err(|_| os::INVALID)
            } else {
                Err(os::INVALID)
            }
        } else {
            self.execute(command, 0)
        };
        match result {
            Ok(status) => status,
            Err(error) => {
                os::println!("sh: command: {}", os::error_message(error));
                1
            }
        }
    }

    fn poll_jobs(&mut self) -> os::Result<bool> {
        let mut changed = false;
        for job in self.jobs.iter_mut().flatten() {
            job.pipeline.poll()?;
            if job.pipeline.done() && !job.announced {
                os::println!(
                    "\n[{}] done {} {}",
                    job.id,
                    job.pipeline.status(),
                    job.command.text()
                );
                job.pipeline.report();
                job.announced = true;
                changed = true;
            }
        }
        Ok(changed)
    }

    fn job(&mut self, text: &str) -> os::Result<&mut Job> {
        let id = os::shellinput::job_id(text).map_err(error)?;
        self.jobs
            .iter_mut()
            .flatten()
            .find(|job| job.id == id)
            .ok_or(os::NO_PROCESS)
    }

    fn shutdown(&mut self) -> os::Result<()> {
        for job in self.jobs.iter_mut().flatten() {
            job.pipeline.cancel()?;
        }
        for job in self.jobs.iter_mut().flatten() {
            job.pipeline.wait()?;
        }
        Ok(())
    }

    fn execute(&mut self, command: &str, depth: usize) -> os::Result<i32> {
        let (command, background) = os::shell::command(command)?;
        if !self.interactive && background {
            return Err(os::INVALID);
        }
        let (name, rest) = command
            .split_once(char::is_whitespace)
            .map_or((command, ""), |(name, rest)| (name, rest.trim_start()));
        if background && BUILTINS.contains(&name) {
            return Err(os::INVALID);
        }
        if BUILTINS.contains(&name) {
            os::shell::builtin_command(command)?;
        }
        match name {
            "jobs" if rest.is_empty() => {
                self.poll_jobs()?;
                for slot in &mut self.jobs {
                    if let Some(job) = slot {
                        if job.pipeline.done() {
                            os::println!(
                                "[{}] done {} {}",
                                job.id,
                                job.pipeline.status(),
                                job.command.text()
                            );
                            *slot = None;
                        } else {
                            os::print!("[{}] running", job.id);
                            for pid in job.pipeline.pids.into_iter().filter(|&pid| pid != 0) {
                                os::print!(" {}", pid);
                            }
                            os::println!(" {}", job.command.text());
                        }
                    }
                }
                return Ok(0);
            }
            "fg" => {
                let job = self.job(rest)?;
                let status = job.pipeline.foreground()?;
                job.announced = true;
                return i32::try_from(status).map_err(|_| os::INVALID);
            }
            "kill" => {
                if rest.starts_with('%') {
                    self.job(rest)?.pipeline.cancel()?;
                } else {
                    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
                        return Err(os::INVALID);
                    }
                    os::runtime::kill(rest.parse::<u64>().map_err(|_| os::INVALID)?)?;
                }
                return Ok(0);
            }
            "cd" => {
                let path = self
                    .variables
                    .expand(if rest.is_empty() { "/" } else { rest })
                    .map_err(error)?;
                if path.text().is_empty() || path.text().bytes().any(|b| b.is_ascii_whitespace()) {
                    return Err(os::INVALID);
                }
                os::chdir(path.text())?;
                return Ok(0);
            }
            "pwd" if rest.is_empty() => {
                let mut buffer = [0; os::MAX_PATH];
                os::println!("{}", os::getcwd(&mut buffer)?);
                return Ok(0);
            }
            "history" if rest.is_empty() => {
                for (index, line) in self.history.lines[..self.history.count].iter().enumerate() {
                    os::println!("{} {}", index + 1, line.text());
                }
                return Ok(0);
            }
            "set" => {
                if rest.is_empty() {
                    self.variables
                        .each(|name, value| os::println!("{}={}", name, value));
                } else {
                    let (name, value) = rest.split_once('=').ok_or(os::INVALID)?;
                    self.variables.set(name, value).map_err(error)?;
                }
                return Ok(0);
            }
            "unset" => {
                match self.variables.unset(rest) {
                    Ok(()) => {}
                    Err(Error::Undefined | Error::Invalid)
                        if os::environment_extended()?.get(rest).is_some() => {}
                    Err(failure) => return Err(error(failure)),
                }
                os::env_unset_extended(rest)?;
                return Ok(0);
            }
            "export" => {
                if rest.is_empty() {
                    for entry in os::environment_extended()?.iter() {
                        os::println!("{}", entry);
                    }
                } else if let Some((name, value)) = rest.split_once('=') {
                    os::env_set_extended(name, value)?;
                } else {
                    let mut value = None;
                    self.variables.each(|name, text| {
                        if name == rest {
                            value = Some(Line::EMPTY);
                            value
                                .as_mut()
                                .expect("set")
                                .append(text.as_bytes())
                                .expect("bounded variable");
                        }
                    });
                    os::env_set_extended(rest, value.as_ref().ok_or(os::NOT_FOUND)?.text())?;
                }
                return Ok(0);
            }
            "terminal" => {
                if !self.interactive {
                    return Err(os::INVALID);
                }
                match rest {
                    "raw" => self.cooked = false,
                    "cooked" => self.cooked = true,
                    "" => os::println!("terminal {}", if self.cooked { "cooked" } else { "raw" }),
                    _ => return Err(os::INVALID),
                }
                return Ok(0);
            }
            "source" => {
                let path = self.variables.expand(rest).map_err(error)?;
                return self.source(path.text(), depth);
            }
            "history" | "exit" | "pwd" | "jobs" => return Err(os::INVALID),
            _ => {}
        }
        let expanded = self.variables.expand(command).map_err(error)?;
        let job_slot = if background {
            self.poll_jobs()?;
            let index = self
                .jobs
                .iter()
                .position(|job| job.as_ref().is_none_or(|job| job.pipeline.done()))
                .ok_or(os::TOO_LARGE)?;
            Some((
                index,
                self.next_job,
                self.next_job.checked_add(1).ok_or(os::TOO_LARGE)?,
            ))
        } else {
            None
        };
        if self.interactive
            && !self.console
            && (background || self.cooked)
            && os::pty::session(0)?.tty == 0
        {
            os::runtime::console_owner(0)?;
            self.console = true;
        }
        if self.interactive && !background && (self.console || os::pty::session(0)?.tty != 0) {
            os::terminal::mode(os::TERMINAL_RAW)?;
            return os::shell::foreground_terminal(
                expanded.text(),
                self.cooked,
                &mut self.terminal_input,
            );
        }
        // Restore the editor only after its foreground job releases Console input.
        if self.interactive {
            os::terminal::mode(if self.cooked {
                os::TERMINAL_COOKED
            } else {
                os::TERMINAL_RAW
            })?;
        }
        let spawned = os::shell::spawn(expanded.text());
        let restored = if self.interactive && (background || spawned.is_err()) {
            os::terminal::mode(os::TERMINAL_RAW)
        } else {
            Ok(())
        };
        let mut pipeline = spawned?;
        if let Err(error) = restored {
            pipeline.cancel()?;
            pipeline.wait()?;
            return Err(error);
        }
        if let Some((index, id, next)) = job_slot {
            let mut notice = os::buffer::Buffer::<256>::default();
            write!(notice, "[{}]", id).expect("bounded job notice");
            for pid in pipeline.pids.into_iter().filter(|&pid| pid != 0) {
                write!(notice, " {}", pid).expect("eight bounded PIDs");
            }
            writeln!(notice).expect("bounded job notice");
            self.jobs[index] = Some(Job {
                id,
                command: expanded,
                pipeline,
                announced: false,
            });
            self.next_job = next;
            os::write(notice.bytes())?;
            Ok(0)
        } else {
            let outcome = (|| {
                if self.console {
                    match pipeline.foreground() {
                        Ok(status) => i32::try_from(status).map_err(|_| os::INVALID),
                        Err(error) => {
                            if let Err(cancel) = pipeline.cancel() {
                                os::println!(
                                    "sh: foreground cleanup: {}",
                                    os::error_message(cancel)
                                );
                            }
                            pipeline.wait()?;
                            Err(error)
                        }
                    }
                } else {
                    i32::try_from(pipeline.wait()?).map_err(|_| os::INVALID)
                }
            })();
            let restored = if self.interactive {
                os::terminal::mode(os::TERMINAL_RAW)
            } else {
                Ok(())
            };
            if let (Err(error), Err(cleanup)) = (&outcome, &restored) {
                os::eprintln!(
                    "sh: job {} / terminal restore {}",
                    os::error_message(*error),
                    os::error_message(*cleanup)
                );
            }
            let status = outcome?;
            restored?;
            Ok(status)
        }
    }

    fn source(&mut self, path: &str, depth: usize) -> os::Result<i32> {
        if depth >= 4 {
            return Err(os::TOO_LARGE);
        }
        if path.is_empty() || path.bytes().any(|b| b.is_ascii_whitespace()) {
            return Err(os::INVALID);
        }
        let mut bytes = [0; 4097];
        let fd = os::open(path, os::OPEN_READ)?;
        let result = (|| {
            let mut used = 0;
            while used < bytes.len() {
                let count = os::read(fd, &mut bytes[used..])?;
                if count == 0 {
                    break;
                }
                used += count;
            }
            if used > 4096 {
                return Err(os::TOO_LARGE);
            }
            Ok(used)
        })();
        let closed = os::close(fd);
        let length = result?;
        closed?;
        let text = os::shellinput::script(&bytes[..length]).map_err(error)?;
        for (index, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            match self.execute(line, depth + 1) {
                Ok(0) => {}
                Ok(status) => {
                    os::println!("sh: {}:{}: exit status {}", path, index + 1, status);
                    return Ok(status);
                }
                Err(error) => {
                    os::println!("sh: {}:{}: {}", path, index + 1, os::error_message(error));
                    return Err(error);
                }
            }
        }
        Ok(0)
    }
}

fn main() -> i32 {
    let mut shell = Shell {
        history: History::new(),
        variables: Variables::new(),
        jobs: [None; 4],
        next_job: 1,
        console: false,
        cooked: false,
        interactive: true,
        terminal_input: os::shell::TerminalInput::EMPTY,
    };
    let argv = match os::arguments::argv() {
        Ok(argv) => argv,
        Err(error) => {
            os::println!("sh: argv: {}", os::error_message(error));
            return 1;
        }
    };
    let mut args = argv.iter().skip(1);
    match (args.next(), args.next(), args.next()) {
        (Some("-c"), Some(command), None) => {
            shell.interactive = false;
            return shell.command_mode(command);
        }
        (None, None, None) => {}
        _ => {
            os::println!("sh: usage: sh [-c COMMAND]");
            return 2;
        }
    }
    shell.console = match os::pty::get(0).and_then(|_| {
        let physical = if os::pty::session(0)?.tty == 0 {
            match os::pty::control(0, 1, 0) {
                Ok(_) => false,
                Err(os::UNAVAILABLE) => true,
                Err(error) => return Err(error),
            }
        } else {
            false
        };
        if physical {
            os::runtime::console_owner(0)?;
        }
        os::terminal::mode(os::TERMINAL_RAW)?;
        Ok(physical)
    }) {
        Ok(physical) => physical,
        Err(os::NOT_TTY) => false,
        Err(error) => {
            os::println!("sh: terminal input: {}", os::error_message(error));
            return 1;
        }
    };
    os::println!(
        "Minik shell. Type help. cd/pwd select relative paths; RAM files disappear on reboot."
    );
    loop {
        shell.history.reset_navigation();
        if let Err(error) = shell.poll_jobs() {
            os::println!("sh: jobs: {}", os::error_message(error));
        }
        os::print!("minik> ");
        let mut input = Line::EMPTY;
        let mut keys = Keys::default();
        let mut overflow = false;
        loop {
            if shell.console {
                match shell.poll_jobs() {
                    Ok(true) => os::print!("minik> {}", input.text()),
                    Ok(false) => {}
                    Err(error) => {
                        os::println!("\nsh: jobs: {}", os::error_message(error));
                        return 1;
                    }
                }
            }
            let next = shell
                .terminal_input
                .pop()
                .map_or_else(os::poll_key, |byte| Ok(Some(byte)));
            let byte = match os::require(next, "sh: read") {
                Some(byte) => byte,
                None => {
                    os::yield_now();
                    continue;
                }
            };
            match keys.decode_key(byte) {
                Some(Key::Up) | Some(Key::Down) if !overflow => {
                    let old = input.len;
                    input = shell.history.navigate(input, byte == b'A');
                    redraw(old, &input);
                }
                Some(Key::Byte(b'\t')) if !overflow => match complete(input) {
                    Ok(line) => {
                        redraw(input.len, &line);
                        input = line;
                    }
                    Err(error) => {
                        os::println!("\nsh: completion: {}", os::error_message(error));
                        os::print!("minik> {}", input.text());
                    }
                },
                Some(Key::Byte(b'\r' | b'\n')) => {
                    os::println!();
                    break;
                }
                Some(Key::Byte(8 | 127)) if input.len > 0 => {
                    input.len -= 1;
                    os::print!("\x08 \x08");
                }
                Some(Key::Byte(3)) => {
                    input.len = 0;
                    overflow = false;
                    os::println!("^C");
                    break;
                }
                Some(Key::Byte(4)) if input.len == 0 && !overflow => {
                    os::println!("^D");
                    match shell.shutdown() {
                        Ok(()) => return 0,
                        Err(error) => {
                            os::println!("sh: EOF cleanup: {}", os::error_message(error));
                            break;
                        }
                    }
                }
                Some(Key::Byte(4)) if input.len != 0 && !overflow => {
                    os::println!();
                    break;
                }
                Some(Key::Byte(byte @ 0x20..=0x7e)) if input.len < os::MAX_ARGS => {
                    input.append(&[byte]).expect("bounded input");
                    os::require(os::write(&[byte]), "sh: echo");
                }
                Some(Key::Byte(0x20..=0x7e)) => {
                    overflow = true;
                    os::print!("\x07");
                }
                _ => {}
            }
        }
        if overflow {
            os::println!("sh: command too long (maximum {} bytes)", os::MAX_ARGS);
            continue;
        }
        let command = input.text().trim();
        if command.is_empty() {
            continue;
        }
        if command == "exit" {
            match shell.shutdown() {
                Ok(()) => return 0,
                Err(error) => {
                    os::println!("sh: exit cleanup: {}", os::error_message(error));
                    continue;
                }
            }
        }
        shell.history.push(input);
        match shell.execute(command, 0) {
            Ok(_) => {}
            Err(error) => os::println!(
                "sh: {}: {}",
                command.split_whitespace().next().expect("command"),
                os::error_message(error)
            ),
        }
    }
}
