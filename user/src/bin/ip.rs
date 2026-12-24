#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let info = os::require(os::network_info(), "ip");
    os::println!("eth0: RTL8139 mtu 1500");
    os::println!("  ether {}", os::MacAddress(info.mac));
    os::println!(
        "  inet {}/24 netmask {}",
        os::Ipv4(info.address),
        os::Ipv4(info.netmask)
    );
    os::println!("  gateway {}", os::Ipv4(info.gateway));
    os::println!("  dns {}", os::Ipv4(info.dns));
    os::println!(
        "  RX packets={} TX packets={} dropped={}",
        info.received,
        info.transmitted,
        info.dropped
    );
    0
}
