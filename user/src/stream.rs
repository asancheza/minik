use crate::{self as os, Result, Socket};

#[derive(Default)]
pub struct Telnet {
    state: u8,
    command: u8,
    subnegotiation: usize,
    remote: [bool; 4],
    local_sga: bool,
    carriage_return: bool,
    sent_return: bool,
}

impl Telnet {
    pub fn decode(
        &mut self,
        input: &[u8],
        output: &mut [u8],
        replies: &mut [u8],
    ) -> Result<(usize, usize)> {
        let (mut length, mut reply_len) = (0, 0);
        for &byte in input {
            match self.state {
                0 if byte == 255 => self.state = 1,
                0 => self.data(byte, output, &mut length)?,
                1 => match byte {
                    255 => {
                        self.data(255, output, &mut length)?;
                        self.state = 0;
                    }
                    251..=254 => {
                        self.command = byte;
                        self.state = 2;
                    }
                    250 => {
                        self.state = 3;
                        self.subnegotiation = 0;
                    }
                    _ => self.state = 0,
                },
                2 => {
                    let reply = match self.command {
                        251 if byte == 1 || byte == 3 => {
                            let previous = self.remote[byte as usize];
                            self.remote[byte as usize] = true;
                            (!previous).then_some(253)
                        }
                        251 => Some(254),
                        252 if byte == 1 || byte == 3 => {
                            let previous = self.remote[byte as usize];
                            self.remote[byte as usize] = false;
                            previous.then_some(254)
                        }
                        253 if byte == 3 => {
                            let previous = self.local_sga;
                            self.local_sga = true;
                            (!previous).then_some(251)
                        }
                        253 => Some(252),
                        254 if byte == 3 => {
                            let previous = self.local_sga;
                            self.local_sga = false;
                            previous.then_some(252)
                        }
                        _ => None,
                    };
                    if let Some(reply) = reply {
                        replies
                            .get_mut(reply_len..reply_len + 3)
                            .ok_or(os::TOO_LARGE)?
                            .copy_from_slice(&[255, reply, byte]);
                        reply_len += 3;
                    }
                    self.state = 0;
                }
                3 | 4 => {
                    self.subnegotiation += 1;
                    if self.subnegotiation > 4096 {
                        return Err(os::TOO_LARGE);
                    }
                    if self.state == 4 && byte == 240 {
                        self.state = 0;
                    } else if self.state == 4 && byte != 255 {
                        return Err(os::INVALID);
                    } else {
                        self.state = if byte == 255 && self.state == 3 { 4 } else { 3 };
                    }
                }
                _ => return Err(os::INVALID),
            }
        }
        Ok((length, reply_len))
    }

    fn data(&mut self, byte: u8, output: &mut [u8], length: &mut usize) -> Result<()> {
        if self.carriage_return {
            self.carriage_return = false;
            if byte != b'\n' {
                *output.get_mut(*length).ok_or(os::TOO_LARGE)? = b'\r';
                *length += 1;
            }
            if byte == 0 {
                return Ok(());
            }
        }
        if byte == b'\r' {
            self.carriage_return = true;
        } else {
            *output.get_mut(*length).ok_or(os::TOO_LARGE)? = byte;
            *length += 1;
        }
        Ok(())
    }

    pub fn encode(&mut self, input: &[u8], output: &mut [u8]) -> Result<usize> {
        let mut length = 0;
        for &byte in input {
            if byte == b'\n' && self.sent_return {
                self.sent_return = false;
                continue;
            }
            self.sent_return = byte == b'\r';
            let pair = match byte {
                b'\r' | b'\n' => [b'\r', b'\n'],
                255 => [255, 255],
                _ => [byte, 0],
            };
            let count = if matches!(byte, b'\r' | b'\n' | 255) {
                2
            } else {
                1
            };
            output
                .get_mut(length..length + count)
                .ok_or(os::TOO_LARGE)?
                .copy_from_slice(&pair[..count]);
            length += count;
        }
        Ok(length)
    }
}

struct Mode(Option<u64>);
impl Drop for Mode {
    fn drop(&mut self) {
        if let Some(mode) = self.0 {
            if let Err(error) = os::terminal::mode(mode) {
                os::eprintln!(
                    "telnet: cannot restore terminal: {} ({})",
                    os::error_message(error),
                    error
                );
            }
        }
    }
}

fn output(bytes: &[u8], console: bool) -> Result<()> {
    if console {
        os::terminal::print_safe(bytes);
        Ok(())
    } else {
        os::write_all(1, bytes)
    }
}

fn relay(socket: &Socket, telnet: bool, udp: bool, wait: u64) -> Result<()> {
    let console = os::is_console(0)?;
    let stdout_console = os::is_console(1)?;
    let _mode = Mode(if telnet && console {
        let previous = os::terminal::info()?.mode;
        os::terminal::mode(os::TERMINAL_RAW)?;
        Some(previous)
    } else {
        None
    });
    let mut protocol = Telnet::default();
    let mut input = [0; 1024];
    let mut decoded = [0; 2048];
    let mut encoded = [0; 2048];
    let mut replies = [0; 3072];
    let mut stdin_open = true;
    let mut received = false;
    let mut activity = os::monotonic_ms()?;
    loop {
        let mut progress = false;
        if stdin_open {
            let mut fds = [os::PollFd {
                fd: 0,
                events: os::POLL_READ,
                revents: 0,
            }];
            os::pty::poll(&mut fds, 0)?;
            if fds[0].revents & (os::POLL_ERROR | os::POLL_INVALID) != 0 {
                return Err(os::BAD_FD);
            }
            if fds[0].revents & (os::POLL_READ | os::POLL_HUP) != 0 {
                match os::read(0, &mut input) {
                    Ok(0) => {
                        stdin_open = false;
                        if !udp && !telnet {
                            socket.shutdown_write(wait.min(5000))?;
                        }
                        progress = true;
                    }
                    Ok(length) => {
                        if telnet && console && input[..length].contains(&29) {
                            return Ok(());
                        }
                        if telnet {
                            if console && !protocol.remote[1] {
                                os::terminal::print_safe(&input[..length]);
                            }
                            let length = protocol.encode(&input[..length], &mut encoded)?;
                            socket.send_all(&encoded[..length], wait.min(5000))?;
                        } else {
                            socket.send_all(&input[..length], wait.min(5000))?;
                        }
                        progress = true;
                    }
                    Err(os::WOULD_BLOCK) => {}
                    Err(error) => return Err(error),
                }
            }
        }
        match socket.recv(&mut input, 0) {
            Ok(0) if !udp => {
                if telnet && protocol.state != 0 {
                    return Err(os::INVALID);
                }
                if telnet && protocol.carriage_return {
                    output(b"\r", stdout_console)?;
                }
                return Ok(());
            }
            Ok(length) => {
                if telnet {
                    let (length, reply_len) =
                        protocol.decode(&input[..length], &mut decoded, &mut replies)?;
                    if reply_len != 0 {
                        socket.send_all(&replies[..reply_len], wait.min(5000))?;
                    }
                    output(&decoded[..length], stdout_console)?;
                } else {
                    output(&input[..length], stdout_console)?;
                }
                received = true;
                progress = true;
            }
            Err(os::WOULD_BLOCK) => {}
            Err(error) => return Err(error),
        }
        let now = os::monotonic_ms()?;
        if progress {
            activity = now;
        } else if now.saturating_sub(activity) >= wait {
            if udp && !stdin_open && received {
                return Ok(());
            }
            return Err(os::TIMED_OUT);
        } else {
            os::thread::sleep_ms(5)?;
        }
    }
}

pub fn run(telnet: bool) -> Result<()> {
    let argv = os::argv()?;
    let mut args = argv.iter().skip(1);
    let (mut listen, mut scan, mut verbose, mut udp, mut numeric) =
        (false, false, false, false, false);
    let (mut wait, mut host, mut port) = (5000u64, None, None);
    while let Some(arg) = args.next() {
        match arg {
            "--help" | "-h" => {
                if telnet {
                    os::println!("usage: telnet [-w MILLISECONDS] HOST [PORT]");
                    os::println!("Native Telnet NVT, IAC escaping and ECHO/SGA negotiation; other options refused.");
                    os::println!(
                        "Plaintext, not SSH. Console Ctrl-] disconnects; no remote ANSI execution."
                    );
                } else {
                    os::println!("usage: nc [-n] [-v] [-z] [-u] [-w MILLISECONDS] HOST PORT");
                    os::println!("       nc -l [-w MILLISECONDS] PORT");
                    os::println!("Bidirectional TCP, one-shot listener, raw piped output; stdin EOF half-closes TCP.");
                    os::println!("UDP client: after stdin EOF, receives until idle timeout; no UDP -z or listener.");
                }
                os::println!("-w bounds connect/accept/I/O and idle time (1..5000 ms, default 5000). Console output is escaped.");
                return Ok(());
            }
            "-w" => {
                wait = args
                    .next()
                    .ok_or(os::INVALID)?
                    .parse()
                    .map_err(|_| os::INVALID)?
            }
            "-l" if !telnet => listen = true,
            "-z" if !telnet => scan = true,
            "-v" if !telnet => verbose = true,
            "-u" if !telnet => udp = true,
            "-n" if !telnet => numeric = true,
            value
                if !telnet
                    && value.starts_with('-')
                    && !value.starts_with("--")
                    && value.len() > 2
                    && value[1..].bytes().all(|flag| b"lzvun".contains(&flag)) =>
            {
                for flag in value[1..].bytes() {
                    match flag {
                        b'l' => listen = true,
                        b'z' => scan = true,
                        b'v' => verbose = true,
                        b'u' => udp = true,
                        b'n' => numeric = true,
                        _ => unreachable!(),
                    }
                }
            }
            value if !value.starts_with('-') && host.is_none() => host = Some(value),
            value if !value.starts_with('-') && port.is_none() => port = Some(value),
            _ => return Err(os::INVALID),
        }
    }
    if !(1..=5000).contains(&wait) || udp && (listen || scan) || listen && scan {
        return Err(os::INVALID);
    }
    let host = host.ok_or(os::INVALID)?;
    if listen {
        if port.is_some() {
            return Err(os::INVALID);
        }
        let port = host.parse::<u16>().map_err(|_| os::INVALID)?;
        if port == 0 {
            return Err(os::INVALID);
        }
        let listener = Socket::new(os::TCP)?;
        listener.bind(os::SocketAddress::new([0; 4], port))?;
        listener.listen(1)?;
        if verbose {
            os::eprintln!("nc: listening on {}", port);
        }
        let (socket, peer) = listener.accept(wait)?;
        if verbose {
            os::eprintln!("nc: accepted {}:{}", os::Ipv4(peer.address), peer.port);
        }
        listener.close()?;
        relay(&socket, false, false, wait)?;
        socket.close()
    } else {
        let port = match port {
            Some(value) => value.parse::<u16>().map_err(|_| os::INVALID)?,
            None if telnet => 23,
            _ => return Err(os::INVALID),
        };
        if port == 0 {
            return Err(os::INVALID);
        }
        let address = if numeric {
            os::Ipv4::parse(host)?.0
        } else {
            os::dns::resolve(host)?.0
        };
        let peer = os::SocketAddress::new(address, port);
        let socket = Socket::new(if udp { os::UDP } else { os::TCP })?;
        socket.connect(peer, wait)?;
        if verbose {
            os::eprintln!("nc: connected to {}:{}", os::Ipv4(peer.address), peer.port);
        }
        if !scan {
            relay(&socket, telnet, udp, wait)?;
        }
        socket.close()
    }
}
