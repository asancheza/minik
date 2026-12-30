//! Photo Booth's bounded local-only frame contract. No camera or network autostart.
pub const WIDTH: usize = 320;
pub const HEIGHT: usize = 240;
pub const JPEG_LIMIT: usize = 192 * 1024;
pub const HEADER_LIMIT: usize = 2048;
pub const FRESH_MS: u64 = 2000;
pub const POLL_MS: u64 = 500;

#[cfg(target_os = "none")]
pub mod native;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Endpoint,
    Token,
    Protocol,
    Capacity,
    Unauthorized,
    Trust,
    NoCamera,
    Stale,
    Cancelled,
    System(i64),
    Save { code: i64, committed: bool },
}
impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Endpoint => f.write_str("Use private/loopback IPv4:port; local forwarding required"),
            Self::Token => f.write_str("Pairing requires the companion's current 64 hex characters"),
            Self::Protocol => f.write_str("Invalid camera response; stopped"),
            Self::Capacity => f.write_str("Camera frame exceeds the bounded JPEG/raster capacity"),
            Self::Unauthorized => f.write_str("Pairing rejected; enter token shown after companion Start"),
            Self::Trust => f.write_str("TLS verification/handshake failed; check camera-ca.der, minik-camera.local certificate and UTC clock"),
            Self::NoCamera => f.write_str("Companion has no fresh frame; check camera/permission/Start"),
            Self::Stale => f.write_str("Old/repeated frame or slow connection; capture unavailable"),
            Self::Cancelled => f.write_str("Stopped; pending preview discarded"),
            Self::System(code) => write!(f, "Device/network error {code}; retry explicitly"),
            Self::Save { code, committed } => write!(
                f, "Save error {code}; {}",
                if *committed {
                    "photo visible but durability unconfirmed; inspect folder before retry"
                } else {
                    "no photo committed; inspect storage/capacity before retry"
                }
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub ip: [u8; 4],
    pub port: u16,
}
impl Endpoint {
    pub fn parse(value: &str) -> Result<Self, Error> {
        let (host, port) = value.split_once(':').ok_or(Error::Endpoint)?;
        let mut ip = [0; 4];
        let mut parts = host.split('.');
        for byte in &mut ip {
            let part = parts.next().ok_or(Error::Endpoint)?;
            if part.is_empty()
                || part.len() > 3
                || !part.bytes().all(|b| b.is_ascii_digit())
                || part.len() > 1 && part.starts_with('0')
            {
                return Err(Error::Endpoint);
            }
            *byte = part.parse().map_err(|_| Error::Endpoint)?;
        }
        if parts.next().is_some()
            || !(ip[0] == 127
                || ip[0] == 10
                || ip[0] == 172 && (16..=31).contains(&ip[1])
                || ip[0] == 192 && ip[1] == 168)
            || port.is_empty()
            || !port.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(Error::Endpoint);
        }
        let port = port.parse().map_err(|_| Error::Endpoint)?;
        if port == 0 {
            return Err(Error::Endpoint);
        }
        Ok(Self { ip, port })
    }
}
pub fn token_valid(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Debug, PartialEq, Eq)]
pub struct Header {
    pub length: usize,
    pub sequence: u64,
    pub age_ms: u64,
}
fn number(value: &str) -> Result<u64, Error> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Error::Protocol);
    }
    value.parse().map_err(|_| Error::Protocol)
}
pub fn parse_header(bytes: &[u8]) -> Result<Header, Error> {
    if bytes.len() > HEADER_LIMIT {
        return Err(Error::Capacity);
    }
    let text = core::str::from_utf8(bytes).map_err(|_| Error::Protocol)?;
    if !text.ends_with("\r\n\r\n") {
        return Err(Error::Protocol);
    }
    let mut lines = text[..text.len() - 4].split("\r\n");
    match lines.next() {
        Some("HTTP/1.1 200 OK") => (),
        Some("HTTP/1.1 401 Unauthorized") => return Err(Error::Unauthorized),
        Some("HTTP/1.1 503 Service Unavailable") => return Err(Error::NoCamera),
        _ => return Err(Error::Protocol),
    }
    let (mut length, mut sequence, mut age, mut jpeg) = (None, None, None, false);
    for line in lines {
        let (key, value) = line.split_once(": ").ok_or(Error::Protocol)?;
        if key.eq_ignore_ascii_case("content-length") && length.is_none() {
            length = Some(usize::try_from(number(value)?).map_err(|_| Error::Capacity)?);
        } else if key.eq_ignore_ascii_case("x-minik-frame") && sequence.is_none() {
            sequence = Some(number(value)?);
        } else if key.eq_ignore_ascii_case("x-minik-age-ms") && age.is_none() {
            age = Some(number(value)?);
        } else if key.eq_ignore_ascii_case("content-type") && !jpeg && value == "image/jpeg" {
            jpeg = true;
        } else if !((key.eq_ignore_ascii_case("connection") && value == "close")
            || (key.eq_ignore_ascii_case("cache-control") && value == "no-store"))
        {
            return Err(Error::Protocol);
        }
    }
    let result = Header {
        length: length.ok_or(Error::Protocol)?,
        sequence: sequence.ok_or(Error::Protocol)?,
        age_ms: age.ok_or(Error::Protocol)?,
    };
    if !jpeg || result.sequence == 0 {
        return Err(Error::Protocol);
    }
    if result.length < 4 || result.length > JPEG_LIMIT {
        return Err(Error::Capacity);
    }
    if result.age_ms >= FRESH_MS {
        return Err(Error::Stale);
    }
    Ok(result)
}

/// Sequence is scoped to an explicit pairing/Start, never accepted across Stop.
#[derive(Clone, Default)]
pub struct Freshness {
    last: u64,
    received: Option<u64>,
    age_at_receipt: u64,
}
impl Freshness {
    pub fn accept(&mut self, header: &Header, sent: u64, now: u64) -> Result<(), Error> {
        let elapsed = now.checked_sub(sent).ok_or(Error::Stale)?;
        let age = elapsed.checked_add(header.age_ms).ok_or(Error::Stale)?;
        if header.sequence <= self.last || age >= FRESH_MS {
            return Err(Error::Stale);
        }
        self.last = header.sequence;
        self.received = Some(now);
        self.age_at_receipt = age;
        Ok(())
    }
    pub fn available(&self, now: u64) -> bool {
        self.received
            .and_then(|t| now.checked_sub(t))
            .and_then(|elapsed| elapsed.checked_add(self.age_at_receipt))
            .is_some_and(|age| age < FRESH_MS)
    }
    pub fn deadline(&self) -> Option<u64> {
        self.received?
            .checked_add(FRESH_MS.checked_sub(self.age_at_receipt)?)
    }
}

pub trait Store {
    fn save_new(&mut self, path: &str, jpeg: &[u8]) -> Result<(), Error>;
}
pub fn persist(
    store: &mut impl Store,
    path: &str,
    jpeg: &[u8],
    freshness: &Freshness,
    now: u64,
) -> Result<(), Error> {
    if !freshness.available(now) {
        return Err(Error::Stale);
    }
    if jpeg.len() > JPEG_LIMIT {
        return Err(Error::Capacity);
    }
    if !jpeg.starts_with(b"\xff\xd8") || !jpeg.ends_with(b"\xff\xd9") {
        return Err(Error::Protocol);
    }
    store.save_new(path, jpeg)
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::{format, string::String, vec::Vec};
    fn header() -> Vec<u8> {
        b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nContent-Type: image/jpeg\r\nX-Minik-Frame: 3\r\nX-Minik-Age-Ms: 20\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n".to_vec()
    }
    #[test]
    fn endpoints_and_pairing_are_explicit_and_local_only() {
        for valid in [
            "127.0.0.1:9841",
            "10.0.2.2:9841",
            "172.16.0.1:1",
            "192.168.64.1:65535",
        ] {
            assert!(Endpoint::parse(valid).is_ok(), "{valid}");
        }
        for bad in [
            "0.0.0.0:9841",
            "8.8.8.8:80",
            "example.com:1",
            "127.1:1",
            "127.0.0.1:0",
            "127.00.0.1:80",
            "172.32.0.1:80",
            "127.0.0.1:80/a",
            "127.0.0.1:65536",
            "127.0.0.1:+1",
            "127.0.0.1:1\r\nx",
        ] {
            assert_eq!(Endpoint::parse(bad), Err(Error::Endpoint), "{bad}");
        }
        assert!(token_valid(&"a".repeat(64)));
        assert!(!token_valid(&"a".repeat(63)));
        assert!(!token_valid(&format!("{}\r\n", "a".repeat(62))));
    }
    #[test]
    fn bounded_http_rejects_smuggling_redirects_duplicates_and_stale_frames() {
        assert_eq!(parse_header(&header()).unwrap().sequence, 3);
        let h = String::from_utf8(header()).unwrap();
        for (from, to, error) in [
            (
                "Content-Length: 4",
                "Content-Length: 196609",
                Error::Capacity,
            ),
            (
                "Content-Length: 4",
                "Content-Length: 4\r\nContent-Length: 4",
                Error::Protocol,
            ),
            (
                "Content-Length: 4",
                "Transfer-Encoding: chunked",
                Error::Protocol,
            ),
            ("Content-Length: 4", "Content-Length: +4", Error::Protocol),
            ("image/jpeg", "image/png", Error::Protocol),
            ("Age-Ms: 20", "Age-Ms: 2000", Error::Stale),
            ("Frame: 3", "Frame: 0", Error::Protocol),
            ("200 OK", "302 Found", Error::Protocol),
        ] {
            assert_eq!(parse_header(h.replace(from, to).as_bytes()), Err(error));
        }
        assert_eq!(
            parse_header(&[b'x'; HEADER_LIMIT + 1]),
            Err(Error::Capacity)
        );
        assert_eq!(
            parse_header(b"HTTP/1.1 401 Unauthorized\r\n\r\n"),
            Err(Error::Unauthorized)
        );
        assert_eq!(
            parse_header(b"HTTP/1.1 503 Service Unavailable\r\n\r\n"),
            Err(Error::NoCamera)
        );
    }
    #[test]
    fn repeated_slow_expired_or_stopped_preview_cannot_be_captured() {
        let h = parse_header(&header()).unwrap();
        let mut fresh = Freshness::default();
        assert!(!fresh.available(0));
        fresh.accept(&h, 100, 200).unwrap();
        assert_eq!(fresh.deadline(), Some(2080));
        assert!(fresh.available(2079));
        assert!(!fresh.available(2080));
        assert_eq!(fresh.accept(&h, 200, 201), Err(Error::Stale));
        assert_eq!(Freshness::default().accept(&h, 0, 1980), Err(Error::Stale));
        assert_eq!(Freshness::default().accept(&h, 20, 10), Err(Error::Stale));
        // Stop/cancellation discards the pairing's freshness state.
        fresh = Freshness::default();
        assert!(!fresh.available(201));
        assert_eq!(fresh.deadline(), None);
    }
    #[test]
    fn event_deadline_includes_server_age_and_the_whole_request() {
        let mut fresh = Freshness::default();
        let header = Header { length: 4, sequence: 1, age_ms: 1990 };
        fresh.accept(&header, 2000, 2005).unwrap();
        assert_eq!(fresh.deadline(), Some(2010));
        assert!(fresh.available(2009));
        assert!(!fresh.available(2010));
        let header = Header { age_ms: 0, ..header };
        let mut near_wrap = Freshness::default();
        near_wrap.accept(&header, u64::MAX - 1, u64::MAX - 1).unwrap();
        assert_eq!(near_wrap.deadline(), None);
    }
    struct FakeStore {
        saved: bool,
        failure: Option<Error>,
    }
    impl Store for FakeStore {
        fn save_new(&mut self, _: &str, _: &[u8]) -> Result<(), Error> {
            if let Some(e) = self.failure {
                return Err(e);
            }
            if self.saved {
                return Err(Error::Save {
                    code: -6,
                    committed: false,
                });
            }
            self.saved = true;
            Ok(())
        }
    }
    #[test]
    fn persistence_propagates_collision_capacity_and_durability_errors() {
        let mut fresh = Freshness::default();
        fresh
            .accept(&parse_header(&header()).unwrap(), 10, 10)
            .unwrap();
        let mut store = FakeStore {
            saved: false,
            failure: None,
        };
        let jpeg = b"\xff\xd8\xff\xd9";
        assert_eq!(persist(&mut store, "/photo.jpg", jpeg, &fresh, 20), Ok(()));
        assert!(matches!(
            persist(&mut store, "/photo.jpg", jpeg, &fresh, 20),
            Err(Error::Save {
                committed: false,
                ..
            })
        ));
        for committed in [false, true] {
            let e = Error::Save {
                code: -9,
                committed,
            };
            store.failure = Some(e);
            assert_eq!(persist(&mut store, "/photo.jpg", jpeg, &fresh, 20), Err(e));
        }
        assert_eq!(
            persist(&mut store, "/photo.jpg", jpeg, &fresh, 2010),
            Err(Error::Stale)
        );
        assert_eq!(
            persist(&mut store, "/photo.jpg", b"fixture", &fresh, 20),
            Err(Error::Protocol)
        );
    }
}
