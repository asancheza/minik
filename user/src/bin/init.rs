#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn startup() -> os::Result<Option<i32>> {
    let mut buffer = [0; os::MAX_ARGS + 1];
    let length = match os::read_file("/data/desktop-startup", &mut buffer) {
        Ok(length) => length,
        Err(os::NOT_FOUND) => return Ok(None),
        Err(error) => return Err(error),
    };
    if length > os::MAX_ARGS {
        return Err(os::INVALID);
    }
    let command = core::str::from_utf8(&buffer[..length])
        .map_err(|_| os::INVALID)?
        .trim();
    if command.bytes().any(|byte| matches!(byte, b'\r' | b'\n')) {
        return Err(os::INVALID);
    }
    let arguments = os::arguments::parse(command)?;
    let program = arguments.iter().next().ok_or(os::INVALID)?;
    if !program.starts_with('/') {
        return Err(os::INVALID);
    }
    os::println!("init: pid 1 ready; startup {}", command);
    let pid = os::arguments::spawn_vector(program, command, &arguments, None)?;
    os::wait(pid).map(Some)
}

fn main() -> i32 {
    match startup() {
        Ok(None) => os::println!("init: pid 1 ready; launching /bin/sh"),
        Ok(Some(status)) => os::println!(
            "init: startup exited ({}); console recovery /bin/sh",
            status
        ),
        Err(error) => os::eprintln!(
            "init: startup failed: {} ({}); console recovery /bin/sh",
            os::error_message(error),
            error
        ),
    }
    loop {
        let pid = os::require(os::spawn("/bin/sh"), "init: spawn shell");
        let status = os::require(os::wait(pid), "init: wait shell");
        os::println!("init: shell exited ({}); restarting", status);
    }
}
