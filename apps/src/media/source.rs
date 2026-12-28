//! Shared source classification, not a network or YouTube resolver.
use core::fmt;

pub const URL_LIMIT: usize = 1100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    TrustedFile,
    Https,
    YouTube,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Limit,
    InvalidUrl,
    UnsupportedScheme,
    InvalidYouTube,
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Limit => "source exceeds the 1100-byte limit",
            Self::InvalidUrl => "invalid media URL",
            Self::UnsupportedScheme => "media URLs require HTTPS",
            Self::InvalidYouTube => "unsupported YouTube URL or invalid video ID",
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MediaSource<'a> {
    value: &'a str,
    kind: Kind,
    video_id: Option<&'a str>,
}

impl<'a> MediaSource<'a> {
    /// Only call after a trusted local file-open decision, never remote HTML.
    pub fn trusted_file(value: &'a str) -> Result<Self, Error> {
        bounded(value)?;
        if !value.starts_with('/') || value.starts_with("//") {
            return Err(Error::InvalidUrl);
        }
        Ok(Self {
            value,
            kind: Kind::TrustedFile,
            video_id: None,
        })
    }

    pub fn from_url(value: &'a str) -> Result<Self, Error> {
        bounded(value)?;
        if value.contains(' ') {
            return Err(Error::InvalidUrl);
        }
        if !value
            .get(..8)
            .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
        {
            return Err(Error::UnsupportedScheme);
        }
        let rest = value[8..].split('#').next().ok_or(Error::InvalidUrl)?;
        let end = rest.find(['/', '?']).unwrap_or(rest.len());
        let authority = &rest[..end];
        let (host, port) = match authority.split_once(':') {
            Some((host, port)) => {
                if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(Error::InvalidUrl);
                }
                (host, port.parse::<u16>().map_err(|_| Error::InvalidUrl)?)
            }
            None => (authority, 443),
        };
        if host.is_empty()
            || host.len() > 253
            || port == 0
            || !host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
        {
            return Err(Error::InvalidUrl);
        }
        let youtube = [
            "youtube.com",
            "www.youtube.com",
            "m.youtube.com",
            "music.youtube.com",
            "youtube-nocookie.com",
            "www.youtube-nocookie.com",
        ]
        .iter()
        .any(|name| host.eq_ignore_ascii_case(name));
        let short =
            host.eq_ignore_ascii_case("youtu.be") || host.eq_ignore_ascii_case("www.youtu.be");
        let mut source = Self {
            value,
            kind: Kind::Https,
            video_id: None,
        };
        if !youtube && !short {
            return Ok(source);
        }
        if port != 443 {
            return Err(Error::InvalidYouTube);
        }
        let target = &rest[end..];
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let id = if short {
            path.strip_prefix('/').ok_or(Error::InvalidYouTube)?
        } else if path == "/watch" {
            let mut ids = query.split('&').filter_map(|pair| pair.strip_prefix("v="));
            let id = ids.next().ok_or(Error::InvalidYouTube)?;
            if ids.next().is_some() {
                return Err(Error::InvalidYouTube);
            }
            id
        } else {
            path.strip_prefix("/shorts/")
                .or_else(|| path.strip_prefix("/embed/"))
                .or_else(|| path.strip_prefix("/live/"))
                .ok_or(Error::InvalidYouTube)?
        };
        if id.len() != 11
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return Err(Error::InvalidYouTube);
        }
        source.kind = Kind::YouTube;
        source.video_id = Some(id);
        Ok(source)
    }

    pub fn kind(self) -> Kind {
        self.kind
    }
    pub fn value(self) -> &'a str {
        self.value
    }
    pub fn video_id(self) -> Option<&'a str> {
        self.video_id
    }
}

fn bounded(value: &str) -> Result<(), Error> {
    if value.len() > URL_LIMIT {
        return Err(Error::Limit);
    }
    if value.is_empty() || value.bytes().any(|b| !(32..=126).contains(&b)) || value.contains('\\') {
        return Err(Error::InvalidUrl);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn official_youtube_forms_share_one_classification() {
        for value in [
            "https://www.youtube.com/watch?v=S9HdPi9Ikhk",
            "https://youtube.com/watch?t=3&v=S9HdPi9Ikhk&feature=shared",
            "https://m.youtube.com/watch?v=S9HdPi9Ikhk#t=4",
            "https://youtu.be/S9HdPi9Ikhk?si=public",
            "https://www.youtube.com/shorts/S9HdPi9Ikhk",
            "https://www.youtube-nocookie.com/embed/S9HdPi9Ikhk",
            "HTTPS://WWW.YOUTUBE.COM:443/live/S9HdPi9Ikhk",
        ] {
            let source = MediaSource::from_url(value).unwrap();
            assert_eq!(source.kind(), Kind::YouTube);
            assert_eq!(source.video_id(), Some("S9HdPi9Ikhk"));
        }
    }
    #[test]
    fn youtube_errors_do_not_become_direct_media() {
        for value in [
            "https://youtube.com/",
            "https://youtube.com/watch",
            "https://youtube.com/watch?v=short",
            "https://youtube.com/watch?v=S9HdPi9Ikhk&v=S9HdPi9Ikhk",
            "https://youtu.be/S9HdPi9Ikhk/extra",
            "https://youtube.com:444/watch?v=S9HdPi9Ikhk",
        ] {
            assert_eq!(
                MediaSource::from_url(value).unwrap_err(),
                Error::InvalidYouTube
            );
        }
    }
    #[test]
    fn direct_sources_and_authorization_boundaries() {
        for value in [
            "https://media.example/video.mpg",
            "https://localhost:8443/a?b=c",
            "https://youtube.com.example/video.mpg",
            "https://notyoutube.com/a",
        ] {
            assert_eq!(MediaSource::from_url(value).unwrap().kind(), Kind::Https);
        }
        for value in [
            "/data/video.mpg",
            "file:///data/video.mpg",
            "http://host/a",
            "javascript:alert(1)",
            "//host/a",
            "https://youtube.com@evil.example/a",
            "https://evil.example\\@youtube.com/watch?v=S9HdPi9Ikhk",
            "https://x/\r\nbad",
            "https://:443/a",
            "https://x:0/a",
            "https://x:65536/a",
            "https://youtube.com:+443/watch?v=S9HdPi9Ikhk",
            "https://media.example/a b.mpg",
        ] {
            assert!(MediaSource::from_url(value).is_err(), "{value:?}");
        }
        assert_eq!(
            MediaSource::trusted_file("/data/video.mpg").unwrap().kind(),
            Kind::TrustedFile
        );
        assert!(MediaSource::trusted_file("https://host/a").is_err());
        assert!(MediaSource::trusted_file("/data/my video.mpg").is_ok());
        assert!(MediaSource::from_url(&"a".repeat(URL_LIMIT + 1)).is_err());
    }
}
