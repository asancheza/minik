#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn required<T>(result: os::Result<T>, context: &str, errors: bool) -> T {
    match result {
        Ok(value) => value,
        Err(error) => {
            if errors {
                os::fail(context, error);
            }
            os::exit(1)
        }
    }
}

fn milliseconds(text: &str, maximum: u64) -> Option<u64> {
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    if whole.is_empty()
        || fraction.len() > 3
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || !fraction.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let mut value = whole.parse::<u64>().ok()?.checked_mul(1000)?;
    if !fraction.is_empty() {
        value = value
            .checked_add(fraction.parse::<u64>().ok()? * 10u64.pow(3 - fraction.len() as u32))?;
    }
    (value > 0 && value <= maximum).then_some(value)
}

fn main() -> i32 {
    let args = os::require(os::argv(), "curl: args");
    let mut parts = args.iter().skip(1);
    let mut include = false;
    let mut output = None;
    let mut url = None;
    let mut fail = false;
    let mut method = None;
    let mut body = None;
    let mut headers = [""; 16];
    let mut header_count = 0;
    let (mut timeout, mut connect_timeout) = (30000, 3000);
    let mut follow = true;
    let mut silent = false;
    let mut show_errors = false;
    while let Some(option) = parts.next() {
        match option {
            "-h" | "--help" => {
                os::println!(
                    "usage: curl [-iIfsSL] [-o /PATH] [-X METHOD] [-H 'NAME: VALUE'] [-d DATA] URL"
                );
                os::println!(
                    "  -I/--head  -X/--request  -H/--header (up to 16)  -d/--data-raw (literal)"
                );
                os::println!(
                    "  -m/--max-time SECONDS (max 300)  --connect-timeout SECONDS (max 5)"
                );
                os::println!("  -L/--location follows up to five GET/HEAD redirects (legacy default); --no-location disables.");
                os::println!("Verified HTTPS; no insecure fallback. HTTP is plaintext. Never replay a body/mutation on redirect.");
                os::println!("Custom headers are permanently stripped on cross-origin redirects; framing overrides are refused.");
                os::println!("--fail leaves output untouched for HTTP 4xx/5xx. Output paths must be absolute.");
                os::println!("Maximum response body 256 KiB; destination file capacity is checked before truncation.");
                return 0;
            }
            "-I" | "--head" => {
                method = Some("HEAD");
                include = true;
            }
            "-X" | "--request" => {
                let Some(value) = parts.next() else {
                    os::eprintln!("curl: -X requires a method");
                    return 2;
                };
                method = Some(value);
            }
            "-H" | "--header" => {
                let Some(value) = parts.next() else {
                    os::eprintln!("curl: -H requires a header");
                    return 2;
                };
                if header_count == headers.len() {
                    os::eprintln!("curl: at most 16 headers");
                    return 2;
                }
                headers[header_count] = value;
                header_count += 1;
            }
            "-d" | "--data" | "--data-raw" if body.is_none() => {
                let Some(value) = parts.next() else {
                    os::eprintln!("curl: -d requires literal data");
                    return 2;
                };
                body = Some(value);
            }
            "-m" | "--max-time" | "--connect-timeout" => {
                let maximum = if option == "--connect-timeout" {
                    5000
                } else {
                    300000
                };
                let Some(value) = parts.next().and_then(|value| milliseconds(value, maximum))
                else {
                    os::eprintln!("curl: {} requires a positive bounded duration in seconds (up to three decimals)", option);
                    return 2;
                };
                if option == "--connect-timeout" {
                    connect_timeout = value;
                } else {
                    timeout = value;
                }
            }
            "-L" | "--location" => follow = true,
            "--no-location" => follow = false,
            "-s" | "--silent" => silent = true,
            "-S" | "--show-error" => show_errors = true,
            value
                if value.starts_with('-')
                    && !value.starts_with("--")
                    && value.len() > 2
                    && value[1..].bytes().all(|flag| b"iIfsSL".contains(&flag)) =>
            {
                for flag in value[1..].bytes() {
                    match flag {
                        b'i' => include = true,
                        b'I' => {
                            include = true;
                            method = Some("HEAD");
                        }
                        b'f' => fail = true,
                        b's' => silent = true,
                        b'S' => show_errors = true,
                        b'L' => follow = true,
                        _ => unreachable!(),
                    }
                }
            }
            "-i" | "--include" => {
                include = true;
            }
            "-f" | "--fail" => fail = true,
            "-o" | "--output" if output.is_none() => {
                output = parts.next();
                if !output.is_some_and(|path| path.starts_with('/') && path.len() < os::MAX_PATH) {
                    os::eprintln!("curl: -o requires an absolute output path");
                    return 2;
                }
            }
            _ if !option.starts_with('-') && url.is_none() => url = Some(option),
            _ => {
                os::eprintln!("curl: unexpected argument {}; use --help", option);
                return 2;
            }
        }
    }
    let Some(url) = url else {
        os::eprintln!("usage: curl [-i] [-o /PATH] http[s]://HOST[:PORT]/PATH");
        return 2;
    };
    let errors = !silent || show_errors;
    let control = os::request::Control::new();
    let _scope = required(control.enter(timeout), "curl: deadline", errors);
    let mut client = match os::http::Client::new() {
        Ok(client) => client,
        Err(error) => {
            if errors {
                os::eprintln!("curl: {}", error);
            }
            return 1;
        }
    };
    let request = os::http::CommandRequest {
        method: method.unwrap_or(if body.is_some() { "POST" } else { "GET" }),
        headers: &headers[..header_count],
        body: body.unwrap_or("").as_bytes(),
        follow,
        connect_timeout_ms: connect_timeout,
    };
    match client.command(url, &request) {
        Ok(response) => {
            if fail && response.status >= 400 {
                if errors {
                    os::eprintln!("curl: HTTP status {}", response.status);
                }
                return 22;
            }
            if let Some(path) = output {
                let headers = if include { response.headers() } else { &[] };
                let length = headers.len() + response.body().len();
                let limit = required(os::file_limit(path), "curl: output capacity", errors);
                if length > limit {
                    if errors {
                        os::eprintln!("curl: output exceeds the {}-byte file limit", limit);
                    }
                    return 1;
                }
                let fd = required(
                    os::open(path, os::OPEN_WRITE | os::OPEN_CREATE | os::OPEN_TRUNCATE),
                    "curl: create",
                    errors,
                );
                for bytes in [headers, response.body()] {
                    for chunk in bytes.chunks(os::FILE_CAPACITY) {
                        required(os::write_all(fd, chunk), "curl: save", errors);
                    }
                }
                required(os::close(fd), "curl: close", errors);
                if !silent {
                    os::println!("curl: saved {} bytes to {}", length, path);
                }
            } else {
                if include {
                    os::terminal::print_safe(response.headers());
                }
                os::terminal::print_safe(response.body());
                if required(os::is_console(1), "curl: output", errors)
                    && !response.body().is_empty()
                    && !response.body().ends_with(b"\n")
                {
                    os::println!();
                }
            }
            if response.status >= 400 {
                if errors {
                    os::eprintln!("curl: HTTP status {}", response.status);
                }
                22
            } else {
                0
            }
        }
        Err(error) => {
            if errors {
                os::eprintln!("curl: {}", error);
            }
            1
        }
    }
}
