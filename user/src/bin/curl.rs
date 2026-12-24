#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "curl: args");
    let mut parts = args.split_whitespace().skip(1).peekable();
    let mut include = false;
    let mut output = None;
    while let Some(&option) = parts.peek() {
        match option {
            "-i" => {
                include = true;
                parts.next();
            }
            "-o" if output.is_none() => {
                parts.next();
                output = parts.next();
                if output.is_none() {
                    os::eprintln!("curl: -o requires an absolute output path");
                    return 2;
                }
            }
            _ => break,
        }
    }
    let Some(url) = parts.next().filter(|_| parts.next().is_none()) else {
        os::eprintln!("usage: curl [-i] [-o /PATH] http[s]://HOST[:PORT]/PATH");
        return 2;
    };
    match os::http::get(url) {
        Ok(response) => {
            if let Some(path) = output {
                let headers = if include { response.headers() } else { &[] };
                let length = headers.len() + response.body().len();
                let limit = os::require(os::file_limit(path), "curl: output capacity");
                if length > limit {
                    os::eprintln!("curl: output exceeds the {}-byte file limit", limit);
                    return 1;
                }
                let fd = os::require(
                    os::open(path, os::OPEN_WRITE | os::OPEN_CREATE | os::OPEN_TRUNCATE),
                    "curl: create",
                );
                for bytes in [headers, response.body()] {
                    for chunk in bytes.chunks(os::FILE_CAPACITY) {
                        os::require(os::write_all(fd, chunk), "curl: save");
                    }
                }
                os::require(os::close(fd), "curl: close");
                os::println!("curl: saved {} bytes to {}", length, path);
            } else {
                if include {
                    os::terminal::print_safe(response.headers());
                }
                os::terminal::print_safe(response.body());
                if os::require(os::is_console(1), "curl: output")
                    && !response.body().is_empty()
                    && !response.body().ends_with(b"\n")
                {
                    os::println!();
                }
            }
            if response.status >= 400 {
                os::eprintln!("curl: HTTP status {}", response.status);
                22
            } else {
                0
            }
        }
        Err(error) => {
            os::eprintln!("curl: {}", error);
            1
        }
    }
}
