use crate::*;

pub fn info() -> Result<UsbControllerInfo> {
    let mut info = UsbControllerInfo::default();
    result(unsafe { raw_syscall(USB_CONTROLLER_INFO, &mut info as *mut _ as u64, 0, 0, 0) })?;
    Ok(info)
}

pub fn device(index: usize) -> Result<Option<UsbDeviceInfo>> {
    let mut info = UsbDeviceInfo::default();
    let found = result(unsafe {
        raw_syscall(
            USB_DEVICE_INFO,
            index as u64,
            &mut info as *mut _ as u64,
            0,
            0,
        )
    })?;
    match found {
        0 => Ok(None),
        1 => Ok(Some(info)),
        _ => Err(INVALID),
    }
}
