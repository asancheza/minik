#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    os::println!("Minik shell. Type help. Paths are absolute; RAM files disappear on reboot.");
    loop {
        os::print!("minik> ");
        let mut input = [0u8; os::MAX_ARGS];
        let mut length = 0;
        let mut overflow = false;
        loop {
            let byte = os::require(os::read_key(), "sh: read");
            match byte {
                b'\r' | b'\n' => {
                    os::println!();
                    break;
                }
                8 | 127 if length > 0 => {
                    length -= 1;
                    os::print!("\x08 \x08");
                }
                3 => {
                    length = 0;
                    os::println!("^C");
                    break;
                }
                0x20..=0x7e if length < input.len() => {
                    input[length] = byte;
                    length += 1;
                    os::require(os::write(&[byte]), "sh: echo");
                }
                0x20..=0x7e => {
                    overflow = true;
                    os::print!("\x07");
                }
                _ => {}
            }
        }
        if overflow {
            os::println!("sh: command too long (maximum {} bytes)", os::MAX_ARGS);
            continue;
        }
        let command = core::str::from_utf8(&input[..length])
            .expect("ASCII command")
            .trim();
        if command.is_empty() {
            continue;
        }
        if command == "exit" {
            return 0;
        }
        match os::spawn(command) {
            Ok(pid) => match os::wait(pid) {
                Ok(0) => {}
                Ok(status) => os::println!("sh: exit status {}", status),
                Err(error) => os::println!("sh: wait: {}", os::error_message(error)),
            },
            Err(error) => os::println!(
                "sh: {}: {}",
                command.split_whitespace().next().expect("command"),
                os::error_message(error)
            ),
        }
    }
}
