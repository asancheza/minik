#![no_std]
#![no_main]
use minik_user as os;
use core::fmt::Write;
os::entry!(main);

fn main() -> i32 {
    let mut args = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut args), "request: args");
    let Some(url) = args.split_whitespace().nth(1) else {
        os::eprintln!("usage: browser-request http[s]://HOST/PATH");
        return 2;
    };
    if url == "--memory" {
        let info = os::require(os::runtime::memory_info(), "request: memory");
        let mut line = os::buffer::Buffer::<128>::default();
        writeln!(line, "browser-memory: free={} processes={}", info.free_frames, info.live_processes)
            .expect("bounded memory record");
        os::require(os::write_all(1, line.bytes()), "request: memory record");
        return 0;
    }
    let control = os::request::Control::new();
    let start = os::require(os::monotonic_ms(), "request: clock");
    let _scope = os::require(control.enter(30_000), "request: scope");
    let mut client = match os::http::Client::new() {
        Ok(client) => client,
        Err(error) => {
            os::eprintln!("request: allocation {}", error);
            return 1;
        }
    };
    match client.get(url) {
        Ok(response) => {
            os::println!("request: finish HTTP={} bytes={} elapsed-ms={} final={}",
                response.status, response.body().len(),
                os::require(os::monotonic_ms(), "request: clock").saturating_sub(start),
                response.url);
            0
        }
        Err(error) => {
            os::eprintln!("request: finish stage={} error={} elapsed-ms={}",
                control.stage(), error,
                os::require(os::monotonic_ms(), "request: clock").saturating_sub(start));
            1
        }
    }
}
