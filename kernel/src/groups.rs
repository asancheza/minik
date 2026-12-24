use minik_abi::*;

const CAPACITY: usize = 16;
#[derive(Clone, Copy)]
struct Group {
    info: GroupInfo,
    period: u64,
    total_us: u64,
    used_us: u64,
}
const EMPTY: Group = Group {
    info: GroupInfo {
        handle: 0,
        parent: 0,
        pages: 0,
        tasks: 0,
        processes: 0,
        cpu_total_ms: 0,
        cpu_period_ms: 0,
        limits: GroupLimits {
            pages: 0,
            tasks: 0,
            cpu_ms: 0,
        },
    },
    period: 0,
    total_us: 0,
    used_us: 0,
};
static mut GROUPS: [Group; CAPACITY] = [EMPTY; CAPACITY];
static mut NEXT: u64 = 2;

pub fn init() {
    unsafe { GROUPS[0].info.handle = 1 };
}
fn index(handle: u64) -> Result<usize, i64> {
    unsafe {
        GROUPS
            .iter()
            .position(|g| g.info.handle == handle && handle != 0)
            .ok_or(NO_GROUP)
    }
}
fn ancestors(handle: u64) -> Result<[bool; CAPACITY], i64> {
    let mut result = [false; CAPACITY];
    let mut handle = handle;
    while handle != 0 {
        let i = index(handle)?;
        result[i] = true;
        handle = unsafe { GROUPS[i].info.parent };
    }
    Ok(result)
}
fn fits(used: u64, add: u64, limit: u64) -> bool {
    used.checked_add(add)
        .is_some_and(|sum| limit == 0 || sum <= limit)
}
pub fn create(parent: u64) -> Result<u64, i64> {
    index(parent)?;
    unsafe {
        let i = GROUPS
            .iter()
            .position(|g| g.info.handle == 0)
            .ok_or(GROUP_FULL)?;
        let handle = NEXT;
        NEXT = NEXT
            .checked_add(1)
            .filter(|n| *n <= i64::MAX as u64)
            .ok_or(GROUP_FULL)?;
        GROUPS[i] = EMPTY;
        GROUPS[i].info.handle = handle;
        GROUPS[i].info.parent = parent;
        Ok(handle)
    }
}
pub fn remove(handle: u64) -> Result<(), i64> {
    let i = index(handle)?;
    unsafe {
        if handle == 1
            || GROUPS[i].info.processes != 0
            || GROUPS
                .iter()
                .any(|g| g.info.handle != 0 && g.info.parent == handle)
        {
            return Err(BUSY);
        }
        GROUPS[i] = EMPTY;
    }
    Ok(())
}
pub fn limit(handle: u64, limits: GroupLimits) -> Result<(), i64> {
    let i = index(handle)?;
    if limits.cpu_ms > GROUP_PERIOD_MS {
        return Err(INVALID);
    }
    unsafe {
        let g = &mut GROUPS[i].info;
        if !fits(g.pages, 0, limits.pages) || !fits(g.tasks, 0, limits.tasks) {
            return Err(QUOTA);
        }
        g.limits = limits;
    }
    Ok(())
}
pub fn transfer(from: u64, to: u64, pages: u64, tasks: u64, processes: u64) -> Result<(), i64> {
    let old = if from == 0 {
        [false; CAPACITY]
    } else {
        ancestors(from)?
    };
    let new = if to == 0 {
        [false; CAPACITY]
    } else {
        ancestors(to)?
    };
    unsafe {
        for i in 0..CAPACITY {
            let g = &GROUPS[i].info;
            if new[i]
                && !old[i]
                && (!fits(g.pages, pages, g.limits.pages) || !fits(g.tasks, tasks, g.limits.tasks))
            {
                return Err(QUOTA);
            }
        }
        for i in 0..CAPACITY {
            let g = &mut GROUPS[i].info;
            if new[i] && !old[i] {
                g.pages += pages;
                g.tasks += tasks;
                g.processes += processes;
            } else if old[i] && !new[i] {
                g.pages -= pages;
                g.tasks -= tasks;
                g.processes -= processes;
            }
        }
    }
    Ok(())
}
pub fn pages(handle: u64, add: bool) -> Result<(), i64> {
    if add {
        transfer(0, handle, 1, 0, 0)
    } else {
        transfer(handle, 0, 1, 0, 0)
    }
}
pub fn task(handle: u64, add: bool) -> Result<(), i64> {
    if add {
        transfer(0, handle, 0, 1, 0)
    } else {
        transfer(handle, 0, 0, 1, 0)
    }
}
fn refresh(g: &mut Group, now: u64) {
    let period = now / (GROUP_PERIOD_MS * 1000);
    if period > g.period {
        g.period = period;
        g.used_us = 0;
    }
}
pub fn charge(handle: u64, start: u64, end: u64) {
    let ancestors = ancestors(handle).expect("live CPU group");
    unsafe {
        for (i, ancestor) in ancestors.into_iter().enumerate() {
            if ancestor {
                let g = &mut GROUPS[i];
                refresh(g, end);
                g.total_us = g.total_us.saturating_add(end.saturating_sub(start));
                g.used_us = g.used_us.saturating_add(
                    end.saturating_sub(start.max(g.period * GROUP_PERIOD_MS * 1000)),
                );
            }
        }
    }
}
pub fn ready(handle: u64, now: u64) -> bool {
    let ancestors = ancestors(handle).expect("live scheduler group");
    unsafe {
        for (i, ancestor) in ancestors.into_iter().enumerate() {
            if ancestor {
                let g = &mut GROUPS[i];
                refresh(g, now);
                if g.info.limits.cpu_ms != 0 && g.used_us >= g.info.limits.cpu_ms * 1000 {
                    return false;
                }
            }
        }
    }
    true
}
pub fn info(handle: u64, now: u64) -> Result<GroupInfo, i64> {
    let i = index(handle)?;
    unsafe {
        refresh(&mut GROUPS[i], now);
        let mut info = GROUPS[i].info;
        info.cpu_total_ms = GROUPS[i].total_us / 1000;
        info.cpu_period_ms = GROUPS[i].used_us.div_ceil(1000);
        Ok(info)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delayed_parallel_cpu_charges_cannot_replenish_a_newer_period() {
        init();
        let group = create(1).unwrap();
        limit(
            group,
            GroupLimits {
                cpu_ms: 10,
                ..GroupLimits::default()
            },
        )
        .unwrap();
        charge(group, 100_000, 107_000);
        charge(group, 0, 9_000);
        let usage = info(group, 107_000).unwrap();
        assert_eq!(usage.cpu_total_ms, 16);
        assert_eq!(usage.cpu_period_ms, 7);

        charge(group, 105_000, 109_000);
        charge(group, 90_000, 102_000);
        charge(group, 50_000, 99_000);
        let usage = info(group, 109_000).unwrap();
        assert_eq!(usage.cpu_total_ms, 81);
        assert_eq!(usage.cpu_period_ms, 13);
        assert!(!ready(group, 109_000));
        assert_eq!(info(1, 109_000).unwrap().cpu_period_ms, 13);

        charge(group, 200_000, 203_000);
        charge(group, 110_000, 115_000);
        let usage = info(group, 203_000).unwrap();
        assert_eq!(usage.cpu_total_ms, 89);
        assert_eq!(usage.cpu_period_ms, 3);
        assert!(ready(group, 203_000));
        assert_eq!(info(group, 303_000).unwrap().cpu_period_ms, 0);
        charge(group, 202_000, 209_000);
        let usage = info(group, 303_000).unwrap();
        assert_eq!(usage.cpu_total_ms, 96);
        assert_eq!(usage.cpu_period_ms, 0);
    }
}
