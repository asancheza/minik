//! Host-only transport fixtures around the actual HTTP parser/streaming implementation.
#![allow(dead_code)]
use std::cell::Cell;
use std::sync::{Mutex, OnceLock};

#[path = "../user/src/buffer.rs"]
pub mod buffer;
#[path = "../user/src/http.rs"]
pub mod http;

pub const TCP: u64 = 1;
pub const PAGE_SIZE: usize = 4096;
pub fn error_message(_: i64) -> &'static str {
    "fixture error"
}
pub fn allocate_pages(count: usize) -> Result<*mut u8, i64> {
    Ok(Box::leak(vec![0u8; count * PAGE_SIZE].into_boxed_slice()).as_mut_ptr())
}
pub struct SocketAddress;
impl SocketAddress {
    pub fn new(_: u32, _: u16) -> Self {
        Self
    }
}
pub mod dns {
    pub fn resolve(_: &str) -> Result<(u32, u64), i64> {
        Ok((0, 0))
    }
}
pub mod tls {
    pub struct Tls;
    impl Tls {
        pub fn open(_: u64, _: &str) -> Result<Self, crate::http::Error> {
            panic!("host fixture does not emulate TLS")
        }
        pub fn read(&mut self, _: &mut [u8]) -> Result<usize, crate::http::Error> {
            unreachable!()
        }
        pub fn send_all(&mut self, _: &[u8]) -> Result<(), crate::http::Error> {
            unreachable!()
        }
        pub fn close(&mut self) -> Result<(), crate::http::Error> {
            unreachable!()
        }
    }
}
static RESPONSES: OnceLock<Mutex<Vec<Vec<u8>>>> = OnceLock::new();
pub struct Socket {
    bytes: Vec<u8>,
    offset: Cell<usize>,
}
impl Socket {
    pub fn new(_: u64) -> Result<Self, i64> {
        let bytes = RESPONSES.get().unwrap().lock().unwrap().remove(0);
        Ok(Self {
            bytes,
            offset: Cell::new(0),
        })
    }
    pub fn connect(&self, _: SocketAddress, _: u64) -> Result<(), i64> {
        Ok(())
    }
    pub fn send_all(&self, _: &[u8], _: u64) -> Result<(), i64> {
        Ok(())
    }
    pub fn recv(&self, output: &mut [u8], _: u64) -> Result<usize, i64> {
        let start = self.offset.get();
        let count = output.len().min(self.bytes.len() - start);
        output[..count].copy_from_slice(&self.bytes[start..start + count]);
        self.offset.set(start + count);
        Ok(count)
    }
    pub fn close(self) -> Result<(), i64> {
        Ok(())
    }
    pub fn handle(&self) -> u64 {
        0
    }
}
fn responses(bytes: Vec<Vec<u8>>) {
    *RESPONSES
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap() = bytes;
}
fn fixed(data: &[u8]) -> Vec<u8> {
    let mut wire =
        format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", data.len()).into_bytes();
    wire.extend(data);
    wire
}

#[test]
fn streams_measured_size_in_bounded_blocks_and_preserves_buffered_limit() {
    let data: Vec<u8> = (0..704384).map(|n| (n % 251) as u8).collect();
    responses(vec![fixed(&data)]);
    let mut actual = Vec::new();
    assert_eq!(
        http::stream_get("http://fixture/jq", data.len(), |bytes| {
            assert!(bytes.len() <= 4096);
            actual.extend_from_slice(bytes);
            Ok(())
        })
        .unwrap(),
        data.len()
    );
    assert_eq!(actual, data);
    responses(vec![fixed(&data)]);
    assert!(matches!(
        http::get("http://fixture/jq"),
        Err(http::Error::Limit)
    ));
}

#[test]
fn chunked_and_close_delimited_streams_are_exact() {
    let data = vec![b'x'; 300000];
    let mut wire = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
    for chunk in data.chunks(3001) {
        wire.extend(format!("{:x};fixture=yes\r\n", chunk.len()).bytes());
        wire.extend(chunk);
        wire.extend(b"\r\n");
    }
    wire.extend(b"0\r\nX-Fixture: yes\r\n\r\n");
    for wire in [
        wire,
        [b"HTTP/1.0 200 OK\r\n\r\n".as_slice(), &data].concat(),
    ] {
        responses(vec![wire]);
        let mut actual = Vec::new();
        let count = http::stream_get("http://fixture/jq", data.len(), |bytes| {
            actual.extend_from_slice(bytes);
            Ok(())
        })
        .unwrap();
        assert_eq!(count, data.len());
        assert_eq!(actual, data);
    }
}

#[test]
fn rejects_status_oversize_truncation_trailers_and_sink_failure() {
    for wire in [
        b"HTTP/1.1 404 Missing\r\nContent-Length: 1\r\n\r\nx".to_vec(),
        b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\nabcdefghijk".to_vec(),
    ] {
        responses(vec![wire]);
        let mut writes = 0;
        assert!(http::stream_get("http://fixture/jq", 10, |_| {
            writes += 1;
            Ok(())
        })
        .is_err());
        assert_eq!(writes, 0);
    }
    for wire in [
        b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nshort".to_vec(),
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1\r\nx\r\n0\r\nContent-Length: 1\r\n\r\n".to_vec(),
    ] {
        responses(vec![wire]);
        assert!(matches!(http::stream_get("http://fixture/jq", 10, |_| Ok(())),
                         Err(http::Error::Response)));
    }
    responses(vec![fixed(&vec![0; 300000])]);
    assert!(matches!(
        http::stream_get("http://fixture/jq", 300000, |_| Err(http::Error::System(
            -84
        ))),
        Err(http::Error::System(-84))
    ));
}

#[test]
fn redirects_do_not_publish_intermediate_bodies() {
    responses(vec![
        b"HTTP/1.1 302 Found\r\nLocation: /final\r\nContent-Length: 4\r\n\r\njunk".to_vec(),
        fixed(b"verified"),
    ]);
    let mut actual = Vec::new();
    assert_eq!(
        http::stream_get("http://fixture/start", 8, |bytes| {
            actual.extend_from_slice(bytes);
            Ok(())
        })
        .unwrap(),
        8
    );
    assert_eq!(actual, b"verified");
}
