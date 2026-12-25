//! Bounded shell-local state; no allocation or argument unquoting.

pub const INPUT: usize = 256;
pub const HISTORY: usize = 8;
pub const VARIABLES: usize = 8;
pub const BUILTINS: &[&str] = &[
    "exit", "history", "set", "unset", "export", "terminal", "source", "cd", "pwd", "jobs", "fg",
    "kill",
];

pub fn job_id(text: &str) -> Result<u64, Error> {
    let digits = text.strip_prefix('%').ok_or(Error::Invalid)?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Error::Invalid);
    }
    digits
        .parse::<u64>()
        .ok()
        .filter(|&id| id != 0)
        .ok_or(Error::Invalid)
}

pub fn script(bytes: &[u8]) -> Result<&str, Error> {
    if bytes.len() > 4096 || !bytes.is_ascii() {
        return Err(Error::TooLarge);
    }
    let text = core::str::from_utf8(bytes).map_err(|_| Error::Invalid)?;
    if text.lines().any(|line| line.len() > INPUT) {
        return Err(Error::TooLarge);
    }
    Ok(text)
}

#[derive(Clone, Copy)]
pub struct Line {
    pub bytes: [u8; INPUT],
    pub len: usize,
}

impl Line {
    pub const EMPTY: Self = Self {
        bytes: [0; INPUT],
        len: 0,
    };

    pub fn text(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).expect("validated shell text")
    }

    pub fn append(&mut self, bytes: &[u8]) -> Result<(), Error> {
        if self.len + bytes.len() > INPUT {
            return Err(Error::TooLarge);
        }
        self.bytes[self.len..self.len + bytes.len()].copy_from_slice(bytes);
        self.len += bytes.len();
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Invalid,
    TooLarge,
    Undefined,
}

pub struct History {
    pub lines: [Line; HISTORY],
    pub count: usize,
    cursor: usize,
    draft: Line,
}

impl Default for History {
    fn default() -> Self {
        Self::new()
    }
}

impl History {
    pub const fn new() -> Self {
        Self {
            lines: [Line::EMPTY; HISTORY],
            count: 0,
            cursor: 0,
            draft: Line::EMPTY,
        }
    }

    pub fn push(&mut self, line: Line) {
        if line.len != 0 && (self.count == 0 || self.lines[self.count - 1].text() != line.text()) {
            if self.count == HISTORY {
                self.lines.copy_within(1..HISTORY, 0);
                self.count -= 1;
            }
            self.lines[self.count] = line;
            self.count += 1;
        }
        self.cursor = self.count;
    }

    pub fn navigate(&mut self, current: Line, up: bool) -> Line {
        if up {
            if self.cursor == self.count {
                self.draft = current;
            }
            self.cursor = self.cursor.saturating_sub(1);
        } else {
            if self.cursor == self.count {
                self.draft = current;
            }
            self.cursor = (self.cursor + 1).min(self.count);
        }
        if self.cursor == self.count {
            self.draft
        } else {
            self.lines[self.cursor]
        }
    }

    pub fn reset_navigation(&mut self) {
        self.cursor = self.count;
        self.draft = Line::EMPTY;
    }
}

#[derive(Clone, Copy)]
struct Variable {
    name: [u8; 16],
    name_len: usize,
    value: [u8; 128],
    value_len: usize,
}

impl Variable {
    const EMPTY: Self = Self {
        name: [0; 16],
        name_len: 0,
        value: [0; 128],
        value_len: 0,
    };
}

pub struct Variables {
    entries: [Variable; VARIABLES],
}

impl Default for Variables {
    fn default() -> Self {
        Self::new()
    }
}

fn name_valid(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 16
        && name
            .bytes()
            .enumerate()
            .all(|(i, b)| b == b'_' || b.is_ascii_alphabetic() || (i != 0 && b.is_ascii_digit()))
}

impl Variables {
    pub const fn new() -> Self {
        Self {
            entries: [Variable::EMPTY; VARIABLES],
        }
    }

    pub fn set(&mut self, name: &str, value: &str) -> Result<(), Error> {
        if !name_valid(name)
            || !value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b" _-./:@%,+=!?".contains(&b))
        {
            return Err(Error::Invalid);
        }
        if value.len() > 128 {
            return Err(Error::TooLarge);
        }
        let index = self
            .entries
            .iter()
            .position(|v| &v.name[..v.name_len] == name.as_bytes())
            .or_else(|| self.entries.iter().position(|v| v.name_len == 0))
            .ok_or(Error::TooLarge)?;
        let mut entry = Variable::EMPTY;
        entry.name[..name.len()].copy_from_slice(name.as_bytes());
        entry.name_len = name.len();
        entry.value[..value.len()].copy_from_slice(value.as_bytes());
        entry.value_len = value.len();
        self.entries[index] = entry;
        Ok(())
    }

    pub fn unset(&mut self, name: &str) -> Result<(), Error> {
        if !name_valid(name) {
            return Err(Error::Invalid);
        }
        let entry = self
            .entries
            .iter_mut()
            .find(|v| &v.name[..v.name_len] == name.as_bytes())
            .ok_or(Error::Undefined)?;
        *entry = Variable::EMPTY;
        Ok(())
    }

    pub fn each(&self, mut visit: impl FnMut(&str, &str)) {
        for v in self.entries.iter().filter(|v| v.name_len != 0) {
            visit(
                core::str::from_utf8(&v.name[..v.name_len]).expect("ASCII name"),
                core::str::from_utf8(&v.value[..v.value_len]).expect("ASCII value"),
            );
        }
    }

    pub fn expand(&self, text: &str) -> Result<Line, Error> {
        if text.len() > INPUT || !text.is_ascii() {
            return Err(Error::TooLarge);
        }
        let mut output = Line::EMPTY;
        let bytes = text.as_bytes();
        let (mut i, mut quote, mut escaped, mut depth) = (0, 0, false, 0usize);
        let mut python = python_source(text);
        while i < bytes.len() {
            let b = bytes[i];
            if !escaped && quote == 0 && depth == 0 {
                let boundary = i == 0 || bytes[i - 1].is_ascii_whitespace();
                if boundary && b == b'|' && bytes.get(i + 1).is_some_and(u8::is_ascii_whitespace) {
                    python = python_source(&text[i + 1..]);
                }
                if !python && boundary && text[i..].starts_with("${") {
                    let end = text[i + 2..].find('}').ok_or(Error::Invalid)? + i + 2;
                    if end + 1 == bytes.len() || bytes[end + 1].is_ascii_whitespace() {
                        let name = &text[i + 2..end];
                        if !name_valid(name) {
                            return Err(Error::Invalid);
                        }
                        let v = self
                            .entries
                            .iter()
                            .find(|v| &v.name[..v.name_len] == name.as_bytes())
                            .ok_or(Error::Undefined)?;
                        output.append(&v.value[..v.value_len])?;
                        i = end + 1;
                        continue;
                    }
                }
            }
            output.append(&[b])?;
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if quote != 0 {
                if b == quote {
                    quote = 0;
                }
            } else if b == b'\'' || b == b'"' {
                quote = b;
            } else if b"([{".contains(&b) {
                depth += 1;
            } else if b")]}".contains(&b) {
                depth = depth.saturating_sub(1);
            }
            i += 1;
        }
        Ok(output)
    }
}

fn python_source(text: &str) -> bool {
    let mut words = text.split_whitespace();
    matches!(words.next(), Some("python" | "/bin/python")) && words.next() == Some("-c")
}

pub struct Completion {
    pub line: Line,
    pub matches: usize,
    prefix: Line,
}

impl Completion {
    pub fn new(prefix: Line) -> Self {
        Self {
            line: Line::EMPTY,
            matches: 0,
            prefix,
        }
    }

    pub fn candidate(&mut self, name: &str) {
        if !name.is_ascii() || !name.starts_with(self.prefix.text()) || name.len() > INPUT {
            return;
        }
        if self.matches == 0 {
            self.line
                .append(name.as_bytes())
                .expect("bounded candidate");
        } else {
            self.line.len = self.line.bytes[..self.line.len]
                .iter()
                .zip(name.bytes())
                .take_while(|(a, b)| **a == *b)
                .count();
        }
        self.matches += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str) -> Line {
        let mut line = Line::EMPTY;
        line.append(text.as_bytes()).unwrap();
        line
    }

    #[test]
    fn history_eviction_duplicate_and_draft() {
        let mut h = History::new();
        assert_eq!(h.navigate(line("fresh"), false).text(), "fresh");
        for i in 0..10 {
            h.push(line(&std::format!("echo {i}")));
        }
        h.push(line("echo 9"));
        assert_eq!(h.navigate(line("kept"), false).text(), "kept");
        assert_eq!(h.count, 8);
        assert_eq!(h.lines[0].text(), "echo 2");
        assert_eq!(h.navigate(line("draft"), true).text(), "echo 9");
        assert_eq!(h.navigate(Line::EMPTY, true).text(), "echo 8");
        h.navigate(Line::EMPTY, false);
        assert_eq!(h.navigate(Line::EMPTY, false).text(), "draft");
        h.navigate(Line::EMPTY, true);
        h.navigate(Line::EMPTY, true);
        h.reset_navigation();
        assert_eq!(h.navigate(Line::EMPTY, true).text(), "echo 9");
    }

    #[test]
    fn expansion_preserves_raw_quotes_and_python() {
        let mut v = Variables::new();
        v.set("X", "hello world").unwrap();
        assert_eq!(v.expand("echo ${X}").unwrap().text(), "echo hello world");
        for text in [
            "echo '${X}' \"${X}\" prefix${X}",
            "python -c print('${X}', {'x': '|'}); # ${X}",
            "/bin/python -c print(42) # ${MISSING}",
        ] {
            assert_eq!(v.expand(text).unwrap().text(), text);
        }
        assert_eq!(
            v.expand("echo ${X} | python -c print('${X}') | echo ${X}")
                .unwrap()
                .text(),
            "echo hello world | python -c print('${X}') | echo hello world"
        );
        assert_eq!(v.expand("echo ${MISSING}").err(), Some(Error::Undefined));
        assert_eq!(v.expand("echo ${X").err(), Some(Error::Invalid));
        v.unset("X").unwrap();
        assert_eq!(v.expand("echo ${X}").err(), Some(Error::Undefined));
    }

    #[test]
    fn variable_capacity_and_expansion_bound() {
        let mut v = Variables::new();
        for i in 0..VARIABLES {
            v.set(&std::format!("V{i}"), "a").unwrap();
        }
        assert_eq!(v.set("NINTH", "a"), Err(Error::TooLarge));
        v.set("V0", &"a".repeat(128)).unwrap();
        assert_eq!(v.expand("${V0} ${V0}").err(), Some(Error::TooLarge));
        assert_eq!(v.set("V0", "| cat"), Err(Error::Invalid));
        assert_eq!(v.set("1X", "a"), Err(Error::Invalid));
        assert_eq!(v.set("V0", &"a".repeat(129)), Err(Error::TooLarge));
        v.unset("V1").unwrap();
        v.set("NEW", "").unwrap();
        assert_eq!(v.expand("echo ${NEW}").unwrap().text(), "echo ");
        assert!(v.expand(&"a".repeat(INPUT)).is_ok());
        assert_eq!(
            v.expand(&"a".repeat(INPUT + 1)).err(),
            Some(Error::TooLarge)
        );
    }

    #[test]
    fn completion_uses_common_prefix_without_guessing() {
        let mut c = Completion::new(line("ca"));
        c.candidate("echo");
        assert_eq!(c.matches, 0);
        c.candidate("cat");
        c.candidate("catch");
        assert_eq!(c.line.text(), "cat");
        assert_eq!(c.matches, 2);
        c.candidate("cargo");
        assert_eq!(c.line.text(), "ca");
    }

    #[test]
    fn script_exact_file_and_line_bounds() {
        assert!(script(&vec![b'\n'; 4096]).is_ok());
        assert_eq!(script(&vec![b'\n'; 4097]), Err(Error::TooLarge));
        assert!(script(&vec![b'x'; INPUT]).is_ok());
        assert_eq!(script(&vec![b'x'; INPUT + 1]), Err(Error::TooLarge));
        assert_eq!(script(b"echo valid\n\xff"), Err(Error::TooLarge));
    }

    #[test]
    fn job_identifiers_are_explicit_bounded_and_unambiguous() {
        assert_eq!(job_id("%1"), Ok(1));
        assert_eq!(job_id("%18446744073709551615"), Ok(u64::MAX));
        for text in [
            "",
            "1",
            "%0",
            "%-1",
            "%1 extra",
            "%",
            "%18446744073709551616",
        ] {
            assert_eq!(job_id(text), Err(Error::Invalid));
        }
    }
}
