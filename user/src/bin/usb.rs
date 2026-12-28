#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "usb: args");
    if args.split_ascii_whitespace().count() != 1 {
        os::eprintln!("usage: usb (read-only boot enumeration; no Wi-Fi/Bluetooth)");
        return 2;
    }
    let info = match os::usb::info() {
        Ok(info) => info,
        Err(error) => {
            os::eprintln!("usb: xHCI unavailable (error {error}); no Wi-Fi/Bluetooth driver");
            return 1;
        }
    };
    os::println!(
        "usb: xHCI={:#x} ports={} devices={} events={} released-dma-pages={}",
        info.version,
        info.ports,
        info.devices,
        info.events,
        info.released_dma_pages
    );
    os::println!("usb: boot snapshot; controller stopped; devices NOT configured");
    let mut failed = false;
    for index in 0..info.devices as usize {
        let device = match os::usb::device(index) {
            Ok(Some(device)) => device,
            result => {
                os::eprintln!(
                    "usb: inventory error {}",
                    result.err().unwrap_or(os::INVALID)
                );
                return 1;
            }
        };
        os::println!(
            "port={} speed={} vid={:04x} pid={:04x} usb={:04x} device-class={:02x} interface={:02x}/{:02x}/{:02x} endpoints={} configuration={} error={} completion={}",
            device.port, device.speed, device.vendor, device.product, device.version,
            device.device_class, device.interface_class, device.interface_subclass,
            device.interface_protocol, device.endpoints, device.configuration,
            device.error, device.completion
        );
        failed |= device.error != 0;
    }
    i32::from(failed)
}
