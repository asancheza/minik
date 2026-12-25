#![no_std]

use core::fmt::{self, Write};
use minik_json::{Document, Limits, Token, Value};

#[cfg(feature = "native")]
pub mod native;
pub mod oauth;

pub const PAGE_SIZE: usize = 12;
pub const FOLDER_LIMIT: usize = 32;
pub const JSON_TOKENS: usize = 1024;
pub const BODY_BYTES: usize = 16384;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Gmail,
    Outlook,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    MissingConfiguration,
    Configuration,
    Limit,
    Json,
    Encoding,
    Unsupported,
    Endpoint,
    NotConnected,
    Expired,
    Denied,
    Cancelled,
    State,
    Pending,
    SlowDown,
    Http(u16),
    Transport,
    LoopbackUnavailable,
    Platform(i64),
    Tls(i32, u32),
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::MissingConfiguration => {
                "Register a public OAuth client and configure its client ID."
            }
            Self::Configuration => "Invalid public OAuth configuration.",
            Self::Limit => {
                "Mail exceeds the supported bounded size; no content was silently truncated."
            }
            Self::Json => "Malformed or unsupported provider JSON response.",
            Self::Encoding => "Malformed or unsupported mail encoding.",
            Self::Unsupported => {
                "This message format is not supported; remote content was not loaded."
            }
            Self::Endpoint => "Untrusted provider endpoint or pagination URL rejected.",
            Self::NotConnected => "Sign in with the provider before requesting mail.",
            Self::Expired => "Authorization expired; sign in again.",
            Self::Denied => "Authorization denied; check consent and public-client registration.",
            Self::Cancelled => "Sign-in cancelled.",
            Self::State => "Unexpected sign-in callback or lifecycle state.",
            Self::Pending => "Waiting for user consent in a trusted external browser.",
            Self::SlowDown => "Provider requested slower sign-in polling.",
            Self::Http(_) => {
                return write!(
                    out,
                    "Provider HTTP status {}; request not confirmed.",
                    match self {
                        Self::Http(s) => s,
                        _ => unreachable!(),
                    }
                )
            }
            Self::Transport => "Native HTTPS or platform operation failed.",
            Self::LoopbackUnavailable => "Gmail requires an explicit guest callback port forwarded ONLY from host 127.0.0.1, or a trusted external loopback companion.",
            Self::Platform(code) => return write!(out, "Native mail platform operation failed ({code})."),
            Self::Tls(code, flags) => return write!(out, "Native mail TLS verification failed ({code}, certificate flags {flags:#x})."),
        })
    }
}
impl From<fmt::Error> for Error {
    fn from(_: fmt::Error) -> Self {
        Self::Limit
    }
}
impl From<minik_json::Error> for Error {
    fn from(e: minik_json::Error) -> Self {
        match e {
            minik_json::Error::Output
            | minik_json::Error::Tokens
            | minik_json::Error::StringLimit
            | minik_json::Error::Depth => Self::Limit,
            _ => Self::Json,
        }
    }
}
pub type Result<T> = core::result::Result<T, Error>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Text<const N: usize> {
    bytes: [u8; N],
    len: usize,
}
impl<const N: usize> Default for Text<N> {
    fn default() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
        }
    }
}
impl<const N: usize> Text<N> {
    pub fn init_in(storage: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        let pointer = storage.as_mut_ptr();
        unsafe {
            core::ptr::addr_of_mut!((*pointer).bytes)
                .cast::<u8>()
                .write_bytes(0, N);
            core::ptr::addr_of_mut!((*pointer).len).write(0);
            storage.assume_init_mut()
        }
    }
    pub fn new(text: &str) -> Result<Self> {
        let mut v = Self::default();
        v.write_str(text)?;
        Ok(v)
    }
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).expect("UTF-8 text")
    }
    pub fn clear(&mut self) {
        for b in &mut self.bytes {
            unsafe { core::ptr::write_volatile(b, 0) };
        }
        self.len = 0;
    }
}
impl<const N: usize> Write for Text<N> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let end = self.len.checked_add(s.len()).ok_or(fmt::Error)?;
        self.bytes
            .get_mut(self.len..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
}

pub struct Config<'a> {
    pub client_id: &'a str,
    pub tenant: &'a str,
}
impl Config<'_> {
    pub fn validate(&self, provider: Provider) -> Result<()> {
        if self.client_id.is_empty() {
            return Err(Error::MissingConfiguration);
        }
        if self.client_id.len() > 253
            || !self
                .client_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
            || provider == Provider::Outlook
                && !matches!(self.tenant, "common" | "consumers" | "organizations")
        {
            return Err(Error::Configuration);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Default)]
pub struct Folder {
    pub id: Text<192>,
    pub name: Text<256>,
}
#[derive(Clone, Copy, Default)]
pub struct Summary {
    pub id: Text<192>,
    pub from: Text<256>,
    pub subject: Text<256>,
    pub snippet: Text<512>,
}
#[derive(Default)]
pub struct Message {
    pub summary: Summary,
    pub text: Text<BODY_BYTES>,
}
impl Message {
    pub fn init_in(storage: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        let pointer = storage.as_mut_ptr();
        unsafe {
            core::ptr::addr_of_mut!((*pointer).summary).write(Summary::default());
            Text::init_in(
                &mut *core::ptr::addr_of_mut!((*pointer).text)
                    .cast::<core::mem::MaybeUninit<Text<BODY_BYTES>>>(),
            );
            storage.assume_init_mut()
        }
    }
}
pub struct Page<T: Copy + Default, const N: usize = PAGE_SIZE> {
    pub items: [T; N],
    pub len: usize,
    pub next: Text<768>,
}
impl<T: Copy + Default, const N: usize> Page<T, N> {
    /// Initialize fixed buffers in caller storage without a full-page stack temporary.
    pub fn init_in(storage: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        let pointer = storage.as_mut_ptr();
        unsafe {
            let items = core::ptr::addr_of_mut!((*pointer).items).cast::<T>();
            for index in 0..N {
                items.add(index).write(T::default());
            }
            core::ptr::addr_of_mut!((*pointer).len).write(0);
            Text::init_in(
                &mut *core::ptr::addr_of_mut!((*pointer).next)
                    .cast::<core::mem::MaybeUninit<Text<768>>>(),
            );
            storage.assume_init_mut()
        }
    }
}
impl<T: Copy + Default, const N: usize> Default for Page<T, N> {
    fn default() -> Self {
        Self {
            items: [T::default(); N],
            len: 0,
            next: Text::default(),
        }
    }
}
pub type FolderPage = Page<Folder, FOLDER_LIMIT>;
pub type MessagePage = Page<Summary>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendResult {
    Accepted,
}

pub fn component(text: &str, out: &mut impl Write) -> Result<()> {
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.write_char(b as char)?;
        } else {
            write!(out, "%{b:02X}")?;
        }
    }
    Ok(())
}
pub fn quote(text: &str, out: &mut impl Write) -> Result<()> {
    out.write_char('"')?;
    for ch in text.chars() {
        match ch {
            '"' => out.write_str("\\\"")?,
            '\\' => out.write_str("\\\\")?,
            '\n' => out.write_str("\\n")?,
            '\r' => out.write_str("\\r")?,
            '\t' => out.write_str("\\t")?,
            c if c < ' ' => write!(out, "\\u{:04x}", c as u32)?,
            c => out.write_char(c)?,
        }
    }
    out.write_char('"')?;
    Ok(())
}

pub fn api_url(provider: Provider, path: &str, out: &mut impl Write) -> Result<()> {
    let prefix = match provider {
        Provider::Gmail => "https://gmail.googleapis.com/gmail/v1/users/me/",
        Provider::Outlook => "https://graph.microsoft.com/v1.0/me/",
    };
    write!(out, "{prefix}{path}")?;
    Ok(())
}
pub fn validate_next(provider: Provider, next: &str, collection: &str) -> Result<()> {
    if next.len() > 768 || next.contains('#') || next.bytes().any(|b| !(0x21..=0x7e).contains(&b)) {
        return Err(Error::Endpoint);
    }
    let prefix = match provider {
        Provider::Gmail => return Err(Error::Endpoint),
        Provider::Outlook => "https://graph.microsoft.com/v1.0/me/",
    };
    let rest = next.strip_prefix(prefix).ok_or(Error::Endpoint)?;
    let (path, query) = rest.split_once('?').ok_or(Error::Endpoint)?;
    if path != collection || query.is_empty() {
        return Err(Error::Endpoint);
    }
    Ok(())
}

pub fn document<'a, 't>(bytes: &'a [u8], tokens: &'t mut [Token]) -> Result<Document<'a, 't>> {
    Ok(Document::parse(
        core::str::from_utf8(bytes).map_err(|_| Error::Encoding)?,
        tokens,
        Limits {
            depth: 12,
            tokens: JSON_TOKENS,
            string_bytes: 65536,
        },
    )?)
}
pub(crate) fn field<'a, 't>(v: Value<'a, 't>, key: &str) -> Result<Value<'a, 't>> {
    v.member(key)?.ok_or(Error::Json)
}
pub(crate) fn string<const N: usize>(v: Value<'_, '_>) -> Result<Text<N>> {
    let mut text = Text::default();
    v.write_string(&mut text)?;
    Ok(text)
}
fn optional<const N: usize>(v: Value<'_, '_>, key: &str) -> Result<Text<N>> {
    match v.member(key)? {
        Some(v) => string(v),
        None => Ok(Text::default()),
    }
}

pub fn folders(provider: Provider, root: Value<'_, '_>) -> Result<FolderPage> {
    let mut page = FolderPage::default();
    folders_into(provider, root, &mut page)?;
    Ok(page)
}
pub fn folders_into(provider: Provider, root: Value<'_, '_>, page: &mut FolderPage) -> Result<()> {
    page.len = 0;
    page.next.clear();
    let key = if provider == Provider::Gmail {
        "labels"
    } else {
        "value"
    };
    for value in field(root, key)?.children()? {
        if page.len == FOLDER_LIMIT {
            return Err(Error::Limit);
        }
        page.items[page.len] = Folder {
            id: string(field(value, "id")?)?,
            name: string(field(
                value,
                if provider == Provider::Gmail {
                    "name"
                } else {
                    "displayName"
                },
            )?)?,
        };
        page.len += 1;
    }
    if provider == Provider::Outlook {
        page.next = optional(root, "@odata.nextLink")?;
        if !page.next.as_str().is_empty() {
            validate_next(provider, page.next.as_str(), "mailFolders")?;
        }
    }
    Ok(())
}
pub fn summaries(provider: Provider, root: Value<'_, '_>, collection: &str) -> Result<MessagePage> {
    let mut page = MessagePage::default();
    summaries_into(provider, root, collection, &mut page)?;
    Ok(page)
}
pub fn summaries_into(
    provider: Provider,
    root: Value<'_, '_>,
    collection: &str,
    page: &mut MessagePage,
) -> Result<()> {
    page.len = 0;
    page.next.clear();
    let key = if provider == Provider::Gmail {
        "messages"
    } else {
        "value"
    };
    if let Some(values) = root.member(key)? {
        for value in values.children()? {
            if page.len == PAGE_SIZE {
                return Err(Error::Limit);
            }
            page.items[page.len] = summary(provider, value)?;
            page.len += 1;
        }
    } else if provider == Provider::Outlook {
        return Err(Error::Json);
    }
    page.next = optional(
        root,
        if provider == Provider::Gmail {
            "nextPageToken"
        } else {
            "@odata.nextLink"
        },
    )?;
    if provider == Provider::Outlook && !page.next.as_str().is_empty() {
        validate_next(provider, page.next.as_str(), collection)?;
    }
    Ok(())
}
pub fn summary(provider: Provider, value: Value<'_, '_>) -> Result<Summary> {
    let mut s = Summary {
        id: string(field(value, "id")?)?,
        ..Summary::default()
    };
    match provider {
        Provider::Gmail => {
            s.snippet = optional(value, "snippet")?;
            if let Some(payload) = value.member("payload")? {
                if let Some(headers) = payload.member("headers")? {
                    let mut subject = false;
                    let mut from = false;
                    for header in headers.children()? {
                        let name: Text<64> = string(field(header, "name")?)?;
                        if name.as_str().eq_ignore_ascii_case("subject") {
                            if subject {
                                return Err(Error::Json);
                            }
                            subject = true;
                            s.subject = header_text(field(header, "value")?)?;
                        }
                        if name.as_str().eq_ignore_ascii_case("from") {
                            if from {
                                return Err(Error::Json);
                            }
                            from = true;
                            s.from = header_text(field(header, "value")?)?;
                        }
                    }
                }
            }
        }
        Provider::Outlook => {
            s.subject = string(field(value, "subject")?)?;
            s.snippet = string(field(value, "bodyPreview")?)?;
            if let Some(from) = value.member("from")? {
                s.from = string(field(field(from, "emailAddress")?, "address")?)?;
            }
        }
    }
    if s.id.as_str().is_empty() {
        return Err(Error::Json);
    }
    if [s.from.as_str(), s.subject.as_str(), s.snippet.as_str()]
        .iter()
        .any(|text| text.chars().any(char::is_control))
    {
        return Err(Error::Encoding);
    }
    Ok(s)
}
fn header_text(value: Value<'_, '_>) -> Result<Text<256>> {
    let raw: Text<1024> = string(value)?;
    let mut input = raw.as_str();
    let mut out = Text::default();
    while let Some(start) = input.find("=?") {
        out.write_str(&input[..start])?;
        let encoded = &input[start + 2..];
        let (charset, encoded) = encoded.split_once('?').ok_or(Error::Encoding)?;
        if !charset.eq_ignore_ascii_case("utf-8") && !charset.eq_ignore_ascii_case("us-ascii") {
            return Err(Error::Unsupported);
        }
        let (encoding, encoded) = encoded.split_once('?').ok_or(Error::Encoding)?;
        let (data, rest) = encoded.split_once("?=").ok_or(Error::Encoding)?;
        let mut bytes = [0; 256];
        let len = if encoding.eq_ignore_ascii_case("b") {
            decode64(
                data.chars().map(|c| match c {
                    '+' => '-',
                    '/' => '_',
                    c => c,
                }),
                &mut bytes,
            )?
        } else if encoding.eq_ignore_ascii_case("q") {
            let mut used = 0;
            let mut chars = data.bytes();
            while let Some(b) = chars.next() {
                let b = match b {
                    b'_' => b' ',
                    b'=' => {
                        let a = chars.next().ok_or(Error::Encoding)?;
                        let b = chars.next().ok_or(Error::Encoding)?;
                        ((a as char).to_digit(16).ok_or(Error::Encoding)? * 16
                            + (b as char).to_digit(16).ok_or(Error::Encoding)?)
                            as u8
                    }
                    b if (0x21..=0x7e).contains(&b) => b,
                    _ => return Err(Error::Encoding),
                };
                *bytes.get_mut(used).ok_or(Error::Limit)? = b;
                used += 1;
            }
            used
        } else {
            return Err(Error::Unsupported);
        };
        out.write_str(core::str::from_utf8(&bytes[..len]).map_err(|_| Error::Encoding)?)?;
        input = if rest
            .trim_start_matches([' ', '\t', '\r', '\n'])
            .starts_with("=?")
        {
            rest.trim_start_matches([' ', '\t', '\r', '\n'])
        } else {
            rest
        };
    }
    out.write_str(input)?;
    Ok(out)
}

pub fn message(provider: Provider, root: Value<'_, '_>) -> Result<Message> {
    let mut message = Message::default();
    message_into(provider, root, &mut message)?;
    Ok(message)
}
pub fn message_into(provider: Provider, root: Value<'_, '_>, message: &mut Message) -> Result<()> {
    message.summary = summary(provider, root)?;
    let text = &mut message.text;
    text.clear();
    match provider {
        Provider::Outlook => {
            let body = field(root, "body")?;
            let kind: Text<16> = string(field(body, "contentType")?)?;
            if !kind.as_str().eq_ignore_ascii_case("text") {
                return Err(Error::Unsupported);
            }
            field(body, "content")?.write_string(text)?;
        }
        Provider::Gmail => {
            let payload = field(root, "payload")?;
            if !plain_part(payload, text, 0)? {
                return Err(Error::Unsupported);
            }
        }
    }
    // Terminal controls are not retained; UTF-8 text and newlines remain readable.
    if text
        .as_str()
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(Error::Encoding);
    }
    Ok(())
}
fn plain_part(value: Value<'_, '_>, out: &mut Text<BODY_BYTES>, depth: usize) -> Result<bool> {
    if depth == 8 {
        return Err(Error::Limit);
    }
    let kind: Text<128> = string(field(value, "mimeType")?)?;
    let filename: Text<256> = optional(value, "filename")?;
    if !filename.as_str().is_empty() {
        return Ok(false);
    }
    if kind.as_str().eq_ignore_ascii_case("text/plain") {
        let body = field(value, "body")?;
        if body.member("attachmentId")?.is_some() {
            return Err(Error::Unsupported);
        }
        let data = field(body, "data")?;
        let len = decode64(data.chars()?, &mut out.bytes)?;
        core::str::from_utf8(&out.bytes[..len]).map_err(|_| Error::Encoding)?;
        out.len = len;
        return Ok(true);
    }
    if kind.as_str().starts_with("multipart/") {
        if let Some(parts) = value.member("parts")? {
            for part in parts.children()? {
                if plain_part(part, out, depth + 1)? {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}
const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
pub fn encode64(bytes: &[u8], out: &mut impl Write) -> Result<()> {
    for chunk in bytes.chunks(3) {
        out.write_char(B64[(chunk[0] >> 2) as usize] as char)?;
        out.write_char(
            B64[((chunk[0] & 3) << 4 | chunk.get(1).copied().unwrap_or(0) >> 4) as usize] as char,
        )?;
        if chunk.len() > 1 {
            out.write_char(
                B64[((chunk[1] & 15) << 2 | chunk.get(2).copied().unwrap_or(0) >> 6) as usize]
                    as char,
            )?;
        }
        if chunk.len() > 2 {
            out.write_char(B64[(chunk[2] & 63) as usize] as char)?;
        }
    }
    Ok(())
}
pub fn decode64(chars: impl Iterator<Item = char>, out: &mut [u8]) -> Result<usize> {
    let mut bits = 0u32;
    let mut count = 0;
    let mut used = 0;
    let mut digits = 0;
    let mut padding = 0;
    for c in chars {
        if c == '=' {
            padding += 1;
            if padding > 2 {
                return Err(Error::Encoding);
            }
            continue;
        }
        if padding != 0 {
            return Err(Error::Encoding);
        }
        let value = B64
            .iter()
            .position(|b| *b as char == c)
            .ok_or(Error::Encoding)? as u32;
        bits = (bits << 6) | value;
        count += 6;
        digits += 1;
        if count >= 8 {
            count -= 8;
            *out.get_mut(used).ok_or(Error::Limit)? = (bits >> count) as u8;
            used += 1;
            bits &= (1 << count) - 1;
        }
    }
    if digits % 4 == 1 || bits != 0 || padding != 0 && (digits + padding) % 4 != 0 {
        return Err(Error::Encoding);
    }
    Ok(used)
}

pub fn send_body(
    provider: Provider,
    to: &str,
    subject: &str,
    body: &str,
    out: &mut impl Write,
) -> Result<()> {
    if to.is_empty()
        || to.len() > 254
        || !to.contains('@')
        || !to
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".@_+-".contains(&b))
        || subject.len() > 256
        || subject.chars().any(char::is_control)
        || body.len() > BODY_BYTES
        || body
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
    {
        return Err(Error::Encoding);
    }
    match provider {
        Provider::Outlook => {
            out.write_str("{\"message\":{\"subject\":")?;
            quote(subject, out)?;
            out.write_str(",\"body\":{\"contentType\":\"Text\",\"content\":")?;
            quote(body, out)?;
            out.write_str("},\"toRecipients\":[{\"emailAddress\":{\"address\":")?;
            quote(to, out)?;
            out.write_str("}}]}}")?;
        }
        Provider::Gmail => {
            // A streaming base64 writer avoids a second full-size MIME buffer.
            out.write_str("{\"raw\":\"")?;
            let mut b64 = Base64Writer {
                out,
                carry: [0; 3],
                used: 0,
            };
            write!(b64, "To: {to}\r\nSubject: ")?;
            let mut remaining = subject;
            let mut first = true;
            while !remaining.is_empty() {
                let mut end = remaining.len().min(42);
                while !remaining.is_char_boundary(end) {
                    end -= 1;
                }
                if !first {
                    b64.write_str("\r\n ")?;
                }
                first = false;
                b64.write_str("=?UTF-8?B?")?;
                let mut encoded = Text::<56>::default();
                encode64(remaining[..end].as_bytes(), &mut encoded)?;
                for c in encoded.as_str().chars() {
                    b64.write_char(match c {
                        '-' => '+',
                        '_' => '/',
                        c => c,
                    })?;
                }
                for _ in 0..(3 - end % 3) % 3 {
                    b64.write_char('=')?;
                }
                b64.write_str("?=")?;
                remaining = &remaining[end..];
            }
            b64.write_str("\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: base64\r\n\r\n")?;
            let mut line = Text::<76>::default();
            for chunk in body.as_bytes().chunks(57) {
                line.clear();
                encode64(chunk, &mut line)?;
                for c in line.as_str().chars() {
                    b64.write_char(match c {
                        '-' => '+',
                        '_' => '/',
                        c => c,
                    })?;
                }
                for _ in 0..(3 - chunk.len() % 3) % 3 {
                    b64.write_char('=')?;
                }
                b64.write_str("\r\n")?;
            }
            b64.finish()?;
            out.write_str("\"}")?;
        }
    }
    Ok(())
}
struct Base64Writer<'a, W: Write> {
    out: &'a mut W,
    carry: [u8; 3],
    used: usize,
}
impl<W: Write> Base64Writer<'_, W> {
    fn finish(self) -> Result<()> {
        encode64(&self.carry[..self.used], self.out)
    }
}
impl<W: Write> Write for Base64Writer<'_, W> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for b in s.bytes() {
            self.carry[self.used] = b;
            self.used += 1;
            if self.used == 3 {
                encode64(&self.carry, self.out).map_err(|_| fmt::Error)?;
                self.used = 0;
            }
        }
        Ok(())
    }
}
