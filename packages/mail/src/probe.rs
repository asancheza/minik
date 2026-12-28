#![no_std]
#![no_main]

use core::fmt::Write;
use minik_mail::{native::Client, Config, Error, FolderPage, Message, MessagePage, Provider, Text};
use minik_user as os;
os::entry!(main);

fn checked<T>(result: minik_mail::Result<T>, operation: &str) -> T {
    match result {
        Ok(v) => v,
        Err(error) => {
            os::eprintln!("mailprobe: {}: {}", operation, error);
            os::exit(1)
        }
    }
}
fn pages() -> u64 {
    for index in 0..64 {
        if let Some(info) = os::require(os::runtime::process_info(index), "mailprobe: syscall193") {
            if info.name.starts_with(b"mailprobe") {
                return info.owned_frames;
            }
        }
    }
    os::fail("mailprobe: process accounting", os::INVALID)
}
fn main() -> i32 {
    let mut args = [0; os::MAX_ARGS];
    let input = os::require(os::args(&mut args), "mailprobe: args");
    let mode = input.split_whitespace().nth(1).unwrap_or("outlook");
    if mode == "http" {
        return http_checks();
    }
    let provider = if mode == "gmail" {
        Provider::Gmail
    } else {
        Provider::Outlook
    };
    let host_port = input
        .split_whitespace()
        .nth(2)
        .and_then(|v| v.parse().ok())
        .unwrap_or(4321);
    run(provider, host_port)
}
#[inline(never)]
fn create(provider: Provider) -> *mut Client {
    let pages = core::mem::size_of::<Client>().div_ceil(os::PAGE_SIZE);
    let pointer = os::require(
        os::memory::reserve(pages, os::VM_READ | os::VM_WRITE),
        "client workspace",
    ) as *mut Client;
    unsafe {
        pointer.write(checked(
            Client::new(
                provider,
                &Config {
                    client_id: "minik-disposable-fixture-client",
                    tenant: "common",
                },
            ),
            "new",
        ));
    }
    pointer
}
#[inline(never)]
fn run(provider: Provider, host_port: u16) -> i32 {
    let before = pages();
    let pointer = create(provider);
    let client = unsafe { &mut *pointer };
    authenticate(client, host_port);
    let folder = check_folders(client);
    let (id, next) = check_first_page(client, folder.as_str());
    check_next_page(client, folder.as_str(), next.as_str());
    check_message(client, id.as_str());
    checked(client.refresh(), "refresh");
    checked(
        client.send(
            "recipient@example.test",
            "Native fixture",
            "Fixture body.\n",
        ),
        "send",
    );
    os::println!(
        "mailprobe: list read pagination refresh send accepted; own pages={} baseline={}",
        pages(),
        before
    );
    check_unauthorized(client);
    client.disconnect();
    assert!(!checked(client.connected(), "disconnected"));
    unsafe {
        pointer.drop_in_place();
    }
    os::require(
        os::memory::unmap(
            pointer as u64,
            core::mem::size_of::<Client>().div_ceil(os::PAGE_SIZE),
        ),
        "client cleanup",
    );
    assert_eq!(pages(), before);
    os::println!("mailprobe: credentials cleared; request pages released; private fixtures only");
    0
}
#[inline(never)]
fn authenticate(client: &mut Client, host_port: u16) {
    let provider = client.provider();
    if provider == Provider::Outlook {
        checked(client.begin_outlook(), "device begin");
        assert_eq!(client.device().unwrap().user_code.as_str(), "TEST-CODE");
        loop {
            match client.poll_outlook() {
                Ok(()) => break,
                Err(Error::Pending | Error::SlowDown) => {
                    os::require(os::thread::sleep_ms(100), "poll wait")
                }
                Err(e) => {
                    checked::<()>(Err(e), "device poll");
                }
            }
        }
        os::println!("mailprobe: native device consent fixture completed");
    } else {
        let mut url = Text::<2048>::default();
        assert_eq!(
            client.begin_google(&mut url),
            Err(Error::LoopbackUnavailable)
        );
        checked(
            client.begin_google_forwarded(8088, host_port, &mut url),
            "PKCE forwarded begin",
        );
        let pointer = workspace::<Text<2048>>();
        unsafe {
            pointer.write(url);
        }
        let worker = os::require(
            os::thread::Thread::spawn(notify_browser, pointer as usize),
            "private callback trigger",
        );
        assert_eq!(os::require(worker.join(), "callback trigger join"), 0);
        loop {
            match client.receive_google_callback() {
                Ok(()) => break,
                Err(Error::Pending) => os::require(os::thread::sleep_ms(10), "callback wait"),
                Err(error) => {
                    checked::<()>(Err(error), "native callback");
                }
            }
        }
        release(pointer);
        checked(client.finish_google_callback(), "PKCE token exchange");
        os::println!("mailprobe: native PKCE host-loopback forwarded callback fixture completed");
    }
    assert!(checked(client.connected(), "connected"));
}
#[inline(never)]
fn check_folders(client: &mut Client) -> Text<192> {
    let pointer = workspace::<FolderPage>();
    let folders = unsafe { &mut *pointer };
    checked(client.folders_into("", folders), "folders");
    assert_eq!(folders.len, 1);
    assert_eq!(folders.items[0].name.as_str(), "Fixture inbox");
    let id = folders.items[0].id;
    release(pointer);
    id
}
#[inline(never)]
fn check_first_page(client: &mut Client, folder: &str) -> (Text<192>, Text<768>) {
    let pointer = workspace::<MessagePage>();
    let first = unsafe { &mut *pointer };
    checked(client.list_into(folder, "", first), "list");
    assert_eq!(first.len, 1);
    assert_eq!(first.items[0].subject.as_str(), "Fixture subject");
    let result = (first.items[0].id, first.next);
    release(pointer);
    result
}
#[inline(never)]
fn check_next_page(client: &mut Client, folder: &str, cursor: &str) {
    let pointer = workspace::<MessagePage>();
    let second = unsafe { &mut *pointer };
    checked(client.list_into(folder, cursor, second), "page");
    assert_eq!(second.len, 0);
    release(pointer);
}
#[inline(never)]
fn check_message(client: &mut Client, id: &str) {
    let pointer = workspace::<Message>();
    let message = unsafe { &mut *pointer };
    checked(client.read_into(id, message), "read");
    assert_eq!(message.text.as_str(), "Native fixture plain text.\n");
    assert!(client.read_into("fixture-error", message).is_err());
    assert!(client.read_into("fixture-redirect", message).is_err());
    assert!(client.read_into("fixture-html", message).is_err());
    assert!(message.text.as_str().is_empty());
    release(pointer);
}
#[inline(never)]
fn check_unauthorized(client: &mut Client) {
    let pointer = workspace::<Message>();
    let message = unsafe { &mut *pointer };
    assert_eq!(
        client.read_into("fixture-unauthorized", message),
        Err(Error::Http(401))
    );
    assert!(!checked(client.connected(), "unauthorized disconnected"));
    assert!(message.text.as_str().is_empty());
    release(pointer);
}
fn workspace<T>() -> *mut T {
    os::require(
        os::memory::reserve(
            core::mem::size_of::<T>().div_ceil(os::PAGE_SIZE),
            os::VM_READ | os::VM_WRITE,
        ),
        "model workspace",
    ) as *mut T
}
fn release<T>(pointer: *mut T) {
    unsafe {
        core::ptr::write_bytes(pointer.cast::<u8>(), 0, core::mem::size_of::<T>());
    }
    os::require(
        os::memory::unmap(
            pointer as u64,
            core::mem::size_of::<T>().div_ceil(os::PAGE_SIZE),
        ),
        "model cleanup",
    );
}
extern "C" fn notify_browser(argument: usize) -> i64 {
    use os::http::{Method, Request};
    let url = unsafe { &*(argument as *const Text<2048>) };
    let mut body = Text::<4096>::default();
    body.write_str("{\"url\":").unwrap();
    minik_mail::quote(url.as_str(), &mut body).unwrap();
    body.write_str("}").unwrap();
    let pointer = os::require(
        os::memory::reserve(65, os::VM_READ | os::VM_WRITE),
        "private HTTPS trigger storage",
    ) as *mut u8;
    let headers = unsafe { core::slice::from_raw_parts_mut(pointer, 4096) };
    let data = unsafe { core::slice::from_raw_parts_mut(pointer.add(4096), os::http::BODY_LIMIT) };
    let mut http = os::http::Client::with_buffers(headers, data).unwrap();
    let response = http
        .request(
            "https://minik.test/native-handoff",
            &Request {
                method: Method::Post,
                bearer: None,
                content_type: Some("application/json"),
                body: body.as_str().as_bytes(),
                prefer_text: false,
            },
        )
        .unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(response.body(), b"callback scheduled");
    drop(http);
    body.clear();
    os::require(
        os::memory::unmap(pointer as u64, 65),
        "private trigger cleanup",
    );
    0
}
fn http_checks() -> i32 {
    use os::http::{Method, Request};
    let mut http = os::http::Client::new().unwrap();
    let request = Request {
        method: Method::Post,
        bearer: Some("minik-disposable-fixture-access"),
        content_type: Some("application/json"),
        body: br#"{"native":"post"}"#,
        prefer_text: false,
    };
    let response = http.request("https://minik.test/api", &request).unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(response.body(), b"native post verified");
    assert!(matches!(
        http.request("https://minik.test/api-redirect", &request),
        Err(os::http::Error::Status(302))
    ));
    assert!(http.request("http://minik.test/api", &request).is_err());
    let injected = Request {
        bearer: Some("fake\r\nX-Injected: yes"),
        ..request
    };
    assert!(http.request("https://minik.test/api", &injected).is_err());
    let response = http.get("https://minik.test/redirect").unwrap();
    assert_eq!(response.body(), b"legacy get preserved");
    let mut streamed = [0; 64];
    let mut used = 0;
    let (length, final_url) =
        os::http::stream_get_resolved("https://minik.test/redirect", streamed.len(), |bytes| {
            streamed[used..used + bytes.len()].copy_from_slice(bytes);
            used += bytes.len();
            Ok(())
        })
        .unwrap();
    assert_eq!(&streamed[..length], b"legacy get preserved");
    let mut resolved = Text::<1100>::default();
    write!(resolved, "{final_url}").unwrap();
    assert_eq!(resolved.as_str(), "https://minik.test/legacy");
    os::println!("mailprobe: authenticated POST framing, CRLF/HTTP rejection, no redirect replay, legacy GET preserved");
    0
}
