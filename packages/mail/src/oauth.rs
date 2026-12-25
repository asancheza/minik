use crate::{component, encode64, field, string, Config, Error, Provider, Result, Text};
use core::fmt::Write;
use minik_json::Value;

pub const GOOGLE_SCOPES: &str =
    "https://www.googleapis.com/auth/gmail.readonly https://www.googleapis.com/auth/gmail.send";
pub const OUTLOOK_SCOPES: &str =
    "offline_access https://graph.microsoft.com/Mail.Read https://graph.microsoft.com/Mail.Send";

pub struct Tokens {
    access: Text<4096>,
    refresh: Text<4096>,
    expires_ms: u64,
}
impl Default for Tokens {
    fn default() -> Self {
        Self {
            access: Text::default(),
            refresh: Text::default(),
            expires_ms: 0,
        }
    }
}
impl Tokens {
    pub fn connected(&self, now_ms: u64) -> bool {
        !self.access.as_str().is_empty() && now_ms < self.expires_ms
    }
    pub fn bearer(&self, now_ms: u64) -> Result<&str> {
        if self.access.as_str().is_empty() {
            return Err(Error::NotConnected);
        }
        if now_ms >= self.expires_ms {
            return Err(Error::Expired);
        }
        Ok(self.access.as_str())
    }
    pub fn can_refresh(&self) -> bool {
        !self.refresh.as_str().is_empty()
    }
    pub fn clear(&mut self) {
        self.access.clear();
        self.refresh.clear();
        self.expires_ms = 0;
    }
    pub fn refresh_body(
        &self,
        config: &Config<'_>,
        provider: Provider,
        out: &mut impl Write,
    ) -> Result<()> {
        config.validate(provider)?;
        if !self.can_refresh() {
            return Err(Error::Expired);
        }
        out.write_str("grant_type=refresh_token&client_id=")?;
        component(config.client_id, out)?;
        out.write_str("&refresh_token=")?;
        component(self.refresh.as_str(), out)?;
        Ok(())
    }
    pub fn accept(
        &mut self,
        provider: Provider,
        value: Value<'_, '_>,
        now_ms: u64,
        refreshing: bool,
    ) -> Result<()> {
        let kind: Text<16> = string(field(value, "token_type")?)?;
        if !kind.as_str().eq_ignore_ascii_case("Bearer") {
            return Err(Error::Json);
        }
        let mut access: Text<4096> = string(field(value, "access_token")?)?;
        if access.as_str().is_empty()
            || !access
                .as_str()
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._~+/=".contains(&b))
        {
            access.clear();
            return Err(Error::Encoding);
        }
        let seconds = field(value, "expires_in")?.u64()?;
        if seconds == 0 || seconds > 86400 {
            access.clear();
            return Err(Error::Json);
        }
        if let Some(scope) = value.member("scope")? {
            let scopes: Text<2048> = string(scope)?;
            let has = |name| scopes.as_str().split_ascii_whitespace().any(|s| s == name);
            let permitted = match provider {
                Provider::Gmail => {
                    (has("https://www.googleapis.com/auth/gmail.readonly")
                        || has("https://www.googleapis.com/auth/gmail.modify")
                        || has("https://mail.google.com/"))
                        && (has("https://www.googleapis.com/auth/gmail.send")
                            || has("https://www.googleapis.com/auth/gmail.modify")
                            || has("https://mail.google.com/"))
                }
                Provider::Outlook => {
                    (has("Mail.Read") || has("https://graph.microsoft.com/Mail.Read"))
                        && (has("Mail.Send") || has("https://graph.microsoft.com/Mail.Send"))
                }
            };
            if !permitted {
                access.clear();
                return Err(Error::Denied);
            }
        }
        let mut refresh: Text<4096> = match value.member("refresh_token")? {
            Some(v) => string(v)?,
            None => Text::default(),
        };
        let expires = now_ms.checked_add(seconds * 1000).ok_or(Error::Limit)?;
        self.access.clear();
        core::mem::swap(&mut self.access, &mut access);
        if !refresh.as_str().is_empty() || !refreshing {
            self.refresh.clear();
            core::mem::swap(&mut self.refresh, &mut refresh);
        }
        self.expires_ms = expires;
        access.clear();
        refresh.clear();
        Ok(())
    }
}
impl Drop for Tokens {
    fn drop(&mut self) {
        self.clear();
    }
}

pub fn token_url(provider: Provider, config: &Config<'_>, out: &mut impl Write) -> Result<()> {
    config.validate(provider)?;
    match provider {
        Provider::Gmail => out.write_str("https://oauth2.googleapis.com/token")?,
        Provider::Outlook => write!(
            out,
            "https://login.microsoftonline.com/{}/oauth2/v2.0/token",
            config.tenant
        )?,
    }
    Ok(())
}
pub fn provider_error(root: Value<'_, '_>) -> Result<Error> {
    let error: Text<128> = string(field(root, "error")?)?;
    Ok(match error.as_str() {
        "authorization_pending" => Error::Pending,
        "slow_down" => Error::SlowDown,
        "authorization_declined"
        | "access_denied"
        | "invalid_grant"
        | "invalid_scope"
        | "unauthorized_client" => Error::Denied,
        "expired_token" => Error::Expired,
        _ => Error::Configuration,
    })
}

pub struct Device {
    pub user_code: Text<64>,
    pub verification_uri: Text<256>,
    secret: Text<1024>,
    expires_ms: u64,
    next_ms: u64,
    interval_ms: u64,
    active: bool,
}
impl Device {
    pub fn request(config: &Config<'_>, url: &mut impl Write, body: &mut impl Write) -> Result<()> {
        config.validate(Provider::Outlook)?;
        write!(
            url,
            "https://login.microsoftonline.com/{}/oauth2/v2.0/devicecode",
            config.tenant
        )?;
        body.write_str("client_id=")?;
        component(config.client_id, body)?;
        body.write_str("&scope=")?;
        component(OUTLOOK_SCOPES, body)?;
        Ok(())
    }
    pub fn parse(value: Value<'_, '_>, now_ms: u64) -> Result<Self> {
        let seconds = field(value, "expires_in")?.u64()?;
        let interval = match value.member("interval")? {
            Some(v) => v.u64()?,
            None => 5,
        };
        if seconds == 0 || seconds > 3600 || interval == 0 || interval > 60 {
            return Err(Error::Json);
        }
        let uri: Text<256> = string(field(value, "verification_uri")?)?;
        if !matches!(
            uri.as_str(),
            "https://microsoft.com/devicelogin"
                | "https://www.microsoft.com/devicelogin"
                | "https://login.microsoftonline.com/common/oauth2/deviceauth"
        ) {
            return Err(Error::Endpoint);
        }
        let secret: Text<1024> = string(field(value, "device_code")?)?;
        let user_code: Text<64> = string(field(value, "user_code")?)?;
        if secret.as_str().is_empty()
            || user_code.as_str().is_empty()
            || user_code.as_str().chars().any(char::is_control)
        {
            return Err(Error::Json);
        }
        Ok(Self {
            user_code,
            verification_uri: uri,
            secret,
            expires_ms: now_ms.checked_add(seconds * 1000).ok_or(Error::Limit)?,
            next_ms: now_ms.checked_add(interval * 1000).ok_or(Error::Limit)?,
            interval_ms: interval * 1000,
            active: true,
        })
    }
    pub fn poll_body(
        &mut self,
        config: &Config<'_>,
        now_ms: u64,
        out: &mut impl Write,
    ) -> Result<()> {
        config.validate(Provider::Outlook)?;
        if !self.active {
            return Err(Error::Cancelled);
        }
        if now_ms >= self.expires_ms {
            self.cancel();
            return Err(Error::Expired);
        }
        if now_ms < self.next_ms {
            return Err(Error::Pending);
        }
        self.next_ms = now_ms.checked_add(self.interval_ms).ok_or(Error::Limit)?;
        out.write_str(
            "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code&client_id=",
        )?;
        component(config.client_id, out)?;
        out.write_str("&device_code=")?;
        component(self.secret.as_str(), out)?;
        Ok(())
    }
    pub fn error(&mut self, error: Error, now_ms: u64) -> Result<()> {
        match error {
            Error::Pending => Err(error),
            Error::SlowDown => {
                self.interval_ms = self.interval_ms.checked_add(5000).ok_or(Error::Limit)?;
                self.next_ms = now_ms.checked_add(self.interval_ms).ok_or(Error::Limit)?;
                Err(error)
            }
            _ => {
                self.cancel();
                Err(error)
            }
        }
    }
    pub fn cancel(&mut self) {
        self.secret.clear();
        self.active = false;
    }
}
impl Drop for Device {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub struct Google {
    verifier: Text<43>,
    state: Text<43>,
    redirect: Text<96>,
    expires_ms: u64,
    active: bool,
}
impl Google {
    pub fn check(&mut self, now_ms: u64) -> Result<()> {
        if !self.active {
            return Err(Error::Cancelled);
        }
        if now_ms >= self.expires_ms {
            self.cancel();
            return Err(Error::Expired);
        }
        Ok(())
    }
    /// Entropy must be 64 fresh cryptographically random bytes. Challenge is
    /// SHA256 of the base64url encoding of entropy[..32], not of raw entropy.
    pub fn verifier(entropy: &[u8; 64]) -> Result<Text<43>> {
        let mut v = Text::default();
        encode64(&entropy[..32], &mut v)?;
        Ok(v)
    }
    pub fn begin(
        config: &Config<'_>,
        entropy: &[u8; 64],
        challenge: &[u8; 32],
        port: u16,
        now_ms: u64,
        url: &mut impl Write,
    ) -> Result<Self> {
        config.validate(Provider::Gmail)?;
        if port == 0 {
            return Err(Error::Configuration);
        }
        let verifier = Self::verifier(entropy)?;
        let mut state = Text::default();
        encode64(&entropy[32..], &mut state)?;
        let mut redirect = Text::default();
        write!(redirect, "http://127.0.0.1:{port}/oauth2/callback")?;
        url.write_str(
            "https://accounts.google.com/o/oauth2/v2/auth?response_type=code&client_id=",
        )?;
        component(config.client_id, url)?;
        url.write_str("&redirect_uri=")?;
        component(redirect.as_str(), url)?;
        url.write_str("&scope=")?;
        component(GOOGLE_SCOPES, url)?;
        url.write_str("&state=")?;
        component(state.as_str(), url)?;
        url.write_str("&code_challenge_method=S256&code_challenge=")?;
        encode64(challenge, url)?;
        url.write_str("&access_type=offline&prompt=consent")?;
        Ok(Self {
            verifier,
            state,
            redirect,
            expires_ms: now_ms.checked_add(600000).ok_or(Error::Limit)?,
            active: true,
        })
    }
    /// Only the loopback listener's request target may be supplied here. Never
    /// navigate this callback through the normal browser/history.
    pub fn callback_body(
        &mut self,
        config: &Config<'_>,
        target: &str,
        now_ms: u64,
        out: &mut impl Write,
    ) -> Result<()> {
        config.validate(Provider::Gmail)?;
        self.check(now_ms)?;
        let query = target
            .strip_prefix("/oauth2/callback?")
            .ok_or(Error::State)?;
        let mut state = Text::<128>::default();
        let mut code = Text::<2048>::default();
        let mut error = Text::<128>::default();
        let mut seen = [false; 3];
        for part in query.split('&') {
            let (key, value) = part.split_once('=').ok_or(Error::State)?;
            match key {
                "state" => {
                    if seen[0] {
                        return Err(Error::State);
                    }
                    seen[0] = true;
                    decode_component(value, &mut state)?;
                }
                "code" => {
                    if seen[1] {
                        return Err(Error::State);
                    }
                    seen[1] = true;
                    decode_component(value, &mut code)?;
                }
                "error" => {
                    if seen[2] {
                        return Err(Error::State);
                    }
                    seen[2] = true;
                    decode_component(value, &mut error)?;
                }
                _ => {}
            }
        }
        if state.as_str() != self.state.as_str() {
            code.clear();
            return Err(Error::State);
        }
        if seen[2] {
            self.cancel();
            code.clear();
            return Err(Error::Denied);
        }
        if code.as_str().is_empty() {
            return Err(Error::State);
        }
        out.write_str("grant_type=authorization_code&client_id=")?;
        component(config.client_id, out)?;
        out.write_str("&redirect_uri=")?;
        component(self.redirect.as_str(), out)?;
        out.write_str("&code=")?;
        component(code.as_str(), out)?;
        out.write_str("&code_verifier=")?;
        component(self.verifier.as_str(), out)?;
        code.clear();
        self.cancel();
        Ok(())
    }
    pub fn cancel(&mut self) {
        self.verifier.clear();
        self.state.clear();
        self.active = false;
    }
}
impl Drop for Google {
    fn drop(&mut self) {
        self.cancel();
    }
}
fn decode_component(value: &str, out: &mut impl Write) -> Result<()> {
    let mut chars = value.bytes();
    while let Some(b) = chars.next() {
        let b = match b {
            b'%' => {
                let a = chars.next().ok_or(Error::Encoding)?;
                let b = chars.next().ok_or(Error::Encoding)?;
                ((a as char).to_digit(16).ok_or(Error::Encoding)? * 16
                    + (b as char).to_digit(16).ok_or(Error::Encoding)?) as u8
            }
            b'+' => b' ',
            b => b,
        };
        if !(0x20..=0x7e).contains(&b) {
            return Err(Error::Encoding);
        }
        out.write_char(b as char)?;
    }
    Ok(())
}
