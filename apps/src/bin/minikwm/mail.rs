use super::{os, Rect, Row};
use core::fmt::Write;
use minik_apps::desktop::{Preferences, Text};
use minik_mail::{
    native::Client, Config, Error, FolderPage, Message, MessagePage, Provider, SendResult,
};

#[inline(never)]
fn model<T>(
    initialize: fn(&mut core::mem::MaybeUninit<T>) -> &mut T,
) -> os::Result<&'static mut T> {
    let pointer = os::allocate_pages(core::mem::size_of::<T>().div_ceil(os::PAGE_SIZE))?
        .cast::<core::mem::MaybeUninit<T>>();
    unsafe { Ok(initialize(&mut *pointer)) }
}

pub struct Mail {
    provider: Provider,
    client: Option<Client>,
    client_id: Text<253>,
    folders: &'static mut FolderPage,
    messages: &'static mut MessagePage,
    message: &'static mut Message,
    folder: usize,
    selected: usize,
    folder_offset: usize,
    reading: bool,
    compose: bool,
    confirming: bool,
    field: usize,
    fields: [Text<1024>; 3],
    pub status: Text<256>,
}
impl Mail {
    pub fn trace_status(&self) -> &str {
        if self.status.as_str().starts_with("Visit ") {
            "Provider device code is displayed only in the graphical window."
        } else {
            self.status.as_str()
        }
    }
    pub fn new(id: &str) -> os::Result<&'static mut Self> {
        let mut mail = Self {
            provider: Provider::Outlook,
            client: None,
            client_id: Text::default(),
            folders: model(FolderPage::init_in)?,
            messages: model(MessagePage::init_in)?,
            message: model(Message::init_in)?,
            folder: 0,
            selected: 0,
            folder_offset: 0,
            reading: false,
            compose: false,
            confirming: false,
            field: 0,
            fields: core::array::from_fn(|_| Text::default()),
            status: Text::default(),
        };
        mail.client_id.set(id).map_err(|_| os::INVALID)?;
        mail.status.set("No account connected. A registered public OAuth client ID and real provider consent are required.").expect("bounded");
        let pointer = os::allocate_pages(core::mem::size_of::<Self>().div_ceil(os::PAGE_SIZE))?
            .cast::<Self>();
        unsafe {
            pointer.write(mail);
            Ok(&mut *pointer)
        }
    }
    fn report(&mut self, result: Result<(), Error>) {
        if let Err(error) = result {
            self.status.set("").expect("empty");
            if write!(self.status, "{}", error).is_err() {
                self.status
                    .set("Mail error exceeded status capacity; operation failed.")
                    .expect("bounded");
            }
            // Do not log OAuth codes, addresses, message content or provider responses.
            os::eprintln!("mail: operation failed ({:?})", error);
        }
    }
    fn connect(&mut self) -> Result<(), Error> {
        if let Some(client) = &mut self.client {
            client.disconnect();
        }
        self.client = None;
        let config = Config {
            client_id: self.client_id.as_str(),
            tenant: "common",
        };
        let mut client = Client::new(self.provider, &config)?;
        match self.provider {
            Provider::Outlook => {
                client.begin_outlook()?;
                let device = client.device().ok_or(Error::State)?;
                self.status.set("").expect("empty");
                write!(
                    self.status,
                    "Visit {} in a trusted external browser. Code: {}. Poll after consent.",
                    device.verification_uri.as_str(),
                    device.user_code.as_str()
                )?;
            }
            Provider::Gmail => {
                // Deployment must explicitly provide a trusted loopback companion/forwarding.
                let mut url = Text::<1024>::default();
                client.begin_google(&mut url)?;
            }
        }
        self.client = Some(client);
        Ok(())
    }
    fn list(&mut self, next: bool) -> Result<(), Error> {
        let client = self.client.as_mut().ok_or(Error::NotConnected)?;
        if self.folders.len == 0 {
            return Err(Error::NotConnected);
        }
        let id = self.folders.items[self.folder].id;
        let cursor = if next {
            self.messages.next
        } else {
            minik_mail::Text::default()
        };
        client.list_into(id.as_str(), cursor.as_str(), self.messages)?;
        self.selected = 0;
        self.reading = false;
        self.status
            .set("Message list loaded. Enter reads; C composes; PageDown loads next page.")
            .expect("bounded");
        Ok(())
    }
    fn folders(&mut self) -> Result<(), Error> {
        let client = self.client.as_mut().ok_or(Error::NotConnected)?;
        client.folders_into("", self.folders)?;
        self.folder = 0;
        self.folder_offset = 0;
        if self.folders.len != 0 {
            self.list(false)?;
        } else {
            self.status
                .set("Connected; provider returned no folders.")
                .expect("bounded");
        }
        Ok(())
    }
    fn poll(&mut self) -> Result<(), Error> {
        let client = self.client.as_mut().ok_or(Error::NotConnected)?;
        match self.provider {
            Provider::Outlook => client.poll_outlook()?,
            Provider::Gmail => client.poll_google()?,
        }
        self.folders()
    }
    fn read(&mut self) -> Result<(), Error> {
        if self.messages.len == 0 {
            return Err(Error::NotConnected);
        }
        let id = self.messages.items[self.selected].id;
        self.client
            .as_mut()
            .ok_or(Error::NotConnected)?
            .read_into(id.as_str(), self.message)?;
        self.reading = true;
        self.status.set("Read-only plain-text message; no remote images or HTML execution. B returns to list.").expect("bounded");
        Ok(())
    }
    fn disconnect(&mut self) {
        if let Some(client) = &mut self.client {
            client.disconnect();
        }
        self.client = None;
        self.folders.len = 0;
        self.messages.len = 0;
        self.message.text.clear();
        self.message.summary = Default::default();
        self.reading = false;
        self.compose = false;
        self.confirming = false;
        for field in &mut self.fields {
            field.set("").expect("empty");
        }
        self.status
            .set("Disconnected. Tokens are memory-only; no credentials were saved.")
            .expect("bounded");
    }
    pub fn loading(&mut self) {
        self.status
            .set(
                "Working: native synchronous HTTPS. No request is reported complete before return.",
            )
            .expect("bounded");
    }
    pub fn will_load(&self, bytes: &[u8]) -> bool {
        matches!(bytes, b"p" | b"r" | b"f" | b"\r") && (!self.compose || self.confirming)
    }
    pub fn will_load_click(&self, x: i32, y: i32, r: Rect) -> bool {
        (y >= r.y + 48 && y < r.y + 82 && x >= r.x + 12 && x < r.x + 282)
            || (x < r.x + 160 && y >= r.y + 196 && self.folders.len > 0)
            || (x >= r.x + 180 && y >= r.y + 112 && !self.compose && self.messages.len > 0)
    }
    pub fn compose_message(&mut self) {
        if !self.compose {
            self.key(0, b"c");
        }
    }
    pub fn key(&mut self, key: u64, bytes: &[u8]) {
        if key & 128 != 0 && key < 256 {
            return;
        }
        if self.compose {
            if key == 1 {
                self.compose = false;
                self.confirming = false;
                return;
            }
            if bytes == b"\t" {
                self.field = (self.field + 1) % 3;
                return;
            }
            if bytes == b"\r" {
                if !self.confirming {
                    self.confirming = true;
                    self.status.set("Send this plain-text message? Enter confirms; Escape cancels composition.").expect("bounded");
                    return;
                }
                let result = (|| {
                    let result = self.client.as_mut().ok_or(Error::NotConnected)?.send(
                        self.fields[0].as_str(),
                        self.fields[1].as_str(),
                        self.fields[2].as_str(),
                    )?;
                    match result {
                        SendResult::Accepted => self
                            .status
                            .set("Provider accepted the send request. Delivery is NOT verified.")?,
                    }
                    self.compose = false;
                    self.confirming = false;
                    Ok(())
                })();
                self.report(result);
            } else if bytes == b"\x08" || bytes == b"\x7f" {
                self.fields[self.field].pop();
                self.confirming = false;
            } else {
                if bytes.iter().all(|b| (32..127).contains(b)) {
                    for &byte in bytes {
                        if !self.fields[self.field].push(byte) {
                            self.status
                                .set("Compose field is full (1024 ASCII bytes); Backspace edits.")
                                .expect("bounded");
                        }
                    }
                } else if !bytes.is_empty() {
                    self.status.set("Composition supports printable ASCII and Backspace, not cursor escape sequences.").expect("bounded");
                }
                self.confirming = false;
            }
            return;
        }
        let result = match bytes {
            b"p" => self.poll(),
            b"f" => self.folders(),
            b"r" => self.list(false),
            b"\r" => self.read(),
            b"c" => {
                self.compose = true;
                self.field = 0;
                self.status
                    .set(
                        "To / Subject / Body: Tab changes field; Enter requests send confirmation.",
                    )
                    .expect("bounded");
                Ok(())
            }
            b"b" => {
                self.reading = false;
                Ok(())
            }
            _ => match key {
                0x148 => {
                    self.selected = self.selected.saturating_sub(1);
                    Ok(())
                }
                0x150 => {
                    self.selected = (self.selected + 1).min(self.messages.len.saturating_sub(1));
                    Ok(())
                }
                0x151 if !self.messages.next.as_str().is_empty() => self.list(true),
                0x149 => {
                    self.folder_offset = self.folder_offset.saturating_sub(8);
                    Ok(())
                }
                0x14d => {
                    self.folder_offset =
                        (self.folder_offset + 8).min(self.folders.len.saturating_sub(1));
                    Ok(())
                }
                _ => Ok(()),
            },
        };
        self.report(result);
    }
    pub fn click(&mut self, x: i32, y: i32, r: Rect) {
        let result = if y >= r.y + 48 && y < r.y + 82 {
            match (x - r.x - 12) / 90 {
                0 => self.connect(),
                1 => self.poll(),
                2 => self.folders(),
                3 => {
                    self.disconnect();
                    Ok(())
                }
                4 => {
                    self.key(0, b"c");
                    Ok(())
                }
                _ => Ok(()),
            }
        } else if x < r.x + 160 && y >= r.y + 100 && y < r.y + 174 {
            self.disconnect();
            self.provider = if y < r.y + 136 {
                Provider::Gmail
            } else {
                Provider::Outlook
            };
            Ok(())
        } else if x < r.x + 160 && y >= r.y + 196 {
            let index = self.folder_offset + ((y - r.y - 196) / 32) as usize;
            if index < self.folders.len {
                self.folder = index;
                self.list(false)
            } else {
                Ok(())
            }
        } else if !self.compose && y >= r.y + 112 && x >= r.x + 180 {
            let index = ((y - r.y - 112) / 36) as usize;
            if index < self.messages.len {
                self.selected = index;
                self.read()
            } else {
                Ok(())
            }
        } else {
            Ok(())
        };
        self.report(result);
    }
    pub fn draw(&self, row: &mut Row<'_>, r: Rect, prefs: Preferences) {
        let ink = if prefs.light { 0x273044 } else { 0xdce1ec };
        let muted = if prefs.light { 0x687185 } else { 0x929bad };
        let card = if prefs.light { 0xffffff } else { 0x2b303b };
        row.rect(
            Rect {
                x: r.x + 1,
                y: r.y + 40,
                w: 160,
                h: r.h - 42,
            },
            if prefs.light { 0xe9edf4 } else { 0x262a34 },
        );
        for (i, label) in ["Connect", "Poll", "Folders", "Disconnect", "Compose"]
            .iter()
            .enumerate()
        {
            row.rounded(
                Rect {
                    x: r.x + 12 + i as i32 * 90,
                    y: r.y + 48,
                    w: 84,
                    h: 32,
                },
                7,
                card,
                255,
            );
            row.sized_text(r.x + 18 + i as i32 * 90, r.y + 56, label, ink, 12);
        }
        for (i, label) in ["Gmail", "Outlook"].iter().enumerate() {
            let selected = (self.provider == Provider::Gmail) == (i == 0);
            if selected {
                row.rounded(
                    Rect {
                        x: r.x + 10,
                        y: r.y + 100 + i as i32 * 36,
                        w: 140,
                        h: 32,
                    },
                    8,
                    prefs.accent_color(),
                    255,
                );
            }
            row.text(
                r.x + 22,
                r.y + 106 + i as i32 * 36,
                label,
                if selected { 0xffffff } else { ink },
            );
        }
        row.sized_text(r.x + 16, r.y + 178, "Folders (max32)", muted, 12);
        for (i, folder) in self
            .folders
            .items
            .iter()
            .take(self.folders.len)
            .skip(self.folder_offset)
            .take(8)
            .enumerate()
        {
            let end = folder
                .name
                .as_str()
                .char_indices()
                .nth(15)
                .map_or(folder.name.as_str().len(), |(at, _)| at);
            row.sized_text(
                r.x + 16,
                r.y + 202 + i as i32 * 32,
                &folder.name.as_str()[..end],
                ink,
                12,
            );
        }
        let x = r.x + 178;
        let width = ((r.w - 202) / 8).max(1) as usize;
        if self.compose {
            for (i, label) in ["To", "Subject", "Plain body (ASCII)"].iter().enumerate() {
                let y = r.y + 108 + i as i32 * 90;
                row.text(x, y, label, muted);
                row.rounded(
                    Rect {
                        x,
                        y: y + 26,
                        w: r.w - 194,
                        h: 54,
                    },
                    8,
                    card,
                    255,
                );
                if self.field == i {
                    row.rect(
                        Rect {
                            x,
                            y: y + 26,
                            w: 3,
                            h: 54,
                        },
                        prefs.accent_color(),
                    );
                }
                for (n, line) in self.fields[i]
                    .as_str()
                    .as_bytes()
                    .chunks(width)
                    .take(2)
                    .enumerate()
                {
                    row.sized_text(
                        x + 10,
                        y + 34 + n as i32 * 18,
                        core::str::from_utf8(line).expect("ASCII"),
                        ink,
                        12,
                    );
                }
            }
        } else if self.reading {
            row.text(x, r.y + 104, self.message.summary.subject.as_str(), ink);
            for (i, line) in self
                .message
                .text
                .as_str()
                .as_bytes()
                .chunks(width)
                .enumerate()
            {
                let y = r.y + 142 + i as i32 * 18;
                if y + 18 > r.y + r.h - 80 {
                    break;
                }
                // Native UI atlas is ASCII; provider UTF-8 is explicitly replaced.
                let mut shown = Text::<128>::default();
                for &byte in line {
                    shown.push(if byte.is_ascii_graphic() || byte == b' ' {
                        byte
                    } else {
                        b'?'
                    });
                }
                row.sized_text(x, y, shown.as_str(), ink, 12);
            }
        } else if self.messages.len == 0 {
            row.text(x, r.y + 112, "No account mail loaded", ink);
            row.sized_text(
                x,
                r.y + 150,
                "Real Gmail / Outlook APIs, not sample messages.",
                muted,
                12,
            );
            row.sized_text(
                x,
                r.y + 178,
                "Use --mail-client REGISTERED_PUBLIC_CLIENT_ID.",
                muted,
                12,
            );
            row.sized_text(
                x,
                r.y + 206,
                "Gmail requires explicit trusted callback forwarding.",
                muted,
                12,
            );
        } else {
            for (i, message) in self
                .messages
                .items
                .iter()
                .take(self.messages.len)
                .enumerate()
            {
                let y = r.y + 112 + i as i32 * 36;
                if y + 36 > r.y + r.h - 80 {
                    break;
                }
                row.rounded(
                    Rect {
                        x,
                        y,
                        w: r.w - 192,
                        h: 32,
                    },
                    5,
                    if i == self.selected {
                        prefs.accent_color()
                    } else {
                        card
                    },
                    255,
                );
                row.sized_text(
                    x + 8,
                    y + 7,
                    message.subject.as_str(),
                    if i == self.selected { 0xffffff } else { ink },
                    12,
                );
            }
        }
        let width = ((r.w - 32) / 8).max(1) as usize;
        for (i, line) in self
            .status
            .as_str()
            .as_bytes()
            .chunks(width)
            .take(4)
            .enumerate()
        {
            row.sized_text(
                r.x + 16,
                r.y + r.h - 74 + i as i32 * 16,
                core::str::from_utf8(line).expect("ASCII status"),
                muted,
                12,
            );
        }
    }
}
