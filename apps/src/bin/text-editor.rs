#![no_std]
#![no_main]
use minik_apps::utilities::{run, Mode};
use minik_user as os;
os::entry!(main);
fn main() -> i32 {
    match run(Mode::Editor) {
        Ok(()) => 0,
        Err(error) => {
            os::eprintln!("text-editor: {} ({})", os::error_message(error), error);
            1
        }
    }
}
