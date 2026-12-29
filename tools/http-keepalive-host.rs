//! Real loopback TCP fixtures for the production HTTP implementation; TLS is never faked.
#![allow(dead_code)]
use std::{
    cell::RefCell,
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

#[path = "../user/src/buffer.rs"]
mod buffer;
#[path = "../user/src/http.rs"]
mod http;

pub const TCP: u64 = 1;
pub const PAGE_SIZE: usize = 4096;
pub fn error_message(_: i64) -> &'static str {
    "HOST transport error"
}
pub fn allocate_pages(_: usize) -> Result<*mut u8, i64> {
    panic!("fixtures supply bounded buffers")
}
pub struct SocketAddress(SocketAddrV4);
impl SocketAddress {
    pub fn new(address: [u8; 4], port: u16) -> Self {
        Self(SocketAddrV4::new(Ipv4Addr::from(address), port))
    }
}
pub mod dns {
    pub fn resolve(host: &str) -> Result<([u8; 4], u32), i64> {
        assert!(matches!(host, "127.0.0.1" | "localhost"));
        Ok(([127, 0, 0, 1], 0))
    }
}
pub mod request {
    use std::cell::Cell;
    std::thread_local! {
        static CANCELLED: Cell<bool> = const { Cell::new(false) };
        static FAIL_STAGE: Cell<u8> = const { Cell::new(0) };
        static CANCEL_ON_BODY: Cell<bool> = const { Cell::new(false) };
    }
    pub fn check() -> Result<(), i64> {
        if CANCELLED.get() {
            Err(-23)
        } else {
            Ok(())
        }
    }
    pub fn stage(stage: u8, _: &str) -> Result<(), i64> {
        if FAIL_STAGE.get() == stage {
            CANCELLED.set(true);
        }
        check()
    }
    pub fn response(_: u16, _: Option<usize>) {}
    pub fn received(_: usize) {
        if CANCEL_ON_BODY.get() {
            cancel();
        }
    }
    pub fn cancel_after_body() {
        CANCEL_ON_BODY.set(true);
    }
    pub fn fail_at(stage: u8) {
        FAIL_STAGE.set(stage);
        CANCELLED.set(false);
        CANCEL_ON_BODY.set(false);
    }
    pub fn cancel() {
        CANCELLED.set(true);
    }
    pub fn reset() {
        FAIL_STAGE.set(0);
        CANCELLED.set(false);
        CANCEL_ON_BODY.set(false);
    }
}
pub mod tls {
    pub fn preallocate_workspace() -> Result<(), crate::http::Error> {
        panic!("no HOST TLS emulation")
    }
    pub fn with_idle_workspace<R>(
        _: usize,
        _: impl FnOnce(&mut [u8]) -> R,
    ) -> Result<Option<R>, crate::http::Error> {
        panic!("no HOST TLS emulation")
    }
    pub struct Tls;
    impl Tls {
        pub fn open(_: u64, _: &str, _: usize) -> Result<Self, crate::http::Error> {
            panic!("no HOST TLS emulation")
        }
        pub fn read(&mut self, _: &mut [u8]) -> Result<usize, crate::http::Error> {
            unreachable!()
        }
        pub fn send_all(&mut self, _: &[u8]) -> Result<(), crate::http::Error> {
            unreachable!()
        }
        pub fn send_next_request_head(&mut self, _: &[u8]) -> Result<(), crate::http::Error> {
            unreachable!()
        }
        pub fn close(&mut self) -> Result<(), crate::http::Error> {
            unreachable!()
        }
    }
}

std::thread_local! {
    static PARTIAL_SEND: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
pub struct Socket(RefCell<Option<TcpStream>>);
impl Socket {
    pub fn new(_: u64) -> Result<Self, i64> {
        Ok(Self(RefCell::new(None)))
    }
    pub fn handle(&self) -> u64 {
        panic!("TLS is not exercised by plaintext fixtures")
    }
    pub fn connect(&self, address: SocketAddress, _: u64) -> Result<(), i64> {
        request::check()?;
        let stream = TcpStream::connect_timeout(&address.0.into(), Duration::from_secs(2))
            .map_err(|_| -1)?;
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        *self.0.borrow_mut() = Some(stream);
        Ok(())
    }
    pub fn send_all(&self, bytes: &[u8], _: u64) -> Result<(), i64> {
        request::check()?;
        let mut transport = self.0.borrow_mut();
        let stream = transport.as_mut().unwrap();
        if PARTIAL_SEND.replace(false) {
            stream
                .write_all(&bytes[..bytes.len() / 2])
                .map_err(|_| -1)?;
            return Err(-84);
        }
        stream.write_all(bytes).map_err(|_| -1)
    }
    pub fn recv(&self, bytes: &mut [u8], _: u64) -> Result<usize, i64> {
        request::check()?;
        self.0
            .borrow_mut()
            .as_mut()
            .unwrap()
            .read(bytes)
            .map_err(|_| -1)
    }
    pub fn close(self) -> Result<(), i64> {
        Ok(())
    }
}

struct Server {
    port: u16,
    accepted: Arc<AtomicUsize>,
    active: Arc<AtomicUsize>,
    requests: Arc<Mutex<Vec<(usize, String)>>>,
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Server {
    fn new() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let accepted = Arc::new(AtomicUsize::new(0));
        let active = Arc::new(AtomicUsize::new(0));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (a, live, log, done) = (
            accepted.clone(),
            active.clone(),
            requests.clone(),
            stop.clone(),
        );
        let worker = thread::spawn(move || {
            let mut workers = Vec::new();
            while !done.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((socket, _)) => {
                        socket.set_nonblocking(false).unwrap();
                        let id = a.fetch_add(1, Ordering::AcqRel);
                        live.fetch_add(1, Ordering::AcqRel);
                        let (live, log, done) = (live.clone(), log.clone(), done.clone());
                        workers.push(thread::spawn(move || {
                            socket
                                .set_read_timeout(Some(Duration::from_millis(100)))
                                .unwrap();
                            socket
                                .set_write_timeout(Some(Duration::from_secs(2)))
                                .unwrap();
                            let mut reader = BufReader::new(socket);
                            while !done.load(Ordering::Acquire) {
                                let mut line = String::new();
                                match reader.read_line(&mut line) {
                                    Ok(0) => break,
                                    Ok(_) => {}
                                    Err(error)
                                        if matches!(
                                            error.kind(),
                                            std::io::ErrorKind::WouldBlock
                                                | std::io::ErrorKind::TimedOut
                                        ) =>
                                    {
                                        continue;
                                    }
                                    Err(_) => break,
                                }
                                if !line.ends_with("\r\n") {
                                    break;
                                }
                                let mut head = line;
                                loop {
                                    let mut line = String::new();
                                    match reader.read_line(&mut line) {
                                        Ok(0) | Err(_) => break,
                                        Ok(_) => {
                                            head.push_str(&line);
                                            if line == "\r\n" {
                                                break;
                                            }
                                        }
                                    }
                                }
                                if !head.ends_with("\r\n\r\n") {
                                    break;
                                }
                                let target = head.split(' ').nth(1).unwrap().to_string();
                                log.lock().unwrap().push((id, head));
                                let (wire, close) = response(&target);
                                if reader.get_mut().write_all(&wire).is_err() || close {
                                    break;
                                }
                            }
                            live.fetch_sub(1, Ordering::AcqRel);
                        }));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(1))
                    }
                    Err(error) => panic!("loopback accept: {error}"),
                }
            }
            for worker in workers {
                worker.join().unwrap();
            }
        });
        Self {
            port,
            accepted,
            active,
            requests,
            stop,
            worker: Some(worker),
        }
    }
    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }
    fn counts(&self) -> (usize, usize) {
        (
            self.accepted.load(Ordering::Acquire),
            self.requests.lock().unwrap().len(),
        )
    }
    fn closed(&self) {
        let end = Instant::now() + Duration::from_secs(2);
        while self.active.load(Ordering::Acquire) != 0 && Instant::now() < end {
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(self.active.load(Ordering::Acquire), 0, "transport leaked");
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.worker.take().unwrap().join().unwrap();
    }
}

fn response(path: &str) -> (Vec<u8>, bool) {
    if path == "/large" {
        let body = vec![b'x'; 400 * 1024];
        let mut wire =
            format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
        wire.extend(body);
        return (wire, false);
    }
    let fixed = "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello";
    let (wire, close) = match path {
        "/chunked" => ("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2;ok=yes\r\nhe\r\n3\r\nllo\r\n0\r\nX-Trace: yes\r\n\r\n", false),
        "/close" => ("HTTP/1.1 200 OK\r\nConnection: keep-alive, CLOSE\r\nContent-Length: 5\r\n\r\nhello", true),
        "/eof" => ("HTTP/1.1 200 OK\r\n\r\nhello", true),
        "/http10" => ("HTTP/1.0 200 OK\r\nContent-Length: 5\r\n\r\nhello", true),
        "/http10-keep" => ("HTTP/1.0 200 OK\r\nConnection: keep-alive\r\nContent-Length: 5\r\n\r\nhello", false),
        "/204" => ("HTTP/1.1 204 No Content\r\n\r\n", false),
        "/304" => ("HTTP/1.1 304 Not Modified\r\nContent-Length: 999\r\n\r\n", false),
        "/bad204" => ("HTTP/1.1 204 No Content\r\nContent-Length: 5\r\n\r\nhello", false),
        "/extra" => ("HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nhello", false),
        "/truncated" => ("HTTP/1.1 200 OK\r\nContent-Length: 8\r\n\r\nhello", true),
        "/ambiguous" => ("HTTP/1.1 200 OK\r\nContent-Length: 5\r\nTransfer-Encoding: chunked\r\n\r\n", false),
        "/trailer" => ("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\nContent-Length: 5\r\n\r\n", false),
        "/limit" => ("HTTP/1.1 200 OK\r\nContent-Length: 99999\r\n\r\n", false),
        "/bad-connection" => ("HTTP/1.1 200 OK\r\nConnection: keep-alive,,close\r\nContent-Length: 5\r\n\r\nhello", false),
        "/redirect" => ("HTTP/1.1 302 Found\r\nLocation: /fixed\r\nContent-Length: 5\r\n\r\nhello", false),
        "/informational" => ("HTTP/1.1 103 Early Hints\r\nLink: </fixed>\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello", false),
        "/stale" => (fixed, true),
        _ => (fixed, false),
    };
    (wire.as_bytes().to_vec(), close)
}

fn client(persistent: bool) -> http::Client {
    let headers = Box::leak(vec![0; http::HEADER_LIMIT].into_boxed_slice());
    let body = Box::leak(vec![0; 8192].into_boxed_slice());
    let mut client = http::Client::with_bounded_buffers(headers, body).unwrap();
    client.set_keep_alive(persistent);
    client
}

#[test]
fn persistent_fixed_chunked_informational_and_no_body_share_one_real_connection() {
    let server = Server::new();
    let mut client = client(true);
    for path in [
        "/fixed",
        "/chunked",
        "/informational",
        "/204",
        "/304",
        "/http10-keep",
        "/fixed",
    ] {
        let response = client.get(&server.url(path)).unwrap();
        assert_eq!(
            response.body(),
            if matches!(path, "/204" | "/304") {
                b""
            } else {
                b"hello".as_slice()
            }
        );
    }
    assert_eq!(server.counts(), (1, 7));
    let requests = server.requests.lock().unwrap();
    assert!(requests
        .iter()
        .all(|(id, head)| *id == 0 && head.contains("\r\nConnection: keep-alive\r\n")));
    drop(requests);
    client.close_idle_connections().unwrap();
    server.closed();
    println!("HOST keepalive: 7 requests / 1 TCP connection");
}

#[test]
fn default_clients_and_server_close_eof_http10_never_pool() {
    let server = Server::new();
    let mut ordinary = client(false);
    for _ in 0..3 {
        assert_eq!(
            ordinary.get(&server.url("/fixed")).unwrap().body(),
            b"hello"
        );
    }
    assert_eq!(server.counts(), (3, 3));
    assert!(server
        .requests
        .lock()
        .unwrap()
        .iter()
        .all(|(_, head)| head.contains("\r\nConnection: close\r\n")));
    let mut persistent = client(true);
    for path in ["/close", "/eof", "/http10"] {
        assert_eq!(persistent.get(&server.url(path)).unwrap().body(), b"hello");
    }
    assert_eq!(server.counts(), (6, 6));
    server.closed();
    println!("HOST compatibility: 6 requests / 6 TCP connections");
}

#[test]
fn origin_port_hostname_and_client_ownership_are_isolated() {
    let a = Server::new();
    let b = Server::new();
    let mut first = client(true);
    let mut second = client(true);
    first.get(&a.url("/fixed")).unwrap();
    first.get(&b.url("/fixed")).unwrap();
    a.closed();
    first
        .get(&format!("http://localhost:{}/fixed", b.port))
        .unwrap();
    second.get(&b.url("/fixed")).unwrap();
    assert_eq!(a.counts(), (1, 1));
    assert_eq!(b.counts(), (3, 3));
    drop(first);
    drop(second);
    b.closed();
}

#[test]
fn malformed_framing_body_limits_and_redirects_retire_the_transport() {
    let server = Server::new();
    let mut client = client(true);
    for path in [
        "/bad204",
        "/extra",
        "/truncated",
        "/ambiguous",
        "/trailer",
        "/limit",
        "/bad-connection",
    ] {
        assert!(client.get(&server.url(path)).is_err(), "{path}");
        server.closed();
    }
    assert_eq!(server.counts(), (7, 7));
    assert_eq!(
        client.get(&server.url("/redirect")).unwrap().body(),
        b"hello"
    );
    assert_eq!(server.counts(), (9, 9));
    client.close_idle_connections().unwrap();
    server.closed();
}

#[test]
fn cancelled_invalid_or_partial_requests_never_leave_idle_connections_or_replay() {
    let server = Server::new();
    let mut client = client(true);
    for stage in [1, 4, 5, 6] {
        client.get(&server.url("/fixed")).unwrap();
        request::fail_at(stage);
        assert!(matches!(
            client.get(&server.url("/fixed")),
            Err(http::Error::System(-23))
        ));
        request::reset();
        server.closed();
    }
    client.get(&server.url("/fixed")).unwrap();
    request::cancel_after_body();
    assert!(matches!(
        client.get(&server.url("/fixed")),
        Err(http::Error::System(-23))
    ));
    request::reset();
    server.closed();
    client.get(&server.url("/fixed")).unwrap();
    assert!(matches!(client.get("invalid"), Err(http::Error::Url)));
    server.closed();
    client.get(&server.url("/fixed")).unwrap();
    let before = server.counts();
    PARTIAL_SEND.set(true);
    assert!(matches!(
        client.get(&server.url("/fixed")),
        Err(http::Error::System(-84))
    ));
    server.closed();
    assert_eq!(
        server.counts(),
        before,
        "partial request must not be replayed"
    );
    client.get(&server.url("/fixed")).unwrap();
    client.set_keep_alive(false);
    server.closed();
}

#[test]
fn stale_connection_error_is_visible_and_is_not_silently_replayed() {
    let server = Server::new();
    let mut client = client(true);
    assert_eq!(client.get(&server.url("/stale")).unwrap().body(), b"hello");
    server.closed();
    assert!(client.get(&server.url("/fixed")).is_err());
    assert_eq!(server.counts(), (1, 1));
    assert_eq!(client.get(&server.url("/fixed")).unwrap().body(), b"hello");
    assert_eq!(server.counts(), (2, 2));
    client.close_idle_connections().unwrap();
    server.closed();
}

#[test]
fn response_release_keeps_body_valid_and_batch_cleanup_unblocks_another_client() {
    let server = Server::new();
    let mut browser = client(true);
    let mut image = browser.get(&server.url("/fixed")).unwrap();
    image.release_connection().unwrap();
    assert_eq!(image.body(), b"hello");
    server.closed();
    browser.get(&server.url("/chunked")).unwrap();
    browser.close_idle_connections().unwrap();
    server.closed();
    let mut weather = client(false);
    assert_eq!(weather.get(&server.url("/fixed")).unwrap().body(), b"hello");
    assert_eq!(server.counts(), (3, 3));
    server.closed();
}

#[test]
fn resource_streaming_preserves_referrer_buffers_and_invalidates_on_bad_admission() {
    let server = Server::new();
    let mut client = client(true);
    let source = server.url("/private?token=secret#fragment");
    let mut staging = [0; 32];
    let response = client
        .get_resource_into(&server.url("/chunked"), Some(&source), &mut staging)
        .unwrap();
    assert_eq!(response.body(), b"hello");
    assert_eq!(
        client
            .get_resource(&server.url("/fixed"), None)
            .unwrap()
            .body(),
        b"hello"
    );
    assert_eq!(server.counts(), (1, 2));
    {
        let requests = server.requests.lock().unwrap();
        assert!(requests[0].1.contains(&format!(
            "\r\nReferer: {}/\r\n",
            server.url("").trim_end_matches('/')
        )));
        assert!(!requests[0].1.contains("secret") && !requests[0].1.contains("private"));
        assert!(!requests[1].1.contains("Referer:"));
    }

    assert!(matches!(
        client.get_resource_into(&server.url("/fixed"), None, &mut []),
        Err(http::Error::Limit)
    ));
    server.closed();
    client.get(&server.url("/fixed")).unwrap();
    let api = http::Request {
        method: http::Method::Post,
        bearer: None,
        content_type: Some("text/plain"),
        body: b"do not replay",
        prefer_text: false,
    };
    assert!(matches!(
        client.request(&server.url("/fixed"), &api),
        Err(http::Error::Response)
    ));
    server.closed();
    assert_eq!(
        server.counts(),
        (2, 3),
        "rejected API request must not be sent or reused"
    );
}

#[test]
fn aggregate_payload_exceeds_one_mebibyte_without_changing_transaction_limits() {
    let server = Server::new();
    let mut client = client(true);
    let mut staging = vec![0; 400 * 1024];
    let mut total = 0;
    for transaction in 0..4 {
        let response = client
            .get_resource_into(&server.url("/large"), None, &mut staging)
            .unwrap_or_else(|error| {
                panic!(
                    "transaction {transaction}: {error:?}; counts={:?}",
                    server.counts()
                )
            });
        assert_eq!(response.body().len(), 400 * 1024);
        assert!(response.body().iter().all(|&byte| byte == b'x'));
        total += response.body().len();
    }
    assert!(total > http::STREAM_LIMIT);
    assert_eq!(server.counts(), (1, 4));
    assert!(matches!(
        client.get(&server.url("/large")),
        Err(http::Error::Limit)
    ));
    server.closed();
    assert_eq!(server.counts(), (1, 5));
    println!("HOST aggregate: {total} decoded bytes / 4 transactions / 1 TCP connection");
}
