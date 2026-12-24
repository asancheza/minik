#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "ls: args");
    let path = args.split_whitespace().nth(1).unwrap_or("/");
    let mut index = 0;
    while let Some(entry) = os::require(os::read_dir(path, index), "ls") {
        let name = os::require(os::name(&entry.name), "ls: filename");
        os::println!(
            "{}{}  {}",
            name,
            if entry.kind == 1 { "/" } else { "" },
            entry.size
        );
        index += 1;
    }
    0
}
