#![no_std]
#![no_main]
use minik_apps::utilities::{run, Mode};
use minik_user as os;
os::entry!(main);
fn main() -> i32 {
    match run(Mode::Disk) {
        Ok(()) => 0,
        Err(error) => {
            os::eprintln!("disk-utility: {} ({})", os::error_message(error), error);
            1
        }
    }
}
