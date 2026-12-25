#![no_std]
#![no_main]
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
}

impl Shell {
    fn execute(&mut self, command: &str, depth: usize) -> os::Result<i32> {
        let (name, rest) = command
            .split_once(char::is_whitespace)
            .map_or((command, ""), |(name, rest)| (name, rest.trim_start()));
        match name {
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
                self.variables.unset(rest).map_err(error)?;
                return Ok(0);
            }
            "source" => {
                let path = self.variables.expand(rest).map_err(error)?;
                return self.source(path.text(), depth);
            }
            "history" | "exit" | "pwd" => return Err(os::INVALID),
            _ => {}
        }
        let expanded = self.variables.expand(command).map_err(error)?;
        os::shell::run(expanded.text())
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
    os::println!(
        "Minik shell. Type help. cd/pwd select relative paths; RAM files disappear on reboot."
    );
    let mut shell = Shell {
        history: History::new(),
        variables: Variables::new(),
    };
    loop {
        shell.history.reset_navigation();
        os::print!("minik> ");
        let mut input = Line::EMPTY;
        let mut keys = Keys::default();
        let mut overflow = false;
        loop {
            let byte = os::require(os::read_key(), "sh: read");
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
            return 0;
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
