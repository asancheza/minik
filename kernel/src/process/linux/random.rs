//! Linux getrandom with native entropy and cancellation, not Linux signal handlers.
use super::*;

fn interruption_pending() -> bool {
    crate::process::cancelling() || unsafe { PROCESSES[current()].signals != 0 }
}

pub(super) async fn read(address: u64, length: u64, flags: u32) -> Result<i64, i64> {
    if flags & !7 != 0 || flags & 6 == 6 {
        return Err(EINVAL);
    }
    if flags & 6 != 0 {
        log!("minik: Linux getrandom flags {} unsupported\n", flags);
        return Err(ENOSYS);
    }
    let length = length.min(0x7ffff000) as usize;
    address
        .checked_add(length as u64)
        .filter(|&end| end <= memory::USER_LIMIT)
        .ok_or(EFAULT)?;
    if length == 0 {
        return Ok(0);
    }
    let mut buffer = [0; 256];
    let mut copied = 0;
    while copied < length {
        if length > buffer.len() && interruption_pending() {
            return if copied == 0 {
                Err(INTERRUPTED)
            } else {
                Ok(copied as i64)
            };
        }
        let count = buffer.len().min(length - copied);
        let target = address + copied as u64;
        if let Err(error) = unsafe { PROCESSES[current()].space.check_write(target, count) } {
            return if copied == 0 {
                Err(pointer_error(error))
            } else {
                Ok(copied as i64)
            };
        }
        match crate::security::random(&mut buffer[..count]) {
            Ok(()) => {}
            Err(UNAVAILABLE) => {
                if flags & 1 != 0 || interruption_pending() {
                    return if copied != 0 {
                        Ok(copied as i64)
                    } else if flags & 1 != 0 {
                        Err(WOULD_BLOCK)
                    } else {
                        Err(INTERRUPTED)
                    };
                }
                crate::jobs::cooperate().await;
                continue;
            }
            Err(error) => return Err(error),
        }
        if let Err(error) = unsafe { PROCESSES[current()].space.write(target, &buffer[..count]) } {
            return if copied == 0 {
                Err(pointer_error(error))
            } else {
                Ok(copied as i64)
            };
        }
        copied += count;
        if copied < length {
            crate::jobs::bounded_step().await;
        }
    }
    Ok(copied as i64)
}
