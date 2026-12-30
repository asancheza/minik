#![no_std]
#![no_main]
use core::fmt::Write;
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    match run() {
        Ok(code) => code,
        Err(error) => {
            os::eprintln!("ssh: {}", error);
            255
        }
    }
}

struct Secret([u8; 258]);
impl Drop for Secret {
    fn drop(&mut self) {
        for byte in &mut self.0 {
            unsafe { core::ptr::write_volatile(byte, 0) };
        }
    }
}

fn run() -> Result<i32, os::ssh::Error> {
    use os::ssh::Error;
    let argv = os::argv().map_err(Error::Platform)?;
    let mut args = argv.iter().skip(1);
    let mut pin = None;
    let mut password_file = None;
    let mut destination = None;
    let mut port = 22;
    let mut command = os::buffer::Buffer::<1024>::default();
    while let Some(arg) = args.next() {
        match arg {
            "-h" | "--help" => {
                os::println!("usage: ssh --host-key-sha256 HEX --password-file /PATH [-p PORT] USER@HOST -- COMMAND...");
                os::println!("Native SSH exec: mandatory trusted host-key SHA-256 (64 hex digits), explicit password-file authentication.");
                os::println!("30-second session, 256-KiB combined output; stdin EOF, no PTY/shell, SFTP, forwarding, or agent.");
                os::println!("Password file: 1..256 bytes, optional final LF/CRLF; keep private. No password on command line.");
                return Ok(0);
            }
            "--host-key-sha256" if pin.is_none() => {
                pin = Some(os::ssh::parse_pin(args.next().ok_or(Error::Invalid)?)?);
            }
            "--password-file" if password_file.is_none() => {
                password_file = Some(args.next().ok_or(Error::Invalid)?);
            }
            "-p" => {
                port = args
                    .next()
                    .ok_or(Error::Invalid)?
                    .parse::<u16>()
                    .map_err(|_| Error::Invalid)?;
                if port == 0 {
                    return Err(Error::Invalid);
                }
            }
            "--" => {
                for part in args.by_ref() {
                    if !command.bytes().is_empty() {
                        command.write_char(' ').map_err(|_| Error::Invalid)?;
                    }
                    command.write_str(part).map_err(|_| Error::Invalid)?;
                }
                break;
            }
            value if !value.starts_with('-') && destination.is_none() => destination = Some(value),
            _ => return Err(Error::Invalid),
        }
    }
    let pin = pin.ok_or(Error::Invalid)?;
    let file = password_file.ok_or(Error::Invalid)?;
    if !file.starts_with('/') || file.len() >= os::MAX_PATH || command.bytes().is_empty() {
        return Err(Error::Invalid);
    }
    let (user, host) = destination
        .ok_or(Error::Invalid)?
        .split_once('@')
        .ok_or(Error::Invalid)?;
    if user.is_empty() || host.is_empty() || host.contains('@') {
        return Err(Error::Invalid);
    }
    let mut password = Secret([0; 258]);
    let fd = os::open(file, os::OPEN_READ).map_err(Error::Platform)?;
    let read = (|| {
        let mut used = 0;
        while used < password.0.len() {
            let count = os::read(fd, &mut password.0[used..]).map_err(Error::Platform)?;
            if count == 0 {
                return Ok(used);
            }
            used += count;
        }
        // A 256-byte password plus CRLF fits, but detect oversized secrets.
        let mut extra = [0];
        if os::read(fd, &mut extra).map_err(Error::Platform)? != 0 {
            unsafe { core::ptr::write_volatile(&mut extra[0], 0) };
            return Err(Error::Invalid);
        }
        Ok(used)
    })();
    let closed = os::close(fd).map_err(Error::Platform);
    let mut used = read?;
    closed?;
    if used > 0 && password.0[used - 1] == b'\n' {
        used -= 1;
        if used > 0 && password.0[used - 1] == b'\r' {
            used -= 1;
        }
    }
    if used == 0 || used > 256 {
        return Err(Error::Invalid);
    }
    let address = os::dns::resolve(host).map_err(Error::Platform)?.0;
    os::ssh::exec(
        os::SocketAddress::new(address, port),
        &pin,
        user,
        &password.0[..used],
        command.text(),
    )
}
