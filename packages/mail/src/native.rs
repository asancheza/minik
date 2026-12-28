use crate::{
    api_url, component, document, field, oauth, validate_next, Config, Error, FolderPage, Message,
    MessagePage, Provider, Result, SendResult, Text, JSON_TOKENS,
};
use core::fmt::Write;
use minik_json::Token;
use minik_user::http::{self, Method, Request};
use minik_user::{Socket, SocketAddress, TCP};

pub struct Client {
    provider: Provider,
    client_id: Text<253>,
    tenant: Text<32>,
    http: http::Client,
    tokens: oauth::Tokens,
    scratch: &'static mut Text<32768>,
    json: &'static mut [Token],
    device: Option<oauth::Device>,
    google: Option<oauth::Google>,
    listener: Option<Socket>,
    google_ready: bool,
    _storage: Storage,
}
struct Storage {
    address: *mut u8,
    pages: usize,
}
impl Drop for Storage {
    fn drop(&mut self) {
        for offset in 0..self.pages * minik_user::PAGE_SIZE {
            unsafe { core::ptr::write_volatile(self.address.add(offset), 0) };
        }
        if let Err(error) = minik_user::memory::unmap(self.address as u64, self.pages) {
            minik_user::eprintln!("mail: cannot release owned request storage ({})", error);
        }
    }
}
fn now() -> Result<u64> {
    minik_user::monotonic_ms().map_err(Error::Platform)
}
impl From<http::Error> for Error {
    fn from(error: http::Error) -> Self {
        match error {
            http::Error::Status(status) => Self::Http(status),
            http::Error::System(code) | http::Error::TlsPlatform(_, code) => Self::Platform(code),
            http::Error::Tls(code, flags) => Self::Tls(code, flags),
            http::Error::Limit => Self::Limit,
            http::Error::Url | http::Error::Downgrade => Self::Endpoint,
            http::Error::Encoding => Self::Encoding,
            _ => Self::Transport,
        }
    }
}
fn status_error(tokens: &mut oauth::Tokens, status: u16) -> Error {
    if status == 401 {
        tokens.clear();
    }
    Error::Http(status)
}
fn platform<T>(v: minik_user::Result<T>) -> Result<T> {
    v.map_err(Error::Platform)
}
impl Client {
    pub fn provider(&self) -> Provider {
        self.provider
    }
    pub fn new(provider: Provider, config: &Config<'_>) -> Result<Self> {
        config.validate(provider)?;
        let scratch_pages = core::mem::size_of::<Text<32768>>().div_ceil(minik_user::PAGE_SIZE);
        let json_pages =
            (core::mem::size_of::<Token>() * JSON_TOKENS).div_ceil(minik_user::PAGE_SIZE);
        let pages = scratch_pages
            + json_pages
            + (http::HEADER_LIMIT + http::BODY_LIMIT) / minik_user::PAGE_SIZE;
        let pointer = platform(minik_user::memory::reserve(
            pages,
            minik_user::VM_READ | minik_user::VM_WRITE,
        ))? as *mut u8;
        let storage = Storage {
            address: pointer,
            pages,
        };
        for offset in (0..pages * minik_user::PAGE_SIZE).step_by(minik_user::PAGE_SIZE) {
            unsafe { core::ptr::write_volatile(pointer.add(offset), 0) };
        }
        // Disjoint page-aligned regions in fresh zeroed process-owned storage.
        // Storage clears/unmaps only after the client's last use of these views.
        let scratch = unsafe { &mut *pointer.cast::<Text<32768>>() };
        let pointer = unsafe { pointer.add(scratch_pages * minik_user::PAGE_SIZE) };
        let json = unsafe { core::slice::from_raw_parts_mut(pointer.cast::<Token>(), JSON_TOKENS) };
        let pointer = unsafe { pointer.add(json_pages * minik_user::PAGE_SIZE) };
        let headers = unsafe { core::slice::from_raw_parts_mut(pointer, http::HEADER_LIMIT) };
        let body = unsafe {
            core::slice::from_raw_parts_mut(pointer.add(http::HEADER_LIMIT), http::BODY_LIMIT)
        };
        Ok(Self {
            provider,
            client_id: Text::new(config.client_id)?,
            tenant: Text::new(config.tenant)?,
            http: http::Client::with_buffers(headers, body).map_err(Error::from)?,
            tokens: oauth::Tokens::default(),
            scratch,
            json,
            device: None,
            google: None,
            listener: None,
            google_ready: false,
            _storage: storage,
        })
    }
    pub fn connected(&self) -> Result<bool> {
        Ok(self.tokens.connected(now()?))
    }
    pub fn disconnect(&mut self) {
        self.cancel_sign_in();
        self.tokens.clear();
        self.scratch.clear();
    }
    pub fn cancel_sign_in(&mut self) {
        self.device = None;
        self.google = None;
        self.listener = None;
        self.google_ready = false;
        self.scratch.clear();
    }
    pub fn device(&self) -> Option<&oauth::Device> {
        self.device.as_ref()
    }

    pub fn begin_outlook(&mut self) -> Result<()> {
        if self.provider != Provider::Outlook {
            return Err(Error::Configuration);
        }
        self.disconnect();
        let mut url = Text::<1100>::default();
        oauth::Device::request(
            &Config {
                client_id: self.client_id.as_str(),
                tenant: self.tenant.as_str(),
            },
            &mut url,
            self.scratch,
        )?;
        let response = self
            .http
            .request(
                url.as_str(),
                &Request {
                    method: Method::Post,
                    bearer: None,
                    content_type: Some("application/x-www-form-urlencoded"),
                    body: self.scratch.as_str().as_bytes(),
                    prefer_text: false,
                },
            )
            .map_err(Error::from)?;
        self.scratch.clear();
        if response.status != 200 {
            return Err(status_error(&mut self.tokens, response.status));
        }
        self.device = Some(oauth::Device::parse(
            document(response.body(), self.json)?.root(),
            now()?,
        )?);
        Ok(())
    }
    pub fn poll_outlook(&mut self) -> Result<()> {
        let config = Config {
            client_id: self.client_id.as_str(),
            tenant: self.tenant.as_str(),
        };
        self.scratch.clear();
        self.device
            .as_mut()
            .ok_or(Error::State)?
            .poll_body(&config, now()?, self.scratch)?;
        let mut url = Text::<1100>::default();
        oauth::token_url(self.provider, &config, &mut url)?;
        let response = self
            .http
            .request(
                url.as_str(),
                &Request {
                    method: Method::Post,
                    bearer: None,
                    content_type: Some("application/x-www-form-urlencoded"),
                    body: self.scratch.as_str().as_bytes(),
                    prefer_text: false,
                },
            )
            .map_err(Error::from)?;
        self.scratch.clear();
        let doc = document(response.body(), self.json)?;
        if response.status == 400 {
            return self
                .device
                .as_mut()
                .ok_or(Error::State)?
                .error(oauth::provider_error(doc.root())?, now()?);
        }
        if response.status != 200 {
            return self
                .device
                .as_mut()
                .ok_or(Error::State)?
                .error(Error::Http(response.status), now()?);
        }
        self.tokens
            .accept(self.provider, doc.root(), now()?, false)?;
        self.device = None;
        Ok(())
    }
    /// Current Minik socket binding does not support 127.0.0.1 listeners.
    pub fn begin_google(&mut self, _url: &mut impl Write) -> Result<()> {
        if self.provider != Provider::Gmail {
            return Err(Error::Configuration);
        }
        Err(Error::LoopbackUnavailable)
    }
    /// A trusted companion must FIRST bind its own loopback listener, then
    /// open this URL in an external browser in that same network namespace.
    pub fn begin_google_handoff(&mut self, loopback_port: u16, url: &mut impl Write) -> Result<()> {
        if self.provider != Provider::Gmail {
            return Err(Error::Configuration);
        }
        self.disconnect();
        let mut entropy = [0; 64];
        let code = unsafe {
            minik_user::raw_syscall(
                minik_user::RANDOM_BYTES,
                entropy.as_mut_ptr() as u64,
                entropy.len() as u64,
                0,
                0,
            )
        };
        if code != 64 {
            return Err(Error::Transport);
        }
        let mut verifier = oauth::Google::verifier(&entropy)?;
        let challenge =
            minik_user::crypto::sha256(verifier.as_str().as_bytes()).map_err(Error::from)?;
        verifier.clear();
        let flow = oauth::Google::begin(
            &Config {
                client_id: self.client_id.as_str(),
                tenant: self.tenant.as_str(),
            },
            &entropy,
            &challenge,
            loopback_port,
            now()?,
            url,
        )?;
        for byte in &mut entropy {
            unsafe { core::ptr::write_volatile(byte, 0) };
        }
        self.google = Some(flow);
        Ok(())
    }
    /// Bind an explicit guest TCP port. Deployment must forward ONLY host
    /// 127.0.0.1:host_loopback_port to this guest port before opening the URL.
    pub fn begin_google_forwarded(
        &mut self,
        guest_port: u16,
        host_loopback_port: u16,
        url: &mut impl Write,
    ) -> Result<()> {
        if guest_port == 0 || host_loopback_port == 0 {
            return Err(Error::Configuration);
        }
        self.begin_google_handoff(host_loopback_port, url)?;
        let listener = platform(Socket::new(TCP))?;
        if let Err(error) = platform(listener.bind(SocketAddress::new([0; 4], guest_port)))
            .and_then(|_| platform(listener.listen(1)))
        {
            self.cancel_sign_in();
            return Err(error);
        }
        self.listener = Some(listener);
        Ok(())
    }
    pub fn poll_google(&mut self) -> Result<()> {
        self.receive_google_callback()?;
        self.finish_google_callback()
    }
    /// Nonblocking accept, followed by a bounded 1-second callback read. The
    /// separate finish action permits event loops to schedule token exchange.
    pub fn receive_google_callback(&mut self) -> Result<()> {
        if let Err(error) = self.google.as_mut().ok_or(Error::State)?.check(now()?) {
            self.cancel_sign_in();
            return Err(error);
        }
        let Some(listener) = &self.listener else {
            return Err(Error::Pending);
        };
        let (socket, _) = match listener.try_accept() {
            Ok(v) => v,
            Err(minik_user::WOULD_BLOCK) => return Err(Error::Pending),
            Err(error) => return Err(Error::Platform(error)),
        };
        let mut request = [0; 4096];
        let mut used = 0;
        let start = now()?;
        loop {
            if used == request.len() {
                return Err(Error::Limit);
            }
            if now()?.saturating_sub(start) >= 1000 {
                return Err(Error::Platform(minik_user::TIMED_OUT));
            }
            let count = platform(socket.recv(&mut request[used..], 1000))?;
            if count == 0 {
                return Err(Error::Encoding);
            }
            used += count;
            if request[..used].windows(4).any(|w| w == b"\r\n\r\n") {
                break;
            }
        }
        let line = core::str::from_utf8(&request[..used])
            .map_err(|_| Error::Encoding)?
            .split("\r\n")
            .next()
            .ok_or(Error::Encoding)?;
        let target = line
            .strip_prefix("GET ")
            .and_then(|s| s.strip_suffix(" HTTP/1.1"))
            .ok_or(Error::Encoding)?;
        self.scratch.clear();
        let result = self.google.as_mut().ok_or(Error::State)?.callback_body(
            &Config {
                client_id: self.client_id.as_str(),
                tenant: self.tenant.as_str(),
            },
            target,
            now()?,
            self.scratch,
        );
        for b in &mut request {
            unsafe { core::ptr::write_volatile(b, 0) };
        }
        platform(socket.send_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 48\r\nConnection: close\r\nCache-Control: no-store\r\nContent-Security-Policy: default-src 'none'\r\n\r\nReturn to Minik to see the sign-in result/error.\n", 1000))?;
        platform(socket.close())?;
        result?;
        self.google = None;
        self.listener = None;
        self.google_ready = true;
        Ok(())
    }
    pub fn finish_google_callback(&mut self) -> Result<()> {
        if !self.google_ready {
            return Err(Error::State);
        }
        self.google_ready = false;
        self.exchange(false)
    }
    /// Feed only the companion's private callback request target here, never
    /// a normal browser URL/history entry. State/expiry/replay are validated.
    pub fn complete_google_handoff(&mut self, target: &str) -> Result<()> {
        self.scratch.clear();
        self.google.as_mut().ok_or(Error::State)?.callback_body(
            &Config {
                client_id: self.client_id.as_str(),
                tenant: self.tenant.as_str(),
            },
            target,
            now()?,
            self.scratch,
        )?;
        self.google = None;
        self.exchange(false)
    }
    fn exchange(&mut self, refreshing: bool) -> Result<()> {
        let mut url = Text::<1100>::default();
        oauth::token_url(
            self.provider,
            &Config {
                client_id: self.client_id.as_str(),
                tenant: self.tenant.as_str(),
            },
            &mut url,
        )?;
        let response = self
            .http
            .request(
                url.as_str(),
                &Request {
                    method: Method::Post,
                    bearer: None,
                    content_type: Some("application/x-www-form-urlencoded"),
                    body: self.scratch.as_str().as_bytes(),
                    prefer_text: false,
                },
            )
            .map_err(Error::from);
        self.scratch.clear();
        let response = response?;
        let doc = document(response.body(), self.json)?;
        if response.status == 400 {
            let error = oauth::provider_error(doc.root())?;
            self.tokens.clear();
            return Err(error);
        }
        if response.status != 200 {
            return Err(status_error(&mut self.tokens, response.status));
        }
        self.tokens
            .accept(self.provider, doc.root(), now()?, refreshing)
    }
    pub fn refresh(&mut self) -> Result<()> {
        self.scratch.clear();
        self.tokens.refresh_body(
            &Config {
                client_id: self.client_id.as_str(),
                tenant: self.tenant.as_str(),
            },
            self.provider,
            self.scratch,
        )?;
        self.exchange(true)
    }
    fn ensure(&mut self) -> Result<()> {
        if self.tokens.connected(now()?) {
            return Ok(());
        }
        if self.tokens.can_refresh() {
            return self.refresh();
        }
        self.tokens.bearer(now()?).map(|_| ())
    }
    pub fn folders(&mut self, cursor: &str) -> Result<FolderPage> {
        let mut page = FolderPage::default();
        self.folders_into(cursor, &mut page)?;
        Ok(page)
    }
    pub fn folders_into(&mut self, cursor: &str, page: &mut FolderPage) -> Result<()> {
        let result = self.fetch_folders(cursor, page);
        if result.is_err() {
            page.len = 0;
            page.next.clear();
        }
        result
    }
    fn fetch_folders(&mut self, cursor: &str, page: &mut FolderPage) -> Result<()> {
        self.ensure()?;
        let mut url = Text::<1100>::default();
        if cursor.is_empty() {
            api_url(
                self.provider,
                if self.provider == Provider::Gmail {
                    "labels"
                } else {
                    "mailFolders?$top=32&$select=id,displayName"
                },
                &mut url,
            )?;
        } else {
            validate_next(self.provider, cursor, "mailFolders")?;
            url.write_str(cursor)?;
        }
        let response = self
            .http
            .request(
                url.as_str(),
                &Request {
                    method: Method::Get,
                    bearer: Some(self.tokens.bearer(now()?)?),
                    content_type: None,
                    body: &[],
                    prefer_text: false,
                },
            )
            .map_err(Error::from)?;
        if response.status != 200 {
            return Err(status_error(&mut self.tokens, response.status));
        }
        crate::folders_into(
            self.provider,
            document(response.body(), self.json)?.root(),
            page,
        )
    }
    pub fn list(&mut self, folder: &str, cursor: &str) -> Result<MessagePage> {
        let mut page = MessagePage::default();
        self.list_into(folder, cursor, &mut page)?;
        Ok(page)
    }
    pub fn list_into(&mut self, folder: &str, cursor: &str, page: &mut MessagePage) -> Result<()> {
        let result = self.fetch_list(folder, cursor, page);
        if result.is_err() {
            page.len = 0;
            page.next.clear();
        }
        result
    }
    fn fetch_list(&mut self, folder: &str, cursor: &str, page: &mut MessagePage) -> Result<()> {
        self.ensure()?;
        if folder.is_empty() || folder.len() > 192 {
            return Err(Error::Limit);
        }
        let mut collection = Text::<768>::default();
        if self.provider == Provider::Outlook {
            collection.write_str("mailFolders/")?;
            component(folder, &mut collection)?;
            collection.write_str("/messages")?;
        }
        let mut url = Text::<1100>::default();
        match self.provider {
            Provider::Gmail => {
                api_url(self.provider, "messages?maxResults=12&labelIds=", &mut url)?;
                component(folder, &mut url)?;
                if !cursor.is_empty() {
                    url.write_str("&pageToken=")?;
                    component(cursor, &mut url)?;
                }
            }
            Provider::Outlook => {
                if cursor.is_empty() {
                    api_url(self.provider, collection.as_str(), &mut url)?;
                    url.write_str("?$top=12&$select=id,subject,from,bodyPreview")?;
                } else {
                    validate_next(self.provider, cursor, collection.as_str())?;
                    url.write_str(cursor)?;
                }
            }
        }
        let response = self
            .http
            .request(
                url.as_str(),
                &Request {
                    method: Method::Get,
                    bearer: Some(self.tokens.bearer(now()?)?),
                    content_type: None,
                    body: &[],
                    prefer_text: false,
                },
            )
            .map_err(Error::from)?;
        if response.status != 200 {
            return Err(status_error(&mut self.tokens, response.status));
        }
        crate::summaries_into(
            self.provider,
            document(response.body(), self.json)?.root(),
            collection.as_str(),
            page,
        )?;
        if self.provider == Provider::Gmail {
            for item in &mut page.items[..page.len] {
                url = Text::default();
                api_url(self.provider, "messages/", &mut url)?;
                component(item.id.as_str(), &mut url)?;
                url.write_str("?format=metadata&metadataHeaders=From&metadataHeaders=Subject")?;
                let response = self
                    .http
                    .request(
                        url.as_str(),
                        &Request {
                            method: Method::Get,
                            bearer: Some(self.tokens.bearer(now()?)?),
                            content_type: None,
                            body: &[],
                            prefer_text: false,
                        },
                    )
                    .map_err(Error::from)?;
                if response.status != 200 {
                    return Err(status_error(&mut self.tokens, response.status));
                }
                *item =
                    crate::summary(self.provider, document(response.body(), self.json)?.root())?;
            }
        }
        Ok(())
    }
    pub fn read(&mut self, id: &str) -> Result<Message> {
        let mut message = Message::default();
        self.read_into(id, &mut message)?;
        Ok(message)
    }
    pub fn read_into(&mut self, id: &str, message: &mut Message) -> Result<()> {
        let result = self.fetch_message(id, message);
        if result.is_err() {
            message.text.clear();
            message.summary = crate::Summary::default();
        }
        result
    }
    fn fetch_message(&mut self, id: &str, message: &mut Message) -> Result<()> {
        self.ensure()?;
        if id.is_empty() || id.len() > 192 {
            return Err(Error::Limit);
        }
        let mut url = Text::<1100>::default();
        api_url(self.provider, "messages/", &mut url)?;
        component(id, &mut url)?;
        if self.provider == Provider::Gmail {
            url.write_str("?format=full")?;
        } else {
            url.write_str("?$select=id,subject,from,bodyPreview,body")?;
        }
        let response = self
            .http
            .request(
                url.as_str(),
                &Request {
                    method: Method::Get,
                    bearer: Some(self.tokens.bearer(now()?)?),
                    content_type: None,
                    body: &[],
                    prefer_text: self.provider == Provider::Outlook,
                },
            )
            .map_err(Error::from)?;
        if response.status != 200 {
            return Err(status_error(&mut self.tokens, response.status));
        }
        crate::message_into(
            self.provider,
            document(response.body(), self.json)?.root(),
            message,
        )
    }
    pub fn send(&mut self, to: &str, subject: &str, body: &str) -> Result<SendResult> {
        self.ensure()?;
        self.scratch.clear();
        crate::send_body(self.provider, to, subject, body, self.scratch)?;
        let mut url = Text::<1100>::default();
        api_url(
            self.provider,
            if self.provider == Provider::Gmail {
                "messages/send"
            } else {
                "sendMail"
            },
            &mut url,
        )?;
        let response = self
            .http
            .request(
                url.as_str(),
                &Request {
                    method: Method::Post,
                    bearer: Some(self.tokens.bearer(now()?)?),
                    content_type: Some("application/json"),
                    body: self.scratch.as_str().as_bytes(),
                    prefer_text: false,
                },
            )
            .map_err(Error::from);
        self.scratch.clear();
        let response = response?;
        let expected = if self.provider == Provider::Gmail {
            200
        } else {
            202
        };
        if response.status != expected {
            return Err(status_error(&mut self.tokens, response.status));
        }
        if self.provider == Provider::Gmail {
            let id: Text<192> =
                crate::string(field(document(response.body(), self.json)?.root(), "id")?)?;
            if id.as_str().is_empty() {
                return Err(Error::Json);
            }
        }
        Ok(SendResult::Accepted)
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        self.disconnect();
    }
}
