use super::{os, Rect, Row};
use core::fmt::Write;
use minik_apps::{
    desktop::{Preferences, Text},
    mail_view::{label, visible_start, Action, Draft, Edit, Layout, Lines},
};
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
    message_offset: usize,
    body_offset: usize,
    reading: bool,
    compose: bool,
    draft: Draft,
    authorized: bool,
    working: bool,
    failed: bool,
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
            message_offset: 0,
            body_offset: 0,
            reading: false,
            compose: false,
            draft: Draft::default(),
            authorized: false,
            working: false,
            failed: false,
            status: Text::default(),
        };
        mail.client_id.set(id).map_err(|_| os::INVALID)?;
        mail.notice("Choose Gmail or Outlook to get started. Your account requires a registered public OAuth client and real provider consent.");
        let pointer = os::allocate_pages(core::mem::size_of::<Self>().div_ceil(os::PAGE_SIZE))?
            .cast::<Self>();
        unsafe {
            pointer.write(mail);
            Ok(&mut *pointer)
        }
    }
    fn notice(&mut self, value: &str) {
        self.status.set(value).expect("bounded mail notice");
        self.failed = false;
        self.working = false;
    }
    fn report(&mut self, result: Result<(), Error>) {
        self.working = false;
        if let Err(error) = result {
            self.failed = !matches!(error, Error::Pending | Error::SlowDown);
            self.status.set("").expect("empty");
            if write!(self.status, "{}", error).is_err() {
                self.status
                    .set("Mail operation failed; error exceeded status capacity.")
                    .expect("bounded");
            }
            // Do not log OAuth codes, addresses, message content or provider responses.
            os::eprintln!("mail: operation failed ({:?})", error);
        }
        self.authorized = match &self.client {
            Some(client) => match client.connected() {
                Ok(connected) => connected,
                Err(error) => {
                    self.failed = true;
                    self.status
                        .set("Cannot determine account authorization; operation not confirmed.")
                        .expect("bounded");
                    os::eprintln!("mail: account state failed ({:?})", error);
                    false
                }
            },
            None => false,
        };
    }
    fn clear_mail(&mut self) {
        self.folders.len = 0;
        self.messages.len = 0;
        self.folders.next.clear();
        self.messages.next.clear();
        self.message.text.clear();
        self.message.summary = Default::default();
        self.folder = 0;
        self.selected = 0;
        self.folder_offset = 0;
        self.message_offset = 0;
        self.body_offset = 0;
        self.reading = false;
        self.authorized = false;
    }
    fn connect(&mut self) -> Result<(), Error> {
        if let Some(client) = &mut self.client {
            client.disconnect();
        }
        self.client = None;
        self.clear_mail();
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
                    "Visit {} in a trusted external browser. Code: {}. Check after consent.",
                    device.verification_uri.as_str(),
                    device.user_code.as_str()
                )?;
            }
            Provider::Gmail => {
                // Deployment must explicitly provide trusted callback forwarding.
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
        self.message_offset = 0;
        self.reading = false;
        self.notice(
            "Mailbox refreshed. Up / Down selects a message; Enter opens it. Next page loads more.",
        );
        Ok(())
    }
    fn folders(&mut self) -> Result<(), Error> {
        self.client
            .as_mut()
            .ok_or(Error::NotConnected)?
            .folders_into("", self.folders)?;
        self.folder = 0;
        self.folder_offset = 0;
        if self.folders.len != 0 {
            self.list(false)?;
        } else {
            self.notice("Account authorized. The provider returned no folders.");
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
        self.body_offset = 0;
        self.notice("Plain-text reading. Up / Down scrolls; B returns to the mailbox. Remote content stays blocked.");
        Ok(())
    }
    fn disconnect(&mut self) {
        if let Some(client) = &mut self.client {
            client.disconnect();
        }
        self.client = None;
        self.clear_mail();
        self.compose = false;
        self.draft.confirming = false;
        self.notice("Disconnected. Tokens were removed; credentials are never saved. Your local draft remains in memory.");
    }
    pub fn loading(&mut self) {
        self.notice("Working over native HTTPS. Please wait; the operation is not complete yet.");
        self.working = true;
    }
    pub fn will_load(&self, bytes: &[u8]) -> bool {
        if self.compose {
            return self.draft.confirming && bytes == b"\r";
        }
        matches!(bytes, b"p" | b"r" | b"f") || (bytes == b"\r" && self.messages.len > 0)
    }
    pub fn will_load_click(&self, x: i32, y: i32, r: Rect) -> bool {
        match Layout::new(r).action(x, y, self.compose, self.reading) {
            Some(Action::Connect | Action::Poll | Action::Refresh) => true,
            Some(Action::Send) => self.draft.confirming,
            Some(Action::Folder(i)) => self.folder_offset + i < self.folders.len,
            Some(Action::Message(i)) => self.message_offset + i < self.messages.len,
            Some(Action::Next) => self.messages.len > 0 && !self.messages.next.as_str().is_empty(),
            _ => false,
        }
    }
    pub fn compose_message(&mut self) {
        if !self.compose {
            self.compose = true;
            self.draft.confirming = false;
            self.notice("Local draft only. Tab changes fields; Enter adds a body line. Send opens an explicit confirmation.");
        }
    }
    fn close_draft(&mut self) {
        self.compose = false;
        self.draft.confirming = false;
        self.notice("Draft kept in memory, not sent or saved to disk. New message reopens it.");
    }
    fn send(&mut self) -> Result<(), Error> {
        if !self.authorized {
            self.notice("Connect your account before sending. Your local draft has been retained.");
            self.failed = true;
            return Ok(());
        }
        if self.draft.fields[0].as_str().trim().is_empty() {
            self.draft.field = 0;
            self.notice("Add a recipient before sending. No request was made.");
            self.failed = true;
            return Ok(());
        }
        if !self.draft.confirming {
            self.draft.confirming = true;
            self.notice("Review the recipient and selected account. Confirm send submits once; Escape returns to editing.");
            return Ok(());
        }
        // A failed or uncertain request must be reviewed again, never blindly retried.
        self.draft.confirming = false;
        let result = self.client.as_mut().ok_or(Error::NotConnected)?.send(
            self.draft.fields[0].as_str(),
            self.draft.fields[1].as_str(),
            self.draft.fields[2].as_str(),
        )?;
        match result {
            SendResult::Accepted => {
                self.notice("Provider accepted the send request. Delivery is NOT verified.")
            }
        }
        self.compose = false;
        self.draft = Draft::default();
        Ok(())
    }
    pub fn key(&mut self, key: u64, bytes: &[u8]) {
        if key & 128 != 0 && key < 256 {
            return;
        }
        if self.compose {
            match self.draft.key(key, bytes) {
                Edit::Close => self.close_draft(),
                Edit::ConfirmSend => {
                    let result = self.send();
                    self.report(result);
                }
                Edit::Full => {
                    self.notice("This field is full (1024 ASCII bytes). Backspace edits; nothing was truncated.");
                    self.failed = true;
                }
                Edit::Changed => {
                    self.draft.scroll = Lines::new(self.draft.fields[2].as_str(), 64)
                        .count()
                        .saturating_sub(8);
                    self.notice("Local draft only. Tab changes fields; Enter adds a body line. Send opens an explicit confirmation.");
                }
                Edit::Ignored => {
                    if !bytes.is_empty() {
                        self.notice("The editor supports ASCII, body newlines and Backspace; cursor escape sequences are not supported.");
                    }
                }
            }
            return;
        }
        let result = match bytes {
            b"p" => self.poll(),
            b"f" => self.folders(),
            b"r" => self.list(false),
            b"\r" if !self.reading => self.read(),
            b"c" => {
                self.compose_message();
                Ok(())
            }
            b"b" => {
                self.reading = false;
                Ok(())
            }
            _ => match key {
                0x148 | 0x150 if self.reading => {
                    let last = Lines::new(self.message.text.as_str(), 64)
                        .count()
                        .saturating_sub(12);
                    self.body_offset = if key == 0x148 {
                        self.body_offset.saturating_sub(3)
                    } else {
                        (self.body_offset + 3).min(last)
                    };
                    Ok(())
                }
                0x148 | 0x150 => {
                    self.selected = if key == 0x148 {
                        self.selected.saturating_sub(1)
                    } else {
                        (self.selected + 1).min(self.messages.len.saturating_sub(1))
                    };
                    self.message_offset = visible_start(self.selected, self.message_offset, 4);
                    Ok(())
                }
                0x151 if !self.messages.next.as_str().is_empty() => self.list(true),
                0x149 => {
                    self.folder_offset = self.folder_offset.saturating_sub(4);
                    Ok(())
                }
                0x14d => {
                    self.folder_offset =
                        (self.folder_offset + 4).min(self.folders.len.saturating_sub(1));
                    Ok(())
                }
                _ => Ok(()),
            },
        };
        self.report(result);
    }
    pub fn click(&mut self, x: i32, y: i32, r: Rect) {
        let result = match Layout::new(r).action(x, y, self.compose, self.reading) {
            Some(Action::Compose) => {
                self.compose_message();
                Ok(())
            }
            Some(Action::Connect) => self.connect(),
            Some(Action::Poll) => self.poll(),
            Some(Action::Refresh) => self.folders(),
            Some(Action::Disconnect) => {
                self.disconnect();
                Ok(())
            }
            Some(Action::Provider(i)) => {
                let provider = if i == 0 {
                    Provider::Gmail
                } else {
                    Provider::Outlook
                };
                if self.provider != provider {
                    self.disconnect();
                    self.provider = provider;
                    self.notice("Provider selected. Connect account starts real authorization; your local draft is retained.");
                }
                Ok(())
            }
            Some(Action::Folder(i)) if self.folder_offset + i < self.folders.len => {
                self.folder = self.folder_offset + i;
                self.list(false)
            }
            Some(Action::Message(i)) if self.message_offset + i < self.messages.len => {
                self.selected = self.message_offset + i;
                self.read()
            }
            Some(Action::Field(i)) => {
                self.draft.field = i;
                self.draft.confirming = false;
                Ok(())
            }
            Some(Action::Send) => self.send(),
            Some(Action::Cancel) => {
                if self.draft.confirming {
                    self.draft.confirming = false;
                    self.notice("Send cancelled; draft retained. Continue editing.");
                } else {
                    self.close_draft();
                }
                Ok(())
            }
            Some(Action::Back) => {
                self.reading = false;
                Ok(())
            }
            Some(Action::Next)
                if self.messages.len > 0 && !self.messages.next.as_str().is_empty() =>
            {
                self.list(true)
            }
            _ => Ok(()),
        };
        self.report(result);
    }
    pub fn draw(&self, row: &mut Row<'_>, r: Rect, prefs: Preferences) {
        let l = Layout::new(r);
        let colors = Colors::new(prefs);
        let accent = prefs.accent_color();
        row.rect(
            Rect {
                x: r.x + 1,
                y: r.y + 40,
                w: r.w - 2,
                h: r.h - 41,
            },
            colors.background,
        );
        row.rect(
            Rect {
                x: r.x + 1,
                y: r.y + 40,
                w: r.w - 2,
                h: 56,
            },
            colors.card,
        );
        row.sized_text(r.x + 22, r.y + 51, "Mail", colors.ink, 22);
        row.sized_text(r.x + 22, r.y + 79, "Personal mailbox", colors.muted, 12);
        let badge = if self.working {
            "Working..."
        } else if self.authorized {
            "Signed in"
        } else if self.failed && self.client.is_some() {
            "Check sign-in"
        } else if self.client.is_some() {
            "Awaiting consent"
        } else {
            "Not connected"
        };
        row.rounded(
            Rect {
                x: r.x + 102,
                y: r.y + 54,
                w: 142,
                h: 28,
            },
            14,
            colors.soft,
            255,
        );
        row.sized_text(r.x + 114, r.y + 61, badge, colors.muted, 12);
        button(
            row,
            l.refresh,
            "Refresh",
            colors.soft,
            if self.compose {
                colors.muted
            } else {
                colors.ink
            },
        );
        button(row, l.compose, "New message", accent, 0xffffff);
        row.rect(l.sidebar, colors.sidebar);
        row.sized_text(
            l.sidebar.x + 16,
            l.sidebar.y + 12,
            "ACCOUNTS",
            colors.muted,
            12,
        );
        for (i, name) in ["Gmail", "Outlook"].iter().enumerate() {
            let chosen = (self.provider == Provider::Gmail) == (i == 0);
            button(
                row,
                l.providers[i],
                name,
                if chosen {
                    colors.selected
                } else {
                    colors.sidebar
                },
                colors.ink,
            );
            if chosen {
                row.rounded(
                    Rect {
                        x: l.providers[i].x + 126,
                        y: l.providers[i].y + 13,
                        w: 6,
                        h: 6,
                    },
                    3,
                    accent,
                    255,
                );
            }
        }
        row.rect(
            Rect {
                x: l.sidebar.x + 16,
                y: l.sidebar.y + 126,
                w: 142,
                h: 1,
            },
            colors.border,
        );
        row.sized_text(
            l.sidebar.x + 16,
            l.sidebar.y + 136,
            "FOLDERS",
            colors.muted,
            12,
        );
        if self.folders.len == 0 {
            row.sized_text(
                l.sidebar.x + 16,
                l.sidebar.y + 168,
                "Sign in to load",
                colors.muted,
                12,
            );
            row.sized_text(
                l.sidebar.x + 16,
                l.sidebar.y + 188,
                "your folders.",
                colors.muted,
                12,
            );
        }
        for (i, folder) in self
            .folders
            .items
            .iter()
            .take(self.folders.len)
            .skip(self.folder_offset)
            .take(8)
            .enumerate()
        {
            let rect = l.folders[i];
            if rect.y + rect.h > l.connect.y - 12 {
                break;
            }
            let selected = self.folder_offset + i == self.folder;
            if selected {
                row.rounded(rect, 7, colors.selected, 255);
            }
            let name = label(folder.name.as_str(), 17);
            row.sized_text(rect.x + 12, rect.y + 9, name.as_str(), colors.ink, 12);
        }
        button(
            row,
            l.connect,
            if self.authorized {
                "Reconnect"
            } else {
                "Connect account"
            },
            if self.compose { colors.soft } else { accent },
            if self.compose { colors.muted } else { 0xffffff },
        );
        let control_ink = if self.compose {
            colors.muted
        } else {
            colors.ink
        };
        button(row, l.poll, "Check", colors.card, control_ink);
        button(row, l.disconnect, "Sign out", colors.card, control_ink);
        if self.compose {
            self.draw_draft(row, &l, colors, accent);
        } else if self.reading {
            self.draw_message(row, &l, colors);
        } else if self.messages.len == 0 {
            self.draw_empty(row, &l, colors, accent);
        } else {
            row.sized_text(l.content.x, l.content.y, "Mailbox", colors.ink, 22);
            let mut count = Text::<32>::default();
            write!(count, "{} messages", self.messages.len).expect("bounded count");
            row.sized_text(
                l.content.x + 108,
                l.content.y + 5,
                count.as_str(),
                colors.muted,
                12,
            );
            for (slot, message) in self
                .messages
                .items
                .iter()
                .take(self.messages.len)
                .skip(self.message_offset)
                .take(l.rows)
                .enumerate()
            {
                let rect = l.message(slot);
                let selected = self.message_offset + slot == self.selected;
                row.rounded(
                    rect,
                    9,
                    if selected {
                        colors.selected
                    } else {
                        colors.card
                    },
                    255,
                );
                if selected {
                    row.rect(
                        Rect {
                            x: rect.x,
                            y: rect.y + 12,
                            w: 3,
                            h: rect.h - 24,
                        },
                        accent,
                    );
                }
                let width = ((rect.w - 32) / 8).clamp(3, 120) as usize;
                let from = label(message.from.as_str(), width);
                let subject = label(
                    if message.subject.as_str().is_empty() {
                        "(No subject)"
                    } else {
                        message.subject.as_str()
                    },
                    width,
                );
                let snippet = label(message.snippet.as_str(), width);
                row.sized_text(rect.x + 14, rect.y + 9, from.as_str(), colors.ink, 14);
                row.sized_text(rect.x + 14, rect.y + 31, subject.as_str(), colors.ink, 12);
                row.sized_text(rect.x + 14, rect.y + 51, snippet.as_str(), colors.muted, 12);
            }
            row.sized_text(
                l.content.x,
                l.next.y + 8,
                "Up / Down selects  |  Enter opens",
                colors.muted,
                12,
            );
            if !self.messages.next.as_str().is_empty() {
                button(row, l.next, "Next page", colors.card, colors.ink);
            }
        }
        row.rect(l.footer, colors.card);
        row.rect(Rect { h: 1, ..l.footer }, colors.border);
        let width = ((l.footer.w - 38) / 8).clamp(3, 120) as usize;
        for (i, line) in Lines::new(self.status.as_str(), width).take(3).enumerate() {
            row.sized_text(
                l.footer.x + 18,
                l.footer.y + 8 + i as i32 * 16,
                line.as_str(),
                if self.failed {
                    colors.error
                } else {
                    colors.muted
                },
                12,
            );
        }
    }
    fn draw_empty(&self, row: &mut Row<'_>, l: &Layout, colors: Colors, accent: u32) {
        let c = l.content;
        row.sized_text(c.x, c.y, "Your mailbox", colors.ink, 22);
        row.sized_text(
            c.x,
            c.y + 31,
            "A calmer space for your conversations",
            colors.muted,
            12,
        );
        let card = Rect {
            x: c.x,
            y: c.y + 64,
            w: c.w,
            h: c.h - 64,
        };
        row.rounded(card, 14, colors.card, 255);
        let x = card.x + 28;
        let y = card.y + 24;
        row.rounded(Rect { x, y, w: 70, h: 56 }, 14, colors.selected, 255);
        row.rounded(
            Rect {
                x: x + 14,
                y: y + 14,
                w: 42,
                h: 28,
            },
            4,
            accent,
            255,
        );
        row.line((x + 16, y + 16), (x + 35, y + 30), 0xffffff);
        row.line((x + 35, y + 30), (x + 54, y + 16), 0xffffff);
        let title = if self.authorized {
            "You're all caught up"
        } else if self.failed && self.client.is_some() {
            "Sign-in needs attention"
        } else if self.client.is_some() {
            "Finish signing in"
        } else {
            "Make yourself at home"
        };
        row.sized_text(x, y + 78, title, colors.ink, 22);
        let introduction = if self.authorized {
            "No messages were returned for this folder."
        } else if self.client.is_some() {
            "Complete consent in your trusted browser, then choose Check."
        } else {
            "Connect Gmail or Outlook to see your real folders and messages."
        };
        for (i, line) in Lines::new(introduction, ((c.w - 56) / 8) as usize)
            .take(2)
            .enumerate()
        {
            row.sized_text(x, y + 111 + i as i32 * 18, line.as_str(), colors.muted, 12);
        }
        let device = self.client.as_ref().and_then(Client::device);
        if let Some(device) = device.filter(|_| !self.authorized && !self.failed) {
            row.sized_text(x, y + 146, "Your one-time sign-in code", colors.muted, 12);
            row.rounded(
                Rect {
                    x,
                    y: y + 170,
                    w: 244,
                    h: 42,
                },
                8,
                colors.selected,
                255,
            );
            row.sized_text(x + 16, y + 180, device.user_code.as_str(), colors.ink, 20);
            for (i, line) in Lines::new(device.verification_uri.as_str(), ((c.w - 56) / 8) as usize)
                .take(2)
                .enumerate()
            {
                row.sized_text(x, y + 226 + i as i32 * 18, line.as_str(), colors.muted, 12);
            }
        } else if !self.authorized {
            for (i, (number, text)) in [
                ("1", "Select an account provider in the sidebar"),
                ("2", "Configure a registered public OAuth client"),
                ("3", "Connect, give consent, then check your mailbox"),
            ]
            .iter()
            .enumerate()
            {
                let yy = y + 166 + i as i32 * 34;
                row.rounded(
                    Rect {
                        x,
                        y: yy,
                        w: 22,
                        h: 22,
                    },
                    11,
                    colors.soft,
                    255,
                );
                row.sized_text(x + 7, yy + 4, number, colors.muted, 12);
                row.sized_text(x + 34, yy + 4, text, colors.ink, 12);
            }
            if !self.authorized && device.is_none() {
                row.sized_text(
                    x,
                    card.y + card.h - 68,
                    "--mail-client YOUR_REGISTERED_CLIENT_ID",
                    colors.muted,
                    12,
                );
                if self.provider == Provider::Gmail {
                    row.sized_text(
                        x,
                        card.y + card.h - 50,
                        "Gmail needs trusted callback forwarding.",
                        colors.muted,
                        12,
                    );
                }
            }
        }
        row.sized_text(
            x,
            card.y + card.h - 28,
            "Memory-only tokens  |  Remote content blocked",
            colors.muted,
            12,
        );
    }
    fn draw_draft(&self, row: &mut Row<'_>, l: &Layout, colors: Colors, accent: u32) {
        row.sized_text(l.content.x, l.content.y, "New message", colors.ink, 22);
        row.sized_text(
            l.content.x + 180,
            l.content.y + 7,
            "LOCAL DRAFT",
            colors.muted,
            12,
        );
        for (i, name) in ["To", "Subject", "Message"].iter().enumerate() {
            let r = l.fields[i];
            row.rounded(
                r,
                8,
                if self.draft.field == i {
                    accent
                } else {
                    colors.border
                },
                255,
            );
            row.rounded(
                Rect {
                    x: r.x + 1,
                    y: r.y + 1,
                    w: r.w - 2,
                    h: r.h - 2,
                },
                7,
                colors.card,
                255,
            );
            if i < 2 {
                row.sized_text(r.x + 12, r.y + 14, name, colors.muted, 12);
                let value = self.draft.fields[i].as_str();
                let width = ((r.w - 112) / 8).max(3) as usize;
                let start = value.len().saturating_sub(width);
                let value = if value.is_empty() {
                    if i == 0 {
                        "recipient@example.com"
                    } else {
                        "Add a subject"
                    }
                } else {
                    &value[start..]
                };
                row.sized_text(
                    r.x + 96,
                    r.y + 14,
                    value,
                    if self.draft.fields[i].as_str().is_empty() {
                        colors.muted
                    } else {
                        colors.ink
                    },
                    12,
                );
            } else if self.draft.fields[2].as_str().is_empty() {
                row.sized_text(
                    r.x + 14,
                    r.y + 16,
                    "Write your message here...",
                    colors.muted,
                    14,
                );
                row.sized_text(
                    r.x + 14,
                    r.y + 44,
                    "Enter adds a line. Tab moves between fields.",
                    colors.muted,
                    12,
                );
            } else {
                for (i, line) in Lines::new(self.draft.fields[2].as_str(), 64)
                    .skip(self.draft.scroll)
                    .take(8)
                    .enumerate()
                {
                    row.sized_text(
                        r.x + 14,
                        r.y + 16 + i as i32 * 20,
                        line.as_str(),
                        colors.ink,
                        12,
                    );
                }
            }
        }
        button(
            row,
            l.send,
            if self.draft.confirming {
                "Confirm send"
            } else {
                "Send"
            },
            if self.authorized { accent } else { colors.soft },
            if self.authorized {
                0xffffff
            } else {
                colors.muted
            },
        );
        button(
            row,
            l.cancel,
            if self.draft.confirming {
                "Keep editing"
            } else {
                "Close draft"
            },
            colors.card,
            colors.ink,
        );
        row.sized_text(
            l.cancel.x + l.cancel.w + 16,
            l.cancel.y + 10,
            "Plain text  |  Not saved to disk",
            colors.muted,
            12,
        );
        if self.draft.confirming {
            let r = l.fields[2];
            let card = Rect {
                x: r.x + 16,
                y: r.y + 24,
                w: r.w - 32,
                h: 132,
            };
            row.rounded(card, 10, colors.selected, 255);
            row.sized_text(
                card.x + 18,
                card.y + 16,
                "Send this message?",
                colors.ink,
                20,
            );
            let recipient = label(self.draft.fields[0].as_str(), 60);
            row.sized_text(card.x + 18, card.y + 48, recipient.as_str(), colors.ink, 12);
            row.sized_text(
                card.x + 18,
                card.y + 74,
                "Confirm send submits once to the selected account.",
                colors.muted,
                12,
            );
            row.sized_text(
                card.x + 18,
                card.y + 100,
                "Acceptance does not verify delivery.",
                colors.muted,
                12,
            );
        }
    }
    fn draw_message(&self, row: &mut Row<'_>, l: &Layout, colors: Colors) {
        button(row, l.back, "Mailbox", colors.card, colors.ink);
        let subject = label(
            if self.message.summary.subject.as_str().is_empty() {
                "(No subject)"
            } else {
                self.message.summary.subject.as_str()
            },
            ((l.content.w - 110) / 12) as usize,
        );
        row.sized_text(l.content.x, l.content.y, subject.as_str(), colors.ink, 20);
        let from = label(
            self.message.summary.from.as_str(),
            ((l.content.w - 40) / 8) as usize,
        );
        row.sized_text(
            l.content.x + 2,
            l.content.y + 43,
            from.as_str(),
            colors.ink,
            14,
        );
        row.sized_text(
            l.content.x + 2,
            l.content.y + 69,
            "PLAIN TEXT  /  REMOTE CONTENT BLOCKED",
            colors.muted,
            12,
        );
        let body = Rect {
            x: l.content.x,
            y: l.content.y + 104,
            w: l.content.w,
            h: l.content.h - 140,
        };
        row.rounded(body, 10, colors.card, 255);
        for (i, line) in Lines::new(self.message.text.as_str(), 64)
            .skip(self.body_offset)
            .take(12)
            .enumerate()
        {
            let y = body.y + 16 + i as i32 * 20;
            if y + 16 > body.y + body.h - 8 {
                break;
            }
            row.sized_text(body.x + 18, y, line.as_str(), colors.ink, 12);
        }
        row.sized_text(
            l.content.x,
            l.content.y + l.content.h - 22,
            "Up / Down scrolls  |  B returns to mailbox",
            colors.muted,
            12,
        );
    }
}

#[derive(Clone, Copy)]
struct Colors {
    ink: u32,
    muted: u32,
    background: u32,
    sidebar: u32,
    card: u32,
    soft: u32,
    selected: u32,
    border: u32,
    error: u32,
}
impl Colors {
    fn new(prefs: Preferences) -> Self {
        if prefs.light {
            Self {
                ink: 0x253044,
                muted: 0x5b687c,
                background: 0xf3f5f9,
                sidebar: 0xe9eef5,
                card: 0xffffff,
                soft: 0xe9eef5,
                selected: 0xdce9f8,
                border: 0xd4dce8,
                error: 0xa62e35,
            }
        } else {
            Self {
                ink: 0xe5eaf3,
                muted: 0xa4b1c5,
                background: 0x1d2430,
                sidebar: 0x222c3b,
                card: 0x293447,
                soft: 0x344158,
                selected: 0x344c69,
                border: 0x3b4b62,
                error: 0xffaaa9,
            }
        }
    }
}
fn button(row: &mut Row<'_>, r: Rect, text: &str, background: u32, ink: u32) {
    row.rounded(r, 8, background, 255);
    let width: i32 = text.bytes().map(minik_apps::ui::ui_advance).sum();
    row.text(r.x + ((r.w - width) / 2).max(2), r.y + 6, text, ink);
}
