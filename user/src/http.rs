use crate::{buffer::Buffer, dns, Socket, SocketAddress, TCP};
use core::fmt::{self, Write};

pub const HEADER_LIMIT: usize = 4096;
pub const BODY_LIMIT: usize = 256 * 1024;
pub const STREAM_LIMIT: usize = 1024 * 1024;
const TIMEOUT: u64 = 3000;

#[derive(Clone, Copy, Debug)]
pub enum Error {
    System(i64),
    Url,
    Downgrade,
    Tls(i32, u32),
    TlsPlatform(&'static str, i64),
    Limit,
    Response,
    Request,
    Encoding,
    Redirects,
    Status(u16),
}

impl From<i64> for Error {
    fn from(error: i64) -> Self {
        Self::System(error)
    }
}

impl From<fmt::Error> for Error {
    fn from(_: fmt::Error) -> Self {
        Self::Limit
    }
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::System(error) => write!(out, "{} ({})", crate::error_message(*error), error),
            Self::Url => {
                out.write_str("invalid URL (use http[s]://HOST[:PORT]/PATH; no credentials or IPv6)")
            }
            Self::Downgrade => out.write_str("refusing HTTPS to HTTP redirect"),
            Self::Tls(code, flags) => write!(out,
                "TLS failed (-0x{:04x}, certificate flags 0x{:08x}; expired=1, hostname=4, untrusted=8, future=200)",
                code.unsigned_abs(), flags),
            Self::TlsPlatform(service, code) => write!(out, "TLS {}: {} ({})", service, crate::error_message(*code), code),
            Self::Limit => {
                out.write_str("HTTP size or receive budget exceeded (4 KiB headers, at most 256 KiB buffered or 1 MiB streamed; caller may set a smaller limit)")
            }
            Self::Response => out.write_str("malformed, unsupported or truncated HTTP response"),
            Self::Request => out.write_str("invalid HTTP request (method, body or unsafe header override)"),
            Self::Encoding => out.write_str("unsupported HTTP transfer/content encoding"),
            Self::Redirects => out.write_str("too many HTTP redirects (maximum 5)"),
            Self::Status(status) => write!(out, "HTTP status rejected ({status})"),
        }
    }
}

type Result<T> = core::result::Result<T, Error>;

pub struct Url {
    host: Buffer<253>,
    port: u16,
    target: Buffer<768>,
    secure: bool,
}

impl Url {
    pub fn same_origin(&self, other: &Self) -> bool {
        self.secure == other.secure
            && self.port == other.port
            && self.host.text().eq_ignore_ascii_case(other.host.text())
    }
    pub fn normalized(&self) -> Result<Self> {
        self.resolve(self.target.text())
    }
    pub fn parse(input: &str) -> Result<Self> {
        let secure = input
            .get(..8)
            .is_some_and(|s| s.eq_ignore_ascii_case("https://"));
        if !(secure
            || input
                .get(..7)
                .is_some_and(|s| s.eq_ignore_ascii_case("http://")))
            || !input.bytes().all(|b| (0x21..=0x7e).contains(&b))
        {
            return Err(Error::Url);
        }
        let input = input[if secure { 8 } else { 7 }..]
            .split('#')
            .next()
            .ok_or(Error::Url)?;
        let end = input.find(['/', '?']).unwrap_or(input.len());
        let authority = &input[..end];
        let (host, port) = match authority.split_once(':') {
            Some((host, port)) => {
                if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(Error::Url);
                }
                (host, port.parse::<u16>().map_err(|_| Error::Url)?)
            }
            None => (authority, if secure { 443 } else { 80 }),
        };
        if host.is_empty()
            || port == 0
            || !host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
        {
            return Err(Error::Url);
        }
        let mut url = Self {
            host: Buffer::default(),
            port,
            target: Buffer::default(),
            secure,
        };
        for byte in host.bytes() {
            url.host.write_char(char::from(byte.to_ascii_lowercase()))?;
        }
        let target = &input[end..];
        if !target.starts_with('/') {
            url.target.write_char('/')?;
        }
        url.target.write_str(target)?;
        Ok(url)
    }

    pub fn resolve(&self, location: &str) -> Result<Self> {
        let location = location.trim_matches([' ', '\t']);
        if location.is_empty() {
            return Err(Error::Url);
        }
        if location
            .get(..7)
            .is_some_and(|s| s.eq_ignore_ascii_case("http://"))
            || location
                .get(..8)
                .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
        {
            return Self::parse(location);
        }
        let mut absolute = Buffer::<1100>::default();
        if location.starts_with("//") {
            write!(absolute, "{}:{}", self.scheme(), location)?;
            return Self::parse(absolute.text());
        }
        write!(absolute, "{}://{}", self.scheme(), self.host.text())?;
        if self.port != self.default_port() {
            write!(absolute, ":{}", self.port)?;
        }
        if location.starts_with('/') {
            absolute.write_str(location)?;
        } else if location.starts_with('#') {
            write!(absolute, "{}{}", self.target.text(), location)?;
        } else if location.starts_with('?') {
            write!(
                absolute,
                "{}{}",
                self.target.text().split('?').next().ok_or(Error::Url)?,
                location
            )?;
        } else {
            // A colon in the first component denotes a different URI scheme.
            if location
                .split(['/', '?', '#'])
                .next()
                .ok_or(Error::Url)?
                .contains(':')
            {
                return Err(Error::Url);
            }
            let path = self.target.text().split('?').next().ok_or(Error::Url)?;
            let end = path.rfind('/').ok_or(Error::Url)? + 1;
            write!(absolute, "{}{}", &path[..end], location)?;
        }
        let mut next = Self::parse(absolute.text())?;
        let (path, query) = next
            .target
            .text()
            .split_once('?')
            .map_or((next.target.text(), None), |(p, q)| (p, Some(q)));
        let mut normalized = Buffer::<768>::default();
        let mut ends = [0usize; 384];
        let mut depth = 0;
        let parts = path[1..].split('/');
        for part in parts {
            match part {
                "." => {}
                ".." => {
                    if depth > 0 {
                        depth -= 1;
                        let prefix = &normalized.text()[..ends[depth]];
                        let mut shortened = Buffer::default();
                        shortened.write_str(prefix)?;
                        normalized = shortened;
                    }
                }
                _ => {
                    if depth == ends.len() {
                        return Err(Error::Limit);
                    }
                    ends[depth] = normalized.bytes().len();
                    depth += 1;
                    write!(normalized, "/{}", part)?;
                }
            }
        }
        if normalized.bytes().is_empty()
            || ((path.ends_with("/.") || path.ends_with("/.."))
                && !normalized.text().ends_with('/'))
        {
            normalized.write_char('/')?;
        }
        if let Some(query) = query {
            write!(normalized, "?{}", query)?;
        }
        next.target = normalized;
        Ok(next)
    }

    fn scheme(&self) -> &'static str {
        if self.secure {
            "https"
        } else {
            "http"
        }
    }

    fn default_port(&self) -> u16 {
        if self.secure {
            443
        } else {
            80
        }
    }
}

impl fmt::Display for Url {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}://{}", self.scheme(), self.host.text())?;
        if self.port != self.default_port() {
            write!(out, ":{}", self.port)?;
        }
        out.write_str(self.target.text())
    }
}

struct Reader<'a> {
    socket: &'a Socket,
    tls: &'a mut Option<crate::tls::Tls>,
    buffer: [u8; 1024],
    offset: usize,
    length: usize,
    received: usize,
    reads: usize,
    receive_limit: usize,
}

impl Reader<'_> {
    fn byte(&mut self) -> Result<Option<u8>> {
        if self.offset == self.length {
            if self.reads == 4096 {
                return Err(Error::Limit);
            }
            self.reads += 1;
            self.length = match self.tls {
                Some(tls) => tls.read(&mut self.buffer)?,
                None => self.socket.recv(&mut self.buffer, TIMEOUT)?,
            };
            self.offset = 0;
            self.received += self.length;
            if self.received > self.receive_limit {
                return Err(Error::Limit);
            }
            if self.length == 0 {
                return Ok(None);
            }
        }
        let byte = self.buffer[self.offset];
        self.offset += 1;
        Ok(Some(byte))
    }

    fn required(&mut self) -> Result<u8> {
        self.byte()?.ok_or(Error::Response)
    }

    fn line(&mut self, output: &mut [u8]) -> Result<usize> {
        for i in 0..output.len() {
            output[i] = self.required()?;
            if output[i] == b'\n' {
                if i == 0 || output[i - 1] != b'\r' {
                    return Err(Error::Response);
                }
                return Ok(i - 1);
            }
        }
        Err(Error::Limit)
    }
}

struct Head<'a> {
    status: u16,
    length: Option<usize>,
    chunked: bool,
    location: Option<&'a str>,
    no_referrer: bool,
    persistent: bool,
}

fn header(line: &str) -> Result<(&str, &str)> {
    let (name, value) = line.split_once(':').ok_or(Error::Response)?;
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
        || !value
            .bytes()
            .all(|b| b == b'\t' || (0x20..=0x7e).contains(&b))
    {
        return Err(Error::Response);
    }
    Ok((name, value.trim_matches([' ', '\t'])))
}

fn parse_head(data: &[u8]) -> Result<Head<'_>> {
    if !data
        .iter()
        .all(|b| matches!(b, b'\r' | b'\n' | b'\t' | 0x20..=0x7e))
    {
        return Err(Error::Response);
    }
    let text = core::str::from_utf8(data).map_err(|_| Error::Response)?;
    let mut lines = text.split("\r\n");
    let mut status = lines.next().ok_or(Error::Response)?.splitn(3, ' ');
    let http11 = match status.next() {
        Some("HTTP/1.1") => true,
        Some("HTTP/1.0") => false,
        _ => return Err(Error::Response),
    };
    let code = status.next().ok_or(Error::Response)?;
    if code.len() != 3 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Error::Response);
    }
    let status = code.parse().map_err(|_| Error::Response)?;
    if !(100..=599).contains(&status) {
        return Err(Error::Response);
    }
    let mut head = Head {
        status,
        length: None,
        chunked: false,
        location: None,
        no_referrer: false,
        persistent: http11,
    };
    let mut close = false;
    for line in lines {
        if line.is_empty() {
            break;
        }
        let (name, value) = header(line)?;
        if name.eq_ignore_ascii_case("content-length") {
            if head.length.is_some()
                || value.is_empty()
                || !value.bytes().all(|b| b.is_ascii_digit())
            {
                return Err(Error::Response);
            }
            head.length = Some(value.parse().map_err(|_| Error::Limit)?);
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            if head.chunked || !value.eq_ignore_ascii_case("chunked") {
                return Err(Error::Encoding);
            }
            head.chunked = true;
        } else if name.eq_ignore_ascii_case("content-encoding")
            && !value.eq_ignore_ascii_case("identity")
        {
            return Err(Error::Encoding);
        } else if name.eq_ignore_ascii_case("location") && head.location.replace(value).is_some() {
            return Err(Error::Response);
        } else if name.eq_ignore_ascii_case("referrer-policy") {
            head.no_referrer |= value
                .split(',')
                .any(|policy| policy.trim().eq_ignore_ascii_case("no-referrer"));
        } else if name.eq_ignore_ascii_case("connection") {
            for token in value.split(',').map(str::trim) {
                if token.is_empty()
                    || !token
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
                {
                    return Err(Error::Response);
                }
                close |= token.eq_ignore_ascii_case("close");
                head.persistent |= token.eq_ignore_ascii_case("keep-alive");
            }
        }
    }
    if head.chunked && head.length.is_some() {
        return Err(Error::Response);
    }
    if head.status == 204 && (head.chunked || head.length.is_some_and(|length| length != 0)) {
        return Err(Error::Response);
    }
    head.persistent &=
        !close && (head.chunked || head.length.is_some() || matches!(head.status, 204 | 304));
    Ok(head)
}

fn read_head(reader: &mut Reader<'_>, output: &mut [u8]) -> Result<usize> {
    for i in 0..output.len() {
        output[i] = reader.required()?;
        if i >= 3 && &output[i - 3..=i] == b"\r\n\r\n" {
            return Ok(i + 1);
        }
    }
    Err(Error::Limit)
}

fn transfer_body(
    reader: &mut Reader<'_>,
    head: &Head<'_>,
    limit: usize,
    mut sink: impl FnMut(&[u8]) -> Result<()>,
) -> Result<usize> {
    if matches!(head.status, 204 | 304) {
        return Ok(0);
    }
    let mut length = 0;
    let mut buffer = [0; 4096];
    if head.chunked {
        let mut line = [0; 512];
        loop {
            let size = reader.line(&mut line)?;
            let size = line[..size]
                .split(|b| *b == b';')
                .next()
                .ok_or(Error::Response)?;
            if size.is_empty() || !size.iter().all(u8::is_ascii_hexdigit) {
                return Err(Error::Response);
            }
            let size =
                usize::from_str_radix(core::str::from_utf8(size).map_err(|_| Error::Response)?, 16)
                    .map_err(|_| Error::Limit)?;
            if size == 0 {
                let mut trailers = 0;
                loop {
                    let size = reader.line(&mut line)?;
                    trailers += size + 2;
                    if trailers > HEADER_LIMIT {
                        return Err(Error::Limit);
                    }
                    if size == 0 {
                        return Ok(length);
                    }
                    let (name, _) =
                        header(core::str::from_utf8(&line[..size]).map_err(|_| Error::Response)?)?;
                    if name.eq_ignore_ascii_case("content-length")
                        || name.eq_ignore_ascii_case("transfer-encoding")
                    {
                        return Err(Error::Response);
                    }
                }
            }
            let end = length.checked_add(size).ok_or(Error::Limit)?;
            if end > limit {
                return Err(Error::Limit);
            }
            let mut remaining = size;
            while remaining != 0 {
                let count = remaining.min(buffer.len());
                for byte in &mut buffer[..count] {
                    *byte = reader.required()?;
                }
                sink(&buffer[..count])?;
                crate::request::received(count);
                remaining -= count;
            }
            length = end;
            if reader.required()? != b'\r' || reader.required()? != b'\n' {
                return Err(Error::Response);
            }
        }
    } else if let Some(count) = head.length {
        if count > limit {
            return Err(Error::Limit);
        }
        let mut remaining = count;
        while remaining != 0 {
            let count = remaining.min(buffer.len());
            for byte in &mut buffer[..count] {
                *byte = reader.required()?;
            }
            sink(&buffer[..count])?;
            crate::request::received(count);
            remaining -= count;
        }
        Ok(count)
    } else {
        let mut used = 0;
        while let Some(byte) = reader.byte()? {
            if length == limit {
                return Err(Error::Limit);
            }
            buffer[used] = byte;
            used += 1;
            length += 1;
            if used == buffer.len() {
                sink(&buffer)?;
                crate::request::received(used);
                used = 0;
            }
        }
        if used != 0 {
            sink(&buffer[..used])?;
            crate::request::received(used);
        }
        Ok(length)
    }
}

pub struct Response<'a> {
    headers: &'a mut [u8],
    body: &'a mut [u8],
    header_len: usize,
    body_len: usize,
    pub status: u16,
    pub url: Url,
    connection: Option<&'a mut Option<Connection>>,
}

impl Response<'_> {
    /// Release the idle transport before borrowing the process-exclusive TLS scratch arena.
    /// The response buffers remain valid; no subsequent request can overlap this borrow.
    pub fn release_connection(&mut self) -> Result<()> {
        if let Some(connection) = self.connection.as_mut().and_then(|idle| idle.take()) {
            connection.close()?;
        }
        Ok(())
    }
    pub fn headers(&self) -> &[u8] {
        &self.headers[..self.header_len]
    }

    pub fn body(&self) -> &[u8] {
        &self.body[..self.body_len]
    }

    /// Rewrite within the existing response capacity; publish only a checked length.
    pub fn rewrite_body<E: From<Error>>(
        &mut self,
        operation: impl FnOnce(&mut [u8], usize) -> core::result::Result<usize, E>,
    ) -> core::result::Result<(), E> {
        let length = operation(self.body, self.body_len)?;
        if length > self.body.len() {
            return Err(Error::Limit.into());
        }
        self.body_len = length;
        Ok(())
    }
}

pub struct Client {
    headers: &'static mut [u8],
    body: &'static mut [u8],
    memory_reserve: usize,
    keep_alive: bool,
    connection: Option<Connection>,
}

// One idle origin per exclusively borrowed Client, not a process-global cache.
// TLS must be freed before its socket, including on every early return.
struct Connection {
    tls: Option<crate::tls::Tls>,
    socket: Socket,
    origin: Url,
}

impl Connection {
    fn close(mut self) -> Result<()> {
        let tls_result = match self.tls.as_mut() {
            Some(tls) => tls.close(),
            None => Ok(()),
        };
        drop(self.tls);
        let socket_result = self.socket.close().map_err(Error::from);
        tls_result.and(socket_result)
    }
}

#[derive(Clone, Copy)]
pub enum Method {
    Get,
    Post,
}

/// Explicit API requests never follow redirects or replay credentials.
pub struct Request<'a> {
    pub method: Method,
    pub bearer: Option<&'a str>,
    pub content_type: Option<&'a str>,
    pub body: &'a [u8],
    pub prefer_text: bool,
}

pub struct CommandRequest<'a> {
    pub method: &'a str,
    pub headers: &'a [&'a str],
    pub body: &'a [u8],
    pub follow: bool,
    pub connect_timeout_ms: u64,
}

fn command_head(
    url: &Url,
    request: &CommandRequest<'_>,
    headers: bool,
    out: &mut impl Write,
) -> Result<()> {
    if !matches!(
        request.method,
        "GET" | "HEAD" | "POST" | "PUT" | "PATCH" | "DELETE" | "OPTIONS"
    ) || request.method == "HEAD" && !request.body.is_empty()
        || request.body.len() > BODY_LIMIT
        || !(1..=5000).contains(&request.connect_timeout_ms)
        || request.headers.len() > 16
    {
        return Err(Error::Request);
    }
    for line in request.headers {
        let (name, _) = header(line).map_err(|_| Error::Request)?;
        if [
            "host",
            "content-length",
            "transfer-encoding",
            "connection",
            "accept-encoding",
            "expect",
            "upgrade",
            "trailer",
            "proxy-connection",
        ]
        .iter()
        .any(|reserved| name.eq_ignore_ascii_case(reserved))
        {
            return Err(Error::Request);
        }
    }
    write!(out, "{} ", request.method)?;
    for byte in url.target.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=/:?@%".contains(&byte) {
            out.write_char(char::from(*byte))?;
        } else {
            write!(out, "%{:02X}", byte)?;
        }
    }
    write!(out, " HTTP/1.1\r\nHost: {}", url.host.text())?;
    if url.port != url.default_port() {
        write!(out, ":{}", url.port)?;
    }
    out.write_str("\r\nConnection: close\r\nAccept-Encoding: identity\r\n")?;
    let mut content_type = false;
    let mut agent = false;
    let mut accept = false;
    if headers {
        for line in request.headers {
            let (name, _) = header(line)?;
            content_type |= name.eq_ignore_ascii_case("content-type");
            agent |= name.eq_ignore_ascii_case("user-agent");
            accept |= name.eq_ignore_ascii_case("accept");
            write!(out, "{}\r\n", line)?;
        }
    }
    if !agent {
        out.write_str("User-Agent: Minik/0.1\r\n")?;
    }
    if !accept {
        out.write_str("Accept: */*\r\n")?;
    }
    if !request.body.is_empty() || matches!(request.method, "POST" | "PUT" | "PATCH") {
        if !content_type {
            out.write_str("Content-Type: application/x-www-form-urlencoded\r\n")?;
        }
        write!(out, "Content-Length: {}\r\n", request.body.len())?;
    }
    out.write_str("\r\n")?;
    Ok(())
}

fn request_head(
    url: &Url,
    api: Option<&Request<'_>>,
    referrer: Option<&Url>,
    keep_alive: bool,
    out: &mut impl Write,
) -> Result<()> {
    if let Some(api) = api {
        if !url.secure
            || api.body.len() > BODY_LIMIT
            || matches!(api.method, Method::Get) && !api.body.is_empty()
            || api.bearer.is_some_and(|value| {
                value.is_empty()
                    || value.len() > 4096
                    || !value
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-._~+/=".contains(&b))
            })
            || api.content_type.is_some_and(|value| {
                !matches!(
                    value,
                    "application/json" | "application/x-www-form-urlencoded" | "text/plain"
                )
            })
            || !api.body.is_empty() && api.content_type.is_none()
        {
            return Err(Error::Response);
        }
    }
    let method = if api.is_some_and(|r| matches!(r.method, Method::Post)) {
        "POST"
    } else {
        "GET"
    };
    write!(out, "{} ", method)?;
    for byte in url.target.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=/:?@%".contains(byte) {
            out.write_char(char::from(*byte))?;
        } else {
            write!(out, "%{:02X}", byte)?;
        }
    }
    write!(out, " HTTP/1.1\r\nHost: {}", url.host.text())?;
    if url.port != url.default_port() {
        write!(out, ":{}", url.port)?;
    }
    out.write_str("\r\nUser-Agent: Minik/0.1\r\nAccept: */*\r\nAccept-Encoding: identity\r\n")?;
    out.write_str(if keep_alive {
        "Connection: keep-alive\r\n"
    } else {
        "Connection: close\r\n"
    })?;
    if let Some(source) = referrer.filter(|source| source.same_origin(url)) {
        write!(
            out,
            "Referer: {}://{}",
            if source.secure { "https" } else { "http" },
            source.host.text()
        )?;
        if source.port != source.default_port() {
            write!(out, ":{}", source.port)?;
        }
        out.write_str("/\r\n")?;
    }
    if let Some(api) = api {
        if let Some(token) = api.bearer {
            write!(out, "Authorization: Bearer {}\r\n", token)?;
        }
        if let Some(kind) = api.content_type {
            write!(out, "Content-Type: {}\r\n", kind)?;
        }
        if api.prefer_text {
            out.write_str("Prefer: outlook.body-content-type=\"text\"\r\n")?;
        }
        if matches!(api.method, Method::Post) {
            write!(out, "Content-Length: {}\r\n", api.body.len())?;
        }
    }
    out.write_str("\r\n")?;
    Ok(())
}

impl Client {
    /// Opt in only with exclusive process TLS ownership. Other clients default to
    /// closing each request; the current TLS bridge admits just one live session.
    pub fn set_keep_alive(&mut self, enabled: bool) {
        if !enabled {
            self.connection = None;
        }
        self.keep_alive = enabled;
    }

    pub fn close_idle_connections(&mut self) -> Result<()> {
        if let Some(connection) = self.connection.take() {
            connection.close()?;
        }
        Ok(())
    }
    /// Reserve reusable, process-lifetime TLS storage before loading rich caches.
    pub fn preallocate_tls_workspace(&mut self) -> Result<()> {
        crate::tls::preallocate_workspace()
    }
    /// Temporarily reuse the exclusively idle workspace; never borrow a live session.
    pub fn with_idle_tls_workspace<R>(
        length: usize,
        operation: impl FnOnce(&mut [u8]) -> R,
    ) -> Result<Option<R>> {
        crate::tls::with_idle_workspace(length, operation)
    }

    /// Reuse caller-owned process-lifetime storage (at least 4 KiB / 256 KiB).
    pub fn with_buffers(headers: &'static mut [u8], body: &'static mut [u8]) -> Result<Self> {
        if headers.len() < HEADER_LIMIT || body.len() < BODY_LIMIT {
            return Err(Error::Limit);
        }
        Self::with_bounded_buffers(headers, &mut body[..BODY_LIMIT])
    }

    /// Reuse a caller-selected smaller response budget without charging unused pages.
    pub fn with_bounded_buffers(
        headers: &'static mut [u8],
        body: &'static mut [u8],
    ) -> Result<Self> {
        if headers.len() < HEADER_LIMIT || body.is_empty() || body.len() > BODY_LIMIT {
            return Err(Error::Limit);
        }
        Ok(Self {
            headers: &mut headers[..HEADER_LIMIT],
            memory_reserve: body.len(),
            body,
            keep_alive: false,
            connection: None,
        })
    }

    /// Allocate once per command; all subsequent requests reuse these pages.
    pub fn new() -> Result<Self> {
        let pointer = crate::allocate_pages(HEADER_LIMIT / crate::PAGE_SIZE)?;
        // Fresh process-owned pages are exclusive and live until process exit.
        let headers = unsafe { core::slice::from_raw_parts_mut(pointer, HEADER_LIMIT) };
        let pointer = crate::allocate_pages(BODY_LIMIT / crate::PAGE_SIZE)?;
        let body = unsafe { core::slice::from_raw_parts_mut(pointer, BODY_LIMIT) };
        // ALLOC_PAGES eagerly charges this storage; do not reserve it twice.
        Ok(Self {
            headers,
            body,
            memory_reserve: 0,
            keep_alive: false,
            connection: None,
        })
    }

    pub fn get(&mut self, input: &str) -> Result<Response<'_>> {
        fetch(
            self.headers,
            self.body,
            input,
            self.memory_reserve,
            self.keep_alive.then_some(&mut self.connection),
        )
    }
    /// Conservative resource context: same-origin origin only, no credentials/query/fragment.
    /// Pass None when the document or resource forbids a referrer.
    pub fn get_resource(&mut self, input: &str, referrer: Option<&str>) -> Result<Response<'_>> {
        let mut offset = 0;
        let mut connection = self.keep_alive.then_some(&mut self.connection);
        let (status, url, header_len, body_len) = fetch_with::<2048>(
            self.headers,
            input,
            self.body.len(),
            512 * 1024,
            self.memory_reserve,
            None,
            None,
            None,
            referrer,
            connection.as_deref_mut(),
            |bytes| {
                self.body[offset..offset + bytes.len()].copy_from_slice(bytes);
                offset += bytes.len();
                Ok(())
            },
        )?;
        Ok(Response {
            headers: self.headers,
            body: self.body,
            header_len,
            body_len,
            status,
            url,
            connection,
        })
    }

    /// Stream a resource into temporary caller-owned storage, preserving headers and redirects.
    pub fn get_resource_into<'a>(
        &'a mut self,
        input: &str,
        referrer: Option<&str>,
        body: &'a mut [u8],
    ) -> Result<Response<'a>> {
        if body.is_empty() || body.len() > STREAM_LIMIT {
            self.connection = None;
            return Err(Error::Limit);
        }
        let mut offset = 0;
        let mut connection = self.keep_alive.then_some(&mut self.connection);
        let (status, url, header_len, body_len) = fetch_with::<2048>(
            self.headers,
            input,
            body.len(),
            STREAM_LIMIT + 512 * 1024,
            self.memory_reserve + body.len(),
            None,
            None,
            None,
            referrer,
            connection.as_deref_mut(),
            |bytes| {
                body[offset..offset + bytes.len()].copy_from_slice(bytes);
                offset += bytes.len();
                Ok(())
            },
        )?;
        Ok(Response {
            headers: self.headers,
            body,
            header_len,
            body_len,
            status,
            url,
            connection,
        })
    }

    pub fn request(&mut self, input: &str, request: &Request<'_>) -> Result<Response<'_>> {
        self.close_idle_connections()?;
        let mut offset = 0;
        let (status, url, header_len, body_len) = fetch_with::<8192>(
            self.headers,
            input,
            self.body.len(),
            512 * 1024,
            self.memory_reserve,
            None,
            Some(request),
            None,
            None,
            None,
            |bytes| {
                self.body[offset..offset + bytes.len()].copy_from_slice(bytes);
                offset += bytes.len();
                Ok(())
            },
        )?;
        Ok(Response {
            headers: self.headers,
            body: self.body,
            header_len,
            body_len,
            status,
            url,
            connection: None,
        })
    }

    pub fn command(&mut self, input: &str, request: &CommandRequest<'_>) -> Result<Response<'_>> {
        self.close_idle_connections()?;
        let mut offset = 0;
        let (status, url, header_len, body_len) = fetch_with::<8192>(
            self.headers,
            input,
            self.body.len(),
            512 * 1024,
            self.memory_reserve,
            None,
            None,
            Some(request),
            None,
            None,
            |bytes| {
                self.body[offset..offset + bytes.len()].copy_from_slice(bytes);
                offset += bytes.len();
                Ok(())
            },
        )?;
        Ok(Response {
            headers: self.headers,
            body: self.body,
            header_len,
            body_len,
            status,
            url,
            connection: None,
        })
    }
}

pub fn get(input: &str) -> Result<Response<'static>> {
    let client = Client::new()?;
    fetch(
        client.headers,
        client.body,
        input,
        client.memory_reserve,
        None,
    )
}

fn fetch<'a>(
    headers: &'a mut [u8],
    body: &'a mut [u8],
    input: &str,
    memory_reserve: usize,
    mut connection: Option<&'a mut Option<Connection>>,
) -> Result<Response<'a>> {
    let mut offset = 0;
    let (status, url, header_len, body_len) = fetch_with::<1536>(
        headers,
        input,
        body.len(),
        512 * 1024,
        memory_reserve,
        None,
        None,
        None,
        None,
        connection.as_deref_mut(),
        |bytes| {
            body[offset..offset + bytes.len()].copy_from_slice(bytes);
            offset += bytes.len();
            Ok(())
        },
    )?;
    Ok(Response {
        headers,
        body,
        header_len,
        body_len,
        status,
        url,
        connection,
    })
}

/// A bounded successful-response stream. The caller owns staging, hashing and cleanup.
pub fn stream_get(
    input: &str,
    limit: usize,
    sink: impl FnMut(&[u8]) -> Result<()>,
) -> Result<usize> {
    stream_get_resolved(input, limit, sink).map(|(length, _)| length)
}

/// Successful bounded stream plus the final URL for safe relative references.
pub fn stream_get_resolved(
    input: &str,
    limit: usize,
    sink: impl FnMut(&[u8]) -> Result<()>,
) -> Result<(usize, Url)> {
    if limit > STREAM_LIMIT {
        return Err(Error::Limit);
    }
    let mut headers = [0; HEADER_LIMIT];
    let (_, url, _, length) = fetch_with::<1536>(
        &mut headers,
        input,
        limit,
        STREAM_LIMIT + 512 * 1024,
        0,
        Some(200),
        None,
        None,
        None,
        None,
        sink,
    )?;
    Ok((length, url))
}

fn redirect_referrer(source: &mut Option<Url>, current: &Url, next: &Url, no_referrer: bool) {
    if no_referrer || !current.same_origin(next) {
        *source = None;
    }
}

fn fetch_with<const REQUEST_BYTES: usize>(
    headers: &mut [u8],
    input: &str,
    limit: usize,
    receive_limit: usize,
    memory_reserve: usize,
    expected_status: Option<u16>,
    api: Option<&Request<'_>>,
    command: Option<&CommandRequest<'_>>,
    referrer: Option<&str>,
    mut idle: Option<&mut Option<Connection>>,
    mut sink: impl FnMut(&[u8]) -> Result<()>,
) -> Result<(u16, Url, usize, usize)> {
    // Taking the lease first invalidates it on URL, validation, cancellation or I/O errors.
    let mut cached = idle.as_mut().and_then(|slot| slot.take());
    let mut url = Url::parse(input)?;
    // Ordinary GETs retain their smaller frame on the native 64-KiB stack.
    let mut request = Buffer::<REQUEST_BYTES>::default();
    let mut referrer = referrer.map(Url::parse).transpose()?;
    let mut forward_headers = true;
    if let Some(command) = command {
        command_head(&url, command, forward_headers, &mut request)?;
    } else {
        request_head(&url, api, referrer.as_ref(), idle.is_some(), &mut request)?;
    }
    for redirects in 0..=5 {
        crate::request::stage(1, url.host.text())?;
        if cached
            .as_ref()
            .is_some_and(|connection| !connection.origin.same_origin(&url))
        {
            cached = None;
        }
        let reused = cached.is_some();
        let mut connection = match cached.take() {
            Some(connection) => connection,
            None => {
                let peer = SocketAddress::new(dns::resolve(url.host.text())?.0, url.port);
                let socket = Socket::new(TCP)?;
                crate::request::stage(2, url.host.text())?;
                socket.connect(
                    peer,
                    command.map_or(TIMEOUT, |request| request.connect_timeout_ms),
                )?;
                let tls = if url.secure {
                    crate::request::stage(3, url.host.text())?;
                    Some(crate::tls::Tls::open(
                        socket.handle(),
                        url.host.text(),
                        memory_reserve,
                    )?)
                } else {
                    None
                };
                Connection {
                    tls,
                    socket,
                    origin: url.resolve("/")?,
                }
            }
        };
        crate::request::stage(4, url.host.text())?;
        // Never replay: send_all may have written a partial request before failing.
        match &mut connection.tls {
            Some(tls) if reused => tls.send_next_request_head(request.bytes())?,
            Some(tls) => tls.send_all(request.bytes())?,
            None => connection.socket.send_all(request.bytes(), TIMEOUT)?,
        }
        if let Some(api) = api {
            match &mut connection.tls {
                Some(tls) => tls.send_all(api.body)?,
                None => connection.socket.send_all(api.body, TIMEOUT)?,
            }
        }
        if let Some(command) = command {
            match &mut connection.tls {
                Some(tls) => tls.send_all(command.body)?,
                None => connection.socket.send_all(command.body, TIMEOUT)?,
            }
        }
        let mut reader = Reader {
            socket: &connection.socket,
            tls: &mut connection.tls,
            buffer: [0; 1024],
            offset: 0,
            length: 0,
            received: 0,
            reads: 0,
            receive_limit,
        };
        crate::request::stage(5, url.host.text())?;
        let mut header_len = read_head(&mut reader, headers)?;
        let mut head = parse_head(&headers[..header_len])?;
        let mut informational = 0;
        while head.status < 200 {
            if head.status == 101 || informational == 4 {
                return Err(Error::Response);
            }
            informational += 1;
            header_len = read_head(&mut reader, headers)?;
            head = parse_head(&headers[..header_len])?;
        }
        crate::request::response(head.status, head.length);
        if matches!(head.status, 301 | 302 | 303 | 307 | 308) && command.map_or(true, |r| r.follow)
        {
            if api.is_some() {
                return Err(Error::Status(head.status));
            }
            if command.is_some_and(|r| !matches!(r.method, "GET" | "HEAD") || !r.body.is_empty()) {
                return Err(Error::Status(head.status));
            }
            if redirects == 5 {
                return Err(Error::Redirects);
            }
            let next = url.resolve(head.location.ok_or(Error::Response)?)?;
            if url.secure && !next.secure {
                return Err(Error::Downgrade);
            }
            redirect_referrer(&mut referrer, &url, &next, head.no_referrer);
            if !url.same_origin(&next) {
                forward_headers = false;
            }
            // Redirect bodies are not consumed; never return this transport to the pool.
            connection.close()?;
            url = next;
            request.clear();
            if let Some(command) = command {
                command_head(&url, command, forward_headers, &mut request)?;
            } else {
                request_head(&url, None, referrer.as_ref(), idle.is_some(), &mut request)?;
            }
            continue;
        }
        let status = head.status;
        if expected_status.is_some_and(|expected| status != expected) {
            return Err(Error::Status(status));
        }
        crate::request::stage(6, url.host.text())?;
        let body_len = if command.is_some_and(|r| r.method == "HEAD") {
            0
        } else {
            transfer_body(&mut reader, &head, limit, &mut sink)?
        };
        if reader.offset != reader.length {
            return Err(Error::Response);
        }
        crate::request::check()?;
        if head.persistent {
            if let Some(slot) = idle.as_mut() {
                // Retain only the origin, not request credentials or private paths.
                connection.origin = url.resolve("/")?;
                **slot = Some(connection);
                return Ok((status, url, header_len, body_len));
            }
        }
        connection.close()?;
        return Ok((status, url, header_len, body_len));
    }
    Err(Error::Redirects)
}

#[cfg(test)]
mod resource_tests {
    use super::*;
    #[test]
    fn command_requests_frame_literal_bodies_and_reject_header_injection() {
        let url = Url::parse("http://example.test/hello|world").unwrap();
        let headers = ["Content-Type: application/json", "X-Tag: alpha beta"];
        let request = CommandRequest {
            method: "PATCH",
            headers: &headers,
            body: b"{}",
            follow: true,
            connect_timeout_ms: 1000,
        };
        let mut output = Buffer::<2048>::default();
        command_head(&url, &request, true, &mut output).unwrap();
        assert!(output
            .text()
            .starts_with("PATCH /hello%7Cworld HTTP/1.1\r\n"));
        assert!(output.text().contains("\r\nContent-Length: 2\r\n"));
        assert!(output.text().contains("\r\nX-Tag: alpha beta\r\n"));
        assert_eq!(output.text().matches("Content-Type:").count(), 1);
        for line in [
            "Host: other.test",
            "Content-Length: 7",
            "Transfer-Encoding: chunked",
            "X-Tag: hello\r\nInjected: true",
            "Connection: keep-alive",
            "Accept-Encoding: gzip",
        ] {
            let headers = [line];
            let request = CommandRequest {
                headers: &headers,
                ..request
            };
            output.clear();
            assert!(matches!(
                command_head(&url, &request, true, &mut output),
                Err(Error::Request)
            ));
        }
    }

    #[test]
    fn command_redirects_strip_all_custom_headers_and_keep_api_tls_requirement() {
        let url = Url::parse("http://example.test/").unwrap();
        let request = CommandRequest {
            method: "HEAD",
            headers: &["X-Private: secret"],
            body: b"",
            follow: true,
            connect_timeout_ms: 1000,
        };
        let mut output = Buffer::<2048>::default();
        command_head(&url, &request, false, &mut output).unwrap();
        assert!(output.text().starts_with("HEAD / HTTP/1.1\r\n"));
        assert!(!output.text().contains("secret"));
        let api = Request {
            method: Method::Get,
            bearer: None,
            content_type: None,
            body: b"",
            prefer_text: false,
        };
        assert!(request_head(&url, Some(&api), None, false, &mut output).is_err());
    }

    #[test]
    fn resource_referrer_is_same_origin_only_and_excludes_private_url_data() {
        let source = Url::parse("https://Example.com/private?token=secret#fragment").unwrap();
        for (target, expected) in [
            (
                "https://example.com/font.woff2",
                Some("https://example.com/"),
            ),
            ("https://example.com:443/font", Some("https://example.com/")),
            ("https://other.example/font", None),
            ("https://example.com:8443/font", None),
            ("http://example.com/font", None),
        ] {
            let target = Url::parse(target).unwrap();
            let mut out = Buffer::<2048>::default();
            request_head(&target, None, Some(&source), false, &mut out).unwrap();
            if let Some(origin) = expected {
                assert!(out
                    .text()
                    .contains(&std::format!("\r\nReferer: {origin}\r\n")));
            } else {
                assert!(!out.text().contains("Referer:"));
            }
            assert!(
                !out.text().contains("secret")
                    && !out.text().contains("private")
                    && !out.text().contains("fragment")
            );
            out.clear();
            request_head(&target, None, None, false, &mut out).unwrap();
            assert!(!out.text().contains("Referer:"));
        }
        assert!(Url::parse("https://user:secret@example.com/private").is_err());
    }
    #[test]
    fn resource_uri_encoding_preserves_queries_and_existing_escapes() {
        let url =
            Url::parse("https://example.com/wss/fonts?families=SF+Pro,v3|SF+Pro+Icons,v3&x=%20")
                .unwrap();
        let mut out = Buffer::<2048>::default();
        request_head(&url, None, None, false, &mut out).unwrap();
        assert!(out
            .text()
            .starts_with("GET /wss/fonts?families=SF+Pro,v3%7CSF+Pro+Icons,v3&x=%20 HTTP/1.1"));
    }
    #[test]
    fn redirects_never_restore_stripped_resource_referrer() {
        let a = Url::parse("https://example.com/font").unwrap();
        let b = Url::parse("https://other.example/font").unwrap();
        for policy in [true, false] {
            let mut source = Some(Url::parse("https://example.com/private?token=secret").unwrap());
            let head=parse_head(b"HTTP/1.1 302 Found\r\nReferrer-Policy: origin, NO-REFERRER\r\nLocation: /font\r\n\r\n").unwrap();
            assert!(head.no_referrer);
            if policy {
                redirect_referrer(&mut source, &a, &a, head.no_referrer);
            } else {
                redirect_referrer(&mut source, &a, &b, false);
                redirect_referrer(&mut source, &b, &a, false);
            }
            let mut out = Buffer::<2048>::default();
            request_head(&a, None, source.as_ref(), false, &mut out).unwrap();
            assert!(!out.text().contains("Referer:") && !out.text().contains("secret"));
        }
    }
}
