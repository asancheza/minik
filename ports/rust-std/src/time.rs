use crate::sys::pal::syscall;
use crate::time::{Duration, Instant};
use core::num::niche_types::Nanoseconds;

pub fn now() -> Instant {
    let ms = unsafe { syscall(66, 0, 0, 0, 0) };
    rtassert!(ms >= 0);
    Instant {
        secs: ms / 1000,
        nanos: Nanoseconds::new((ms % 1000) as u32 * 1_000_000).unwrap(),
    }
}

#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub struct SystemTime(Duration);

pub const UNIX_EPOCH: SystemTime = SystemTime(Duration::ZERO);

impl SystemTime {
    pub const MAX: SystemTime = SystemTime(Duration::MAX);
    pub const MIN: SystemTime = UNIX_EPOCH;

    pub fn now() -> SystemTime {
        let seconds = unsafe { syscall(64, 0, 0, 0, 0) };
        rtassert!(seconds >= 0);
        SystemTime(Duration::from_secs(seconds as u64))
    }

    pub fn sub_time(&self, other: &SystemTime) -> Result<Duration, Duration> {
        self.0.checked_sub(other.0).ok_or_else(|| other.0 - self.0)
    }

    pub fn checked_add_duration(&self, other: &Duration) -> Option<SystemTime> {
        self.0.checked_add(*other).map(SystemTime)
    }

    pub fn checked_sub_duration(&self, other: &Duration) -> Option<SystemTime> {
        self.0.checked_sub(*other).map(SystemTime)
    }
}
