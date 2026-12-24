#![no_std]
#![no_main]
use core::fmt::{self, Write};
use minik_user::{self as os, buffer::Buffer, html::Output};
os::entry!(main);

const WIDTH: usize = 76;
const ROWS: usize = 16;
const LINES: usize = 1024;
const LINKS: usize = 64;
const URL: usize = 1100;
const HISTORY: usize = 16;

fn pages(size: usize) -> Result<&'static mut [u8], os::http::Error> {
    let pointer = os::allocate_pages(size.div_ceil(os::PAGE_SIZE))?;
    // Each allocation is exclusive process-owned storage, reclaimed at exit.
    Ok(unsafe { core::slice::from_raw_parts_mut(pointer, size) })
}

struct Document {
    text: &'static mut [u8],
    urls: &'static mut [u8],
    count: usize,
    links: usize,
    lengths: [usize; LINKS],
    positions: [usize; LINKS],
    omitted: bool,
}

impl Output for Document {
    fn interactive(&self) -> bool {
        true
    }

    fn line(&mut self, line: &str) {
        if self.count == LINES {
            self.omitted = true;
            return;
        }
        let row = &mut self.text[self.count * WIDTH..(self.count + 1) * WIDTH];
        row.fill(b' ');
        row[..line.len()].copy_from_slice(line.as_bytes());
        self.count += 1;
    }

    fn link(&mut self, url: &str) -> Option<usize> {
        if self.links == LINKS || self.count == LINES {
            self.omitted = true;
            return None;
        }
        let i = self.links;
        self.urls[i * URL..i * URL + url.len()].copy_from_slice(url.as_bytes());
        self.lengths[i] = url.len();
        self.positions[i] = self.count;
        self.links += 1;
        Some(self.links)
    }
}

impl Document {
    fn url(&self, index: usize) -> &str {
        core::str::from_utf8(&self.urls[index * URL..index * URL + self.lengths[index]])
            .expect("validated ASCII URL")
    }
}

struct Browser {
    document: Document,
    history: &'static mut [u8],
    history_len: [usize; HISTORY],
    history_scroll: [usize; HISTORY],
    history_selected: [usize; HISTORY],
    depth: usize,
    selected: usize,
    scroll: usize,
    current: Buffer<URL>,
    status: Buffer<256>,
    code: u16,
}

fn row(frame: &mut Buffer<4096>, args: fmt::Arguments<'_>) -> fmt::Result {
    let mut line = Buffer::<1536>::default();
    line.write_fmt(args)?;
    for &byte in line.bytes().iter().take(WIDTH) {
        frame.write_char(if (0x20..=0x7e).contains(&byte) {
            char::from(byte)
        } else {
            '.'
        })?;
    }
    frame.write_str("\x1b[0m\x1b[K\n")
}

impl Browser {
    fn load(&mut self, client: &mut os::http::Client, url: &str) -> Result<(), os::http::Error> {
        let response = client.get(url)?;
        self.document.count = 0;
        self.document.links = 0;
        self.document.omitted = false;
        os::html::render_to(response.body(), &response.url, &mut self.document);
        self.current.clear();
        write!(self.current, "{}", response.url)?;
        self.code = response.status;
        self.scroll = 0;
        self.selected = 0;
        self.status.clear();
        if self.code >= 400 {
            write!(
                self.status,
                "HTTP error {}; Back or select another link",
                self.code
            )?;
        }
        Ok(())
    }

    fn reveal(&mut self) {
        if self.document.links > 0 {
            let line = self.document.positions[self.selected];
            if line < self.scroll || line >= self.scroll + ROWS {
                self.scroll = line.saturating_sub(ROWS / 2);
            }
        }
        self.scroll = self.scroll.min(self.document.count.saturating_sub(ROWS));
    }

    fn render(&self) -> fmt::Result {
        let mut frame = Buffer::<4096>::default();
        frame.write_str("\x1b[H\x1b[1;36m")?;
        row(
            &mut frame,
            format_args!(
                "MINIK BROWSER | HTTP {} | {}",
                self.code,
                self.current.text()
            ),
        )?;
        row(
            &mut frame,
            format_args!("Arrows/j/k: links  Enter: follow  Left/Bksp/b: back  r: reload  q: quit"),
        )?;
        row(
            &mut frame,
            format_args!("PgUp/PgDn/K/J: scroll  u/d: line scroll | 80x24 minimum"),
        )?;
        row(
            &mut frame,
            format_args!(
                "Lines {}-{}/{} | Link {}/{} | History {}/16",
                self.scroll + usize::from(self.document.count > 0),
                (self.scroll + ROWS).min(self.document.count),
                self.document.count,
                usize::from(self.document.links > 0) * (self.selected + 1),
                self.document.links,
                self.depth
            ),
        )?;
        for index in self.scroll..self.scroll + ROWS {
            if index < self.document.count {
                if self.document.links > 0 && index == self.document.positions[self.selected] {
                    frame.write_str("\x1b[7m")?;
                }
                let line =
                    core::str::from_utf8(&self.document.text[index * WIDTH..(index + 1) * WIDTH])
                        .map_err(|_| fmt::Error)?;
                row(&mut frame, format_args!("{}", line))?;
            } else {
                row(&mut frame, format_args!(""))?;
            }
        }
        row(
            &mut frame,
            format_args!(
                "{}",
                if self.document.links == 0 {
                    "No supported links"
                } else {
                    self.document.url(self.selected)
                }
            ),
        )?;
        row(&mut frame, format_args!("{}", self.status.text()))?;
        row(
            &mut frame,
            format_args!(
                "{} | no JS/forms/login",
                if self.document.omitted {
                    "TRUNCATED: 1024 lines / 64 selectable links"
                } else {
                    "Limits: 1024 lines/64 links/256KiB body"
                }
            ),
        )?;
        frame.write_str("\x1b[K")?;
        os::write(frame.bytes()).map_err(|_| fmt::Error)?;
        Ok(())
    }

    fn navigate(
        &mut self,
        client: &mut os::http::Client,
        back: bool,
    ) -> Result<(), os::http::Error> {
        let mut target = Buffer::<URL>::default();
        if back {
            if self.depth == 0 {
                self.status.write_str("No previous page")?;
                return Ok(());
            }
            let i = self.depth - 1;
            target.write_str(
                core::str::from_utf8(&self.history[i * URL..i * URL + self.history_len[i]])
                    .expect("validated history URL"),
            )?;
            self.load(client, target.text())?;
            self.depth = i;
            self.scroll = self.history_scroll[i].min(self.document.count.saturating_sub(ROWS));
            self.selected = self.history_selected[i].min(self.document.links.saturating_sub(1));
        } else if self.document.links > 0 {
            if self.depth == HISTORY {
                self.status
                    .write_str("History limit (16); go back before following more links")?;
                return Ok(());
            }
            target.write_str(self.document.url(self.selected))?;
            let mut previous = Buffer::<URL>::default();
            previous.write_str(self.current.text())?;
            let (scroll, selected) = (self.scroll, self.selected);
            self.load(client, target.text())?;
            let i = self.depth;
            self.history[i * URL..i * URL + previous.bytes().len()]
                .copy_from_slice(previous.bytes());
            self.history_len[i] = previous.bytes().len();
            self.history_scroll[i] = scroll;
            self.history_selected[i] = selected;
            self.depth += 1;
        }
        Ok(())
    }
}

fn interactive(url: &str) -> Result<i32, os::http::Error> {
    let mut client = os::http::Client::new()?;
    let mut browser = Browser {
        document: Document {
            text: pages(LINES * WIDTH)?,
            urls: pages(LINKS * URL)?,
            count: 0,
            links: 0,
            lengths: [0; LINKS],
            positions: [0; LINKS],
            omitted: false,
        },
        history: pages(HISTORY * URL)?,
        history_len: [0; HISTORY],
        history_scroll: [0; HISTORY],
        history_selected: [0; HISTORY],
        depth: 0,
        selected: 0,
        scroll: 0,
        current: Buffer::default(),
        status: Buffer::default(),
        code: 0,
    };
    browser.load(&mut client, url)?;
    let screen = os::terminal::Screen::enter();
    let mut keys = os::terminal::Keys::default();
    loop {
        browser.render()?;
        let byte = loop {
            if let Some(byte) = keys.decode(os::read_key()?) {
                break byte;
            }
        };
        browser.status.clear();
        let result = match byte {
            b'q' | 3 => {
                drop(screen);
                return http_status(browser.code);
            }
            b'j' | b'k' => {
                browser.selected = if byte == b'j' {
                    (browser.selected + 1).min(browser.document.links.saturating_sub(1))
                } else {
                    browser.selected.saturating_sub(1)
                };
                browser.reveal();
                Ok(())
            }
            b'J' | b'K' | b'u' | b'd' => {
                let amount = if matches!(byte, b'u' | b'd') { 1 } else { ROWS };
                browser.scroll = if matches!(byte, b'J' | b'd') {
                    (browser.scroll + amount).min(browser.document.count.saturating_sub(ROWS))
                } else {
                    browser.scroll.saturating_sub(amount)
                };
                Ok(())
            }
            b'\r' | b'\n' => browser.navigate(&mut client, false),
            b'b' | 8 | 127 => browser.navigate(&mut client, true),
            b'r' => {
                let mut target = Buffer::<URL>::default();
                target.write_str(browser.current.text())?;
                browser.load(&mut client, target.text())
            }
            _ => Ok(()),
        };
        if let Err(error) = result {
            browser.status.clear();
            write!(browser.status, "Error: {}", error)?;
        }
    }
}

fn http_status(code: u16) -> Result<i32, os::http::Error> {
    if code >= 400 {
        let mut message = Buffer::<64>::default();
        writeln!(message, "browse: HTTP status {}", code)?;
        os::write_all(2, message.bytes())?;
        Ok(22)
    } else {
        Ok(0)
    }
}

fn run(url: &str, dump: bool) -> Result<i32, os::http::Error> {
    if !dump && os::is_console(0)? && os::is_console(1)? {
        return interactive(url);
    }
    let response = os::http::get(url)?;
    os::println!("HTTP {} | {}", response.status, response.url);
    os::html::render(response.body(), &response.url);
    http_status(response.status)
}

fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "browse: args");
    let mut parts = args.split_whitespace().skip(1);
    let first = parts.next();
    let dump = first == Some("--dump");
    let url = if dump { parts.next() } else { first };
    let Some(url) = url.filter(|_| parts.next().is_none()) else {
        os::println!("usage: browse [--dump] http[s]://HOST[:PORT]/PATH");
        return 2;
    };
    match run(url, dump) {
        Ok(status) => status,
        Err(error) => {
            let mut message = Buffer::<512>::default();
            writeln!(message, "browse: {}", error).expect("bounded HTTP diagnostic");
            os::require(os::write_all(2, message.bytes()), "browse: stderr");
            1
        }
    }
}
