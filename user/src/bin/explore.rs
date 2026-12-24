#![no_std]
#![no_main]
use core::fmt::{self, Write};
use minik_user::{self as os, buffer::Buffer};
os::entry!(main);

const ROWS: usize = 16;

#[derive(PartialEq, Eq)]
enum Mode {
    Files,
    Processes,
    Preview,
}

struct Screen;

impl Screen {
    fn enter() -> Self {
        os::print!("\x1b[?1049h\x1b[?25l\x1b[2J\x1b[H");
        Self
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        os::print!("\x1b[0m\x1b[?25h\x1b[?1049l");
    }
}

struct Explorer {
    path: Buffer<{ os::MAX_PATH }>,
    files: [os::DirectoryEntry; 64],
    file_count: usize,
    selected: usize,
    processes: [os::ProcessInfo; 16],
    process_count: usize,
    memory: os::MemoryInfo,
    mode: Mode,
    preview: [u8; os::FILE_CAPACITY],
    preview_len: usize,
    preview_lines: usize,
    scroll: usize,
    status: Buffer<160>,
}

fn row(frame: &mut Buffer<4096>, args: fmt::Arguments<'_>) -> fmt::Result {
    let mut line = Buffer::<256>::default();
    line.write_fmt(args)?;
    for byte in line.bytes().iter().take(76) {
        frame.write_char(if (0x20..=0x7e).contains(byte) {
            char::from(*byte)
        } else {
            '.'
        })?;
    }
    frame.write_str("\x1b[0m\x1b[K\n")
}

fn preview_lines(bytes: &[u8], mut visit: impl FnMut(&[u8])) -> usize {
    let mut start = 0;
    let mut count = 0;
    for (i, byte) in bytes.iter().enumerate() {
        if *byte == b'\n' || i - start == 75 {
            let end = if *byte == b'\n' { i } else { i + 1 };
            visit(&bytes[start..end]);
            count += 1;
            start = i + 1;
        }
    }
    if start < bytes.len() || bytes.is_empty() {
        visit(&bytes[start..]);
        count += 1;
    }
    count
}

impl Explorer {
    fn directory(&mut self, path: &str) -> os::Result<()> {
        let mut files = [os::DirectoryEntry::EMPTY; 64];
        let mut count = 0;
        while let Some(entry) = os::read_dir(path, count)? {
            *files.get_mut(count).ok_or(os::TOO_LARGE)? = entry;
            count += 1;
        }
        let mut next = Buffer::default();
        next.write_str(path).map_err(|_| os::TOO_LARGE)?;
        self.path = next;
        self.files = files;
        self.file_count = count;
        self.selected = 0;
        self.mode = Mode::Files;
        Ok(())
    }

    fn refresh(&mut self) -> os::Result<()> {
        self.memory = os::memory_info()?;
        self.process_count = 0;
        while let Some(process) = os::process_info(self.process_count)? {
            *self
                .processes
                .get_mut(self.process_count)
                .ok_or(os::TOO_LARGE)? = process;
            self.process_count += 1;
        }
        if self.mode == Mode::Files {
            let mut path = Buffer::<{ os::MAX_PATH }>::default();
            path.write_str(self.path.text())
                .map_err(|_| os::TOO_LARGE)?;
            let selected = self.selected;
            self.directory(path.text())?;
            self.selected = selected.min(self.file_count.saturating_sub(1));
        }
        Ok(())
    }

    fn open(&mut self) -> os::Result<()> {
        if self.mode != Mode::Files || self.file_count == 0 {
            return Ok(());
        }
        let entry = self.files[self.selected];
        let mut target = Buffer::<{ os::MAX_PATH }>::default();
        write!(
            target,
            "{}{}{}",
            self.path.text(),
            if self.path.text() == "/" { "" } else { "/" },
            os::name(&entry.name)?
        )
        .map_err(|_| os::TOO_LARGE)?;
        if entry.kind == 1 {
            self.directory(target.text())?;
        } else {
            if entry.size > os::FILE_CAPACITY as u64 {
                return Err(os::TOO_LARGE);
            }
            self.preview_len = os::read_file(target.text(), &mut self.preview)?;
            self.preview_lines = preview_lines(&self.preview[..self.preview_len], |_| {});
            self.scroll = 0;
            self.mode = Mode::Preview;
        }
        Ok(())
    }

    fn parent(&mut self) -> os::Result<()> {
        if self.mode == Mode::Preview {
            self.mode = Mode::Files;
        } else if self.mode == Mode::Files && self.path.text() != "/" {
            let end = self.path.text().rfind('/').ok_or(os::INVALID)?;
            let mut parent = Buffer::<{ os::MAX_PATH }>::default();
            parent
                .write_str(if end == 0 {
                    "/"
                } else {
                    &self.path.text()[..end]
                })
                .map_err(|_| os::TOO_LARGE)?;
            self.directory(parent.text())?;
        }
        Ok(())
    }

    fn move_by(&mut self, down: bool, amount: usize) {
        let (cursor, count) = if self.mode == Mode::Preview {
            (
                &mut self.scroll,
                self.preview_lines.saturating_sub(ROWS) + 1,
            )
        } else if self.mode == Mode::Files {
            (&mut self.selected, self.file_count)
        } else {
            return;
        };
        *cursor = if down {
            cursor.saturating_add(amount).min(count.saturating_sub(1))
        } else {
            cursor.saturating_sub(amount)
        };
    }

    fn render(&self) -> fmt::Result {
        let mut frame = Buffer::<4096>::default();
        frame.write_str("\x1b[H\x1b[1;36m")?;
        row(
            &mut frame,
            format_args!(
                "MINIK EXPLORER | {}",
                if self.mode == Mode::Processes {
                    "[Processes] Files"
                } else {
                    "[Files] Processes"
                }
            ),
        )?;
        row(
            &mut frame,
            format_args!(
                "Tab: switch  Arrows/j/k: move  Enter: open  Backspace: back  r: refresh  q: quit"
            ),
        )?;
        if self.mode == Mode::Processes {
            row(
                &mut frame,
                format_args!("Process snapshot | press r to refresh"),
            )?;
            row(&mut frame, format_args!("PID     PPID    STATE     NAME"))?;
        } else if self.mode == Mode::Preview {
            row(
                &mut frame,
                format_args!(
                    "Preview: {}/{}",
                    self.path.text().trim_end_matches('/'),
                    os::name(&self.files[self.selected].name).map_err(|_| fmt::Error)?
                ),
            )?;
            row(
                &mut frame,
                format_args!("Text preview | control/non-ASCII bytes shown as dots"),
            )?;
        } else {
            row(&mut frame, format_args!("Directory: {}", self.path.text()))?;
            row(&mut frame, format_args!("KIND     BYTES NAME"))?;
        }
        let start = self.selected / ROWS * ROWS;
        if self.mode == Mode::Preview {
            let mut index = 0;
            let mut printed = 0;
            let mut failed = false;
            preview_lines(&self.preview[..self.preview_len], |line| {
                if (self.scroll..self.scroll + ROWS).contains(&index) {
                    let mut display = Buffer::<80>::default();
                    for &byte in line {
                        if display
                            .write_char(if (0x20..=0x7e).contains(&byte) {
                                char::from(byte)
                            } else {
                                '.'
                            })
                            .is_err()
                        {
                            failed = true;
                        }
                    }
                    if row(&mut frame, format_args!("{}", display.text())).is_err() {
                        failed = true;
                    }
                    printed += 1;
                }
                index += 1;
            });
            if failed {
                return Err(fmt::Error);
            }
            for _ in printed..ROWS {
                row(&mut frame, format_args!(""))?;
            }
        } else {
            for i in 0..ROWS {
                let index = if self.mode == Mode::Files {
                    start + i
                } else {
                    i
                };
                if self.mode == Mode::Files && index < self.file_count {
                    let entry = &self.files[index];
                    if index == self.selected {
                        frame.write_str("\x1b[7m")?;
                    }
                    row(
                        &mut frame,
                        format_args!(
                            "{:4} {:9} {}",
                            if entry.kind == 1 { "DIR" } else { "FILE" },
                            entry.size,
                            os::name(&entry.name).map_err(|_| fmt::Error)?
                        ),
                    )?;
                } else if self.mode == Mode::Processes && index < self.process_count {
                    let p = &self.processes[index];
                    let state = match p.state {
                        1 => "ready",
                        2 => "running",
                        3 => "waiting",
                        4 => "zombie",
                        _ => "invalid",
                    };
                    row(
                        &mut frame,
                        format_args!(
                            "{:<7} {:<7} {:9} {}",
                            p.pid,
                            p.parent,
                            state,
                            os::name(&p.name).map_err(|_| fmt::Error)?
                        ),
                    )?;
                } else {
                    row(&mut frame, format_args!(""))?;
                }
            }
        }
        row(
            &mut frame,
            format_args!(
                "{} files | {} processes | free pages: {} / {}",
                self.file_count,
                self.process_count,
                self.memory.free_pages,
                self.memory.total_pages
            ),
        )?;
        row(&mut frame, format_args!("{}", self.status.text()))?;
        row(
            &mut frame,
            format_args!("Read-only explorer | 80x24 minimum | no automatic refresh or resize"),
        )?;
        frame.write_str("\x1b[K")?;
        os::write(frame.bytes()).map_err(|_| fmt::Error)?;
        Ok(())
    }
}

fn run(start: &str, processes: bool) -> os::Result<()> {
    let mut explorer = Explorer {
        path: Buffer::default(),
        files: [os::DirectoryEntry::EMPTY; 64],
        file_count: 0,
        selected: 0,
        processes: [os::ProcessInfo::EMPTY; 16],
        process_count: 0,
        memory: os::MemoryInfo::default(),
        mode: Mode::Files,
        preview: [0; os::FILE_CAPACITY],
        preview_len: 0,
        preview_lines: 0,
        scroll: 0,
        status: Buffer::default(),
    };
    explorer.directory(start)?;
    explorer.refresh()?;
    if processes {
        explorer.mode = Mode::Processes;
    }
    let _screen = Screen::enter();
    let mut escape = 0;
    explorer.render().map_err(|_| os::TOO_LARGE)?;
    loop {
        let mut byte = os::read_key()?;
        // Decode CSI/SS3 incrementally; q still works after incomplete escape input.
        if escape == 1 {
            if matches!(byte, b'[' | b'O') {
                escape = 2;
                continue;
            }
            escape = 0;
        } else if escape == 2 {
            byte = match byte {
                b'A' => b'k',
                b'B' => b'j',
                b'C' => b'\r',
                b'D' => 127,
                b'5' => {
                    escape = 5;
                    continue;
                }
                b'6' => {
                    escape = 6;
                    continue;
                }
                b'q' | 3 => byte,
                _ => {
                    escape = 0;
                    continue;
                }
            };
            escape = 0;
        } else if escape == 5 || escape == 6 {
            if byte == b'~' {
                byte = if escape == 6 { b'J' } else { b'K' };
            }
            escape = 0;
        }
        if byte == 27 {
            escape = 1;
            continue;
        }
        let result = match byte {
            b'q' | 3 => return Ok(()),
            b'j' => {
                explorer.move_by(true, 1);
                Ok(())
            }
            b'k' => {
                explorer.move_by(false, 1);
                Ok(())
            }
            b'J' => {
                explorer.move_by(true, ROWS);
                Ok(())
            }
            b'K' => {
                explorer.move_by(false, ROWS);
                Ok(())
            }
            b'\t' => {
                explorer.mode = if explorer.mode == Mode::Processes {
                    Mode::Files
                } else {
                    Mode::Processes
                };
                explorer.refresh()
            }
            b'\r' | b'\n' => explorer.open(),
            8 | 127 => explorer.parent(),
            b'r' => explorer.refresh(),
            _ => Ok(()),
        };
        explorer.status.clear();
        if let Err(error) = result {
            write!(explorer.status, "Error: {}", os::error_message(error))
                .map_err(|_| os::TOO_LARGE)?;
        }
        explorer.render().map_err(|_| os::TOO_LARGE)?;
    }
}

fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "explore: args");
    let mut parts = args.split_whitespace().skip(1);
    let option = parts.next();
    if parts.next().is_some() || option.is_some_and(|s| s.starts_with('-') && s != "--processes") {
        os::println!("usage: explore [/PATH | --processes]");
        return 2;
    }
    match run(
        if option == Some("--processes") {
            "/"
        } else {
            option.unwrap_or("/")
        },
        option == Some("--processes"),
    ) {
        Ok(()) => 0,
        Err(error) => {
            os::println!("explore: {}", os::error_message(error));
            1
        }
    }
}
