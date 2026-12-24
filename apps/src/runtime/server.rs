use super::*;

fn response(socket: &os::Socket, code: &str, body: &[u8], head: bool) -> Result {
    let mut header = Buffer::<512>::default();
    write!(header, "HTTP/1.1 {code}\r\nContent-Length: {}\r\nContent-Type: text/plain; charset=utf-8\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\n", body.len())?;
    if code.starts_with("405 ") {
        header.write_str("Allow: GET, HEAD\r\n")?;
    }
    header.write_str("\r\n")?;
    socket.send_all(header.bytes(), 2000)?;
    if !head {
        socket.send_all(body, 2000)?;
    }
    Ok(())
}

fn request(socket: &os::Socket, root: &str) -> Result {
    let mut buffer = [0; 2048];
    let mut len = 0;
    let deadline = os::monotonic_ms()? + 5000;
    loop {
        if len == buffer.len() {
            return response(
                socket,
                "431 Request Header Fields Too Large",
                b"headers too large\n",
                false,
            );
        }
        if os::monotonic_ms()? >= deadline {
            return response(socket, "408 Request Timeout", b"request timeout\n", false);
        }
        match socket.recv(&mut buffer[len..], 0) {
            Ok(0) => return Err("client closed before complete headers".into()),
            Ok(read) => len += read,
            Err(os::WOULD_BLOCK) => {
                os::thread::sleep_ms(10)?;
                continue;
            }
            Err(e) => return Err(e.into()),
        }
        if buffer[..len].windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    let Some(end) = buffer[..len].windows(4).position(|w| w == b"\r\n\r\n") else {
        return response(socket, "400 Bad Request", b"bad headers\n", false);
    };
    let bytes = &buffer[..end];
    if !bytes
        .iter()
        .all(|b| matches!(b, b'\r' | b'\n' | 0x20..=0x7e))
    {
        return response(
            socket,
            "400 Bad Request",
            b"non-ASCII/control header\n",
            false,
        );
    }
    let text = core::str::from_utf8(bytes).map_err(|_| "invalid request encoding")?;
    let mut lines = text.split("\r\n");
    let mut words = lines.next().ok_or("missing request line")?.split(' ');
    let method = words.next().unwrap_or("");
    let target = words.next().unwrap_or("");
    let version = words.next().unwrap_or("");
    let head = method == "HEAD";
    if words.next().is_some() || !matches!(version, "HTTP/1.0" | "HTTP/1.1") {
        return response(socket, "400 Bad Request", b"bad request line\n", head);
    }
    let mut host = false;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            return response(socket, "400 Bad Request", b"bad header\n", head);
        };
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
            || value.contains(['\r', '\n'])
        {
            return response(socket, "400 Bad Request", b"bad header field\n", head);
        }
        if name.eq_ignore_ascii_case("host") {
            if host || value.trim().is_empty() {
                return response(socket, "400 Bad Request", b"invalid Host\n", head);
            }
            host = true;
        }
        if name.eq_ignore_ascii_case("transfer-encoding")
            || (name.eq_ignore_ascii_case("content-length") && value.trim() != "0")
        {
            return response(
                socket,
                "400 Bad Request",
                b"request bodies unsupported\n",
                head,
            );
        }
    }
    if version == "HTTP/1.1" && !host {
        return response(socket, "400 Bad Request", b"Host required\n", head);
    }
    if !matches!(method, "GET" | "HEAD") {
        return response(
            socket,
            "405 Method Not Allowed",
            b"GET and HEAD only\n",
            head,
        );
    }
    let mut path_buffer = [0; 128];
    let path = match crate::web::path(root, target, &mut path_buffer) {
        Ok(path) => path,
        Err(crate::web::Error::Forbidden) => {
            return response(socket, "403 Forbidden", b"path forbidden\n", head)
        }
        Err(crate::web::Error::TooLong) => {
            return response(socket, "414 URI Too Long", b"path too long\n", head)
        }
        Err(crate::web::Error::BadRequest) => {
            return response(socket, "400 Bad Request", b"bad URL\n", head)
        }
    };
    let file = match os::open(path, os::OPEN_READ) {
        Ok(fd) => File(fd),
        Err(os::NOT_FOUND) => return response(socket, "404 Not Found", b"not found\n", head),
        Err(os::PERMISSION | os::IS_DIR) => {
            return response(socket, "403 Forbidden", b"forbidden\n", head)
        }
        Err(e) => {
            os::eprintln!("httpd open: {} ({e})", os::error_message(e));
            return response(
                socket,
                "500 Internal Server Error",
                b"file I/O error\n",
                head,
            );
        }
    };
    let stat = match os::control::fstat(file.0) {
        Ok(stat) => stat,
        Err(e) => {
            os::eprintln!("httpd stat: {} ({e})", os::error_message(e));
            return response(
                socket,
                "500 Internal Server Error",
                b"file stat error\n",
                head,
            );
        }
    };
    if stat.kind != 0 {
        return response(socket, "403 Forbidden", b"not a regular file\n", head);
    }
    let mut chunk = [0; 1024];
    let initial = if !head && stat.size != 0 {
        let amount = stat.size.min(chunk.len() as u64) as usize;
        match os::read(file.0, &mut chunk[..amount]) {
            Ok(0) => {
                return response(
                    socket,
                    "500 Internal Server Error",
                    b"file shortened before serving\n",
                    head,
                )
            }
            Ok(n) => n,
            Err(e) => {
                os::eprintln!("httpd read: {} ({e})", os::error_message(e));
                return response(
                    socket,
                    "500 Internal Server Error",
                    b"file read error\n",
                    head,
                );
            }
        }
    } else {
        0
    };
    let mut header = Buffer::<512>::default();
    write!(header, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/octet-stream\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\n\r\n", stat.size)?;
    socket.send_all(header.bytes(), 2000)?;
    if !head {
        socket.send_all(&chunk[..initial], 2000)?;
        let mut remaining = stat.size - initial as u64;
        while remaining != 0 {
            let amount = remaining.min(chunk.len() as u64) as usize;
            let read = os::read(file.0, &mut chunk[..amount])?;
            if read == 0 {
                return Err("file shortened while serving; connection closed".into());
            }
            socket.send_all(&chunk[..read], 2000)?;
            remaining -= read as u64;
        }
    }
    Ok(())
}

pub fn httpd(args: &str) -> Result {
    let mut parts = args.split_whitespace();
    let root = parts.next().unwrap_or("/data");
    let port = parts
        .next()
        .unwrap_or("8080")
        .parse::<u16>()
        .map_err(|_| "invalid TCP port")?;
    if parts.next().is_some() || port == 0 {
        return Err("usage: httpd [/data[/subdir] [PORT]]".into());
    }
    absolute(root)?;
    if root != "/data" && !root.starts_with("/data/")
        || root
            .split('/')
            .skip(1)
            .any(|p| matches!(p, "." | ".." | ""))
    {
        return Err("served root must be /data or a canonical subdirectory".into());
    }
    if os::control::stat(root)?.kind != 1 {
        return Err("served root must be a directory".into());
    }
    let listener = os::Socket::new(os::TCP)?;
    listener.bind(os::SocketAddress::new([0, 0, 0, 0], port))?;
    listener.listen(4)?;
    os::println!("MINIK HTTPD serving {root} on TCP {port} (plain HTTP, read-only, sequential)");
    let interactive = os::is_console(0)?;
    let mut keys = Keys::default();
    loop {
        if interactive {
            if let Some(b) = os::poll_key()? {
                if keys.decode_key(b).is_some_and(quit) {
                    break;
                }
            }
        }
        match listener.try_accept() {
            Ok((socket, _)) => {
                if let Err(e) = request(&socket, root) {
                    match e {
                        Error::Os(e) => {
                            os::eprintln!("httpd connection: {} ({e})", os::error_message(e))
                        }
                        Error::Message(e) => os::eprintln!("httpd connection: {e}"),
                    }
                }
                if let Err(e) = socket.close() {
                    os::eprintln!("httpd close: {} ({e})", os::error_message(e));
                }
            }
            Err(os::WOULD_BLOCK) => os::thread::sleep_ms(20)?,
            Err(e) => return Err(e.into()),
        }
    }
    listener.close()?;
    Ok(())
}
