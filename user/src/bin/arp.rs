#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    os::require(os::network_info(), "arp");
    os::println!("ADDRESS          MAC");
    let mut index = 0;
    while let Some(entry) = os::require(os::arp_entry(index), "arp") {
        os::println!("{}  {}", os::Ipv4(entry.address), os::MacAddress(entry.mac));
        index += 1;
    }
    if index == 0 {
        os::println!("(empty; run ping to resolve a neighbor)");
    }
    0
}
