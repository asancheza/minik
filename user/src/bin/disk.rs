#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "disk: args");
    let mut words = args.split_whitespace();
    words.next();
    match (words.next(), words.next()) {
        (None, None) => {
            let info = os::require(os::storage_info(), "disk");
            os::println!("disk: sectors={} mounted={} readonly={} nodes={}/{} file_capacity={} generation={} error={}",
                info.sectors, info.mounted, info.readonly, info.used_nodes, info.total_nodes,
                info.file_capacity, info.generation, info.error);
            if info.error != 0 {
                os::println!("disk: {}", os::error_message(info.error));
                return 1;
            }
        }
        (Some("flush"), None) => {
            os::require(os::storage_flush(), "disk: flush");
            os::println!("disk: flush complete");
        }
        _ => {
            os::println!("usage: disk [flush]");
            return 1;
        }
    }
    0
}
