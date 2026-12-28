pub const USB_CONTROLLER_INFO: u64 = 304;
pub const USB_DEVICE_INFO: u64 = 305;
pub const USB_TRANSFER_ERROR: i64 = -306;
pub const USB_MAX_DEVICES: usize = 16;

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct UsbControllerInfo {
    pub version: u64,
    pub ports: u64,
    pub devices: u64,
    pub events: u64,
    pub released_dma_pages: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct UsbDeviceInfo {
    pub port: u64,
    // Native xHCI speed ID: 1 full, 2 low, 3 high, 4 super.
    pub speed: u64,
    pub vendor: u64,
    pub product: u64,
    pub version: u64,
    pub device_class: u64,
    pub device_subclass: u64,
    pub device_protocol: u64,
    pub configuration: u64,
    pub interfaces: u64,
    pub interface_class: u64,
    pub interface_subclass: u64,
    pub interface_protocol: u64,
    pub endpoints: u64,
    pub completion: u64,
    pub error: i64,
}
