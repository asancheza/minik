use core::fmt::Write;
use minik_apps::browser::{View, HISTORY, LINES, LINKS, ROWS, URL, WIDTH};
use minik_user::{self as os, buffer::Buffer, html::Output};

use super::{Rect, Row};

enum Error {
    Http(os::http::Error),
    Mime,
    Address,
}

impl From<os::http::Error> for Error {
    fn from(error: os::http::Error) -> Self {
        Self::Http(error)
    }
}

impl From<core::fmt::Error> for Error {
    fn from(_: core::fmt::Error) -> Self {
        Self::Http(os::http::Error::Limit)
    }
}

impl core::fmt::Display for Error {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Http(error) => write!(out, "{}", error),
            Self::Mime => out.write_str("unsupported Content-Type (need HTML or plain text)"),
            Self::Address => out.write_str("URL entry full (1100 bytes); Backspace or Ctrl-L"),
        }
    }
}

fn pages(size: usize) -> Result<&'static mut [u8], os::http::Error> {
    let pointer = os::allocate_pages(size.div_ceil(os::PAGE_SIZE))?;
    // Exclusive process-owned pages, including the HTTP client's pages, retire at exit.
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
    fn url(&self, i: usize) -> &str {
        core::str::from_utf8(&self.urls[i * URL..i * URL + self.lengths[i]])
            .expect("validated ASCII URL")
    }
}

pub struct Browser {
    client: os::http::Client,
    document: Document,
    history: &'static mut [u8],
    lengths: [usize; HISTORY],
    scrolls: [usize; HISTORY],
    selections: [usize; HISTORY],
    depth: usize,
    view: View,
    current: Buffer<URL>,
    address: Buffer<URL>,
    editing: bool,
    pub status: Buffer<256>,
    code: u16,
}

impl Browser {
    pub fn new() -> Result<Self, os::http::Error> {
        let mut browser = Self {
            client: os::http::Client::new()?,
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
            lengths: [0; HISTORY],
            scrolls: [0; HISTORY],
            selections: [0; HISTORY],
            depth: 0,
            view: View::default(),
            current: Buffer::default(),
            address: Buffer::default(),
            editing: true,
            status: Buffer::default(),
            code: 0,
        };
        browser
            .status
            .write_str("TYPE HTTP[S] URL THEN ENTER; CTRL-L: NEW URL")?;
        Ok(browser)
    }

    fn load(&mut self, url: &str) -> Result<(), Error> {
        let response = self.client.get(url)?;
        let mut plain = false;
        // Do not replace the previous document on transport or explicit MIME failure.
        for header in response.headers().split(|&b| b == b'\n') {
            if let Some(colon) = header.iter().position(|&b| b == b':') {
                if header[..colon].eq_ignore_ascii_case(b"content-type") {
                    let mime = header[colon + 1..]
                        .split(|&b| b == b';')
                        .next()
                        .unwrap_or_default()
                        .trim_ascii();
                    if ![
                        b"text/html".as_slice(),
                        b"text/plain",
                        b"application/xhtml+xml",
                    ]
                    .iter()
                    .any(|supported| mime.eq_ignore_ascii_case(supported))
                    {
                        return Err(Error::Mime);
                    }
                    plain = mime.eq_ignore_ascii_case(b"text/plain");
                }
            }
        }
        self.document.count = 0;
        self.document.links = 0;
        self.document.omitted = false;
        if plain {
            os::html::render_text_to(response.body(), &mut self.document);
        } else {
            os::html::render_to(response.body(), &response.url, &mut self.document);
        }
        self.current.clear();
        write!(self.current, "{}", response.url)?;
        self.address.clear();
        self.address.write_str(self.current.text())?;
        self.editing = false;
        self.code = response.status;
        self.view = View::default();
        self.status.clear();
        if self.code >= 400 {
            write!(self.status, "HTTP ERROR {}; RESPONSE BODY SHOWN", self.code)?;
        } else {
            self.status
                .write_str("PAGE LOADED; HTML TEXT SUBSET (NO JS/CSS/FORMS/IMAGES)")?;
        }
        Ok(())
    }

    fn navigate(&mut self, target: &str) -> Result<(), Error> {
        if self.depth == HISTORY && !self.current.bytes().is_empty() {
            self.status.clear();
            self.status
                .write_str("HISTORY FULL (16); GO BACK BEFORE NAVIGATING")?;
            return Ok(());
        }
        let mut previous = Buffer::<URL>::default();
        previous.write_str(self.current.text())?;
        let (scroll, selected) = (self.view.scroll, self.view.selected);
        self.load(target)?;
        if !previous.bytes().is_empty() {
            let i = self.depth;
            self.history[i * URL..i * URL + previous.bytes().len()]
                .copy_from_slice(previous.bytes());
            self.lengths[i] = previous.bytes().len();
            self.scrolls[i] = scroll;
            self.selections[i] = selected;
            self.depth += 1;
        }
        Ok(())
    }

    pub fn initial(&mut self, url: &str) {
        let result = self.load(url);
        self.report(result);
    }

    fn report(&mut self, result: Result<(), Error>) {
        if let Err(error) = result {
            self.status.clear();
            write!(self.status, "ERROR (PAGE UNCHANGED): {}", error)
                .expect("bounded HTTP diagnostic");
            os::eprintln!("browser: {}", error);
        }
        os::println!(
            "browser: state HTTP={} lines={} links={} scroll={} selected={} history={} edit={} truncated={} status={}",
            self.code, self.document.count, self.document.links, self.view.scroll,
            self.view.selected, self.depth, self.editing, self.document.omitted, self.status.text()
        );
    }

    pub fn key(&mut self, code: u64, bytes: &[u8]) -> bool {
        if code & 128 != 0 {
            return false;
        }
        let result = self.handle(code, bytes);
        self.report(result);
        true
    }

    fn handle(&mut self, code: u64, bytes: &[u8]) -> Result<(), Error> {
        if bytes == [12] {
            self.address.clear();
            self.editing = true;
            self.status.clear();
            self.status
                .write_str("ENTER: FETCH; ESC: CANCEL; URL LIMIT 1100 BYTES")?;
        } else if self.editing {
            match bytes {
                [27] => {
                    self.editing = false;
                    self.address.clear();
                    self.address.write_str(self.current.text())?;
                    self.status.clear();
                    self.status.write_str("URL EDIT CANCELLED")?;
                }
                [13] => {
                    let mut target = Buffer::<URL>::default();
                    target.write_str(self.address.text())?;
                    return self.navigate(target.text());
                }
                [8] | [127] => {
                    let mut shortened = Buffer::<URL>::default();
                    shortened.write_str(
                        &self.address.text()[..self.address.bytes().len().saturating_sub(1)],
                    )?;
                    self.address = shortened;
                }
                [byte] if (0x20..=0x7e).contains(byte) => {
                    self.address
                        .write_char(char::from(*byte))
                        .map_err(|_| Error::Address)?;
                }
                _ => {}
            }
        } else {
            match code {
                0x148 => self.view.select(
                    false,
                    &self.document.positions[..self.document.links],
                    self.document.count,
                ),
                0x150 => self.view.select(
                    true,
                    &self.document.positions[..self.document.links],
                    self.document.count,
                ),
                0x149 => self.view.scroll_by(false, ROWS, self.document.count),
                0x151 => self.view.scroll_by(true, ROWS, self.document.count),
                _ => match bytes {
                    [b'j'] | [b'k'] => self.view.select(
                        bytes == b"j",
                        &self.document.positions[..self.document.links],
                        self.document.count,
                    ),
                    [b'u'] | [b'd'] => self.view.scroll_by(bytes == b"d", 1, self.document.count),
                    [13] if self.document.links > 0 => {
                        let mut target = Buffer::<URL>::default();
                        target.write_str(self.document.url(self.view.selected))?;
                        return self.navigate(target.text());
                    }
                    [b'b'] | [8] | [127] => {
                        if self.depth == 0 {
                            self.status.clear();
                            self.status.write_str("NO PREVIOUS PAGE")?;
                        } else {
                            let i = self.depth - 1;
                            let mut target = Buffer::<URL>::default();
                            target.write_str(
                                core::str::from_utf8(
                                    &self.history[i * URL..i * URL + self.lengths[i]],
                                )
                                .expect("validated history URL"),
                            )?;
                            self.load(target.text())?;
                            self.depth = i;
                            self.view.restore(
                                self.scrolls[i],
                                self.selections[i],
                                self.document.count,
                                self.document.links,
                            );
                        }
                    }
                    [b'r'] if !self.current.bytes().is_empty() => {
                        let mut target = Buffer::<URL>::default();
                        target.write_str(self.current.text())?;
                        return self.load(target.text());
                    }
                    _ => {}
                },
            }
        }
        Ok(())
    }

    pub fn loading(&mut self) {
        self.status.clear();
        self.status
            .write_str("LOADING: SYNCHRONOUS HTTP/TLS; INPUT/WM PAUSED UNTIL RETURN")
            .expect("bounded label");
    }

    pub fn will_load(&self, bytes: &[u8]) -> bool {
        let can_navigate = self.depth < HISTORY || self.current.bytes().is_empty();
        if self.editing {
            return bytes == [13] && can_navigate;
        }
        match bytes {
            [13] => self.document.links > 0 && can_navigate,
            [b'r'] => !self.current.bytes().is_empty(),
            [b'b'] | [8] | [127] => self.depth > 0,
            _ => false,
        }
    }

    pub fn input_loss(&mut self) {
        self.status.clear();
        self.status
            .write_str("PS/2 INPUT LOST; MODIFIERS RESET; RETRY INPUT")
            .expect("bounded label");
    }

    pub fn draw(&self, row: &mut Row<'_>, r: Rect, active: bool) {
        let x = r.x + 12;
        let y = r.y + 34;
        let address = self.address.text();
        let offset = address.len().saturating_sub(WIDTH - 6);
        row.small_text(x, y, if self.editing { "URL> " } else { "URL: " }, 0x153448);
        row.small_text(x + 30, y, &address[offset..], 0x153448);
        if self.editing && active {
            row.rect(
                Rect {
                    x: x + 30 + (address.len() - offset) as i32 * 6,
                    y: y + 7,
                    w: 5,
                    h: 1,
                },
                0x153448,
            );
        }
        row.small_text(
            x,
            y + 14,
            "CTRL-L URL  UP/DOWN LINKS  ENTER FOLLOW  B BACK  R RELOAD  PGUP/DN SCROLL",
            0x153448,
        );
        for line in 0..ROWS {
            let index = self.view.scroll + line;
            let selected =
                self.document.links > 0 && index == self.document.positions[self.view.selected];
            let ly = y + 28 + line as i32 * 9;
            if selected {
                row.rect(
                    Rect {
                        x,
                        y: ly,
                        w: WIDTH as i32 * 6,
                        h: 9,
                    },
                    if active { 0x167b80 } else { 0x435d70 },
                );
            }
            if index < self.document.count {
                let text =
                    core::str::from_utf8(&self.document.text[index * WIDTH..(index + 1) * WIDTH])
                        .expect("ASCII HTML renderer");
                row.small_text(x, ly, text, if selected { 0xffffff } else { 0x153448 });
            }
        }
        let target = if self.document.links == 0 {
            "NO SUPPORTED LINKS"
        } else {
            self.document.url(self.view.selected)
        };
        row.small_text(x, y + 176, &target[..target.len().min(WIDTH)], 0x153448);
        if target.len() > WIDTH {
            row.small_text(x + (WIDTH - 3) as i32 * 6, y + 176, "...", 0xb00000);
        }
        for (i, chunk) in self.status.bytes().chunks(80).enumerate() {
            row.small_text(
                x,
                y + 190 + i as i32 * 9,
                core::str::from_utf8(chunk).expect("ASCII status"),
                0xb00000,
            );
        }
        let mut info = Buffer::<128>::default();
        write!(
            info,
            "HTTP {} ROW {}/{} LINK {}/{} BACK {}/16{}",
            self.code,
            self.view.scroll + usize::from(self.document.count > 0),
            self.document.count,
            usize::from(self.document.links > 0) * (self.view.selected + 1),
            self.document.links,
            self.depth,
            if self.document.omitted {
                " TRUNCATED"
            } else {
                ""
            }
        )
        .expect("bounded label");
        row.small_text(x, y + 230, info.text(), 0x153448);
        row.small_text(
            x,
            y + 244,
            "LIMITS: 1024 ROWS / 64 LINKS / 256K BODY; ASCII; NO JS/CSS/FORMS",
            0x153448,
        );
    }
}
