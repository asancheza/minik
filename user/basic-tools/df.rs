#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let args = os::require(os::argv(), "df: args");
    if args.count != 1 {
        os::eprintln!("usage: df (native storage node slots; not free blocks)");
        return 2;
    }
    let info = os::require(os::storage_info(), "df: storage info");
    os::println!(
        "sectors={} mounted={} readonly={} used_nodes={} total_nodes={} file_capacity={} generation={} error={}",
        info.sectors, info.mounted, info.readonly, info.used_nodes, info.total_nodes,
        info.file_capacity, info.generation, info.error
    );
    if info.error != 0 {
        os::eprintln!("df: {}", os::error_message(info.error));
        return 1;
    }
    if info.mounted == 0 {
        os::eprintln!("df: storage is not mounted");
        return 1;
    }
    if info.used_nodes > info.total_nodes {
        os::eprintln!("df: inconsistent storage node counts");
        return 1;
    }
    os::println!(
        "available_node_slots={}",
        info.total_nodes - info.used_nodes
    );
    0
}
