#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);
fn main() -> i32 {
    match os::stream::run(true) {
        Ok(()) => 0,
        Err(error) => {
            os::eprintln!(
                "telnet: {} ({}); use --help for syntax",
                os::error_message(error),
                error
            );
            1
        }
    }
}
