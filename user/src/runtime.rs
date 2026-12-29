use crate::*;

pub fn device_irq_info() -> Result<DeviceIrqInfo> {
    let mut info = DeviceIrqInfo::default();
    result(unsafe { raw_syscall(DEVICE_IRQ_INFO, &mut info as *mut _ as u64, 0, 0, 0) })?;
    Ok(info)
}

pub fn kill(pid: u64) -> Result<()> {
    result(unsafe { raw_syscall(PROCESS_KILL, pid, 0, 0, 0) }).map(|_| ())
}

pub fn wait_poll(pid: u64) -> Result<Option<i64>> {
    let mut code = 0i64;
    result(unsafe { raw_syscall(WAIT_POLL, pid, &mut code as *mut _ as u64, 0, 0) })
        .map(|found| (found != 0).then_some(code))
}

pub fn console_owner(pid: u64) -> Result<()> {
    result(unsafe { raw_syscall(CONSOLE_OWNER, pid, 0, 0, 0) }).map(|_| ())
}

pub fn process_info(index: usize) -> Result<Option<RuntimeProcessInfo>> {
    let mut info = RuntimeProcessInfo::default();
    result(unsafe {
        raw_syscall(
            RUNTIME_PROCESS_INFO,
            index as u64,
            &mut info as *mut _ as u64,
            0,
            0,
        )
    })
    .map(|found| (found != 0).then_some(info))
}

pub fn cpu_info(index: usize) -> Result<Option<RuntimeCpuInfo>> {
    let mut info = RuntimeCpuInfo::default();
    result(unsafe {
        raw_syscall(
            RUNTIME_CPU_INFO,
            index as u64,
            &mut info as *mut _ as u64,
            0,
            0,
        )
    })
    .map(|found| (found != 0).then_some(info))
}

pub fn scheduler_info(index: usize) -> Result<Option<SchedulerInfo>> {
    let mut info = SchedulerInfo::default();
    result(unsafe {
        raw_syscall(
            SCHEDULER_INFO,
            index as u64,
            &mut info as *mut _ as u64,
            0,
            0,
        )
    })
    .map(|found| (found != 0).then_some(info))
}

pub fn scheduling_class() -> Result<u64> {
    result(unsafe { raw_syscall(TASK_SCHEDULING, 0, 0, 0, 0) }).map(|class| class as u64)
}

/// Changes only the calling thread and returns its previous class.
pub fn set_scheduling_class(class: u64) -> Result<u64> {
    result(unsafe { raw_syscall(TASK_SCHEDULING, 1, class, 0, 0) }).map(|previous| previous as u64)
}

pub fn task_scheduling_info() -> Result<TaskSchedulingInfo> {
    let mut info = TaskSchedulingInfo::default();
    result(unsafe { raw_syscall(TASK_SCHEDULING, 2, &mut info as *mut _ as u64, 0, 0) })?;
    Ok(info)
}

fn snapshot(target: u64, mode: u64, info: &mut ProcessSnapshot) -> Result<bool> {
    let found = result(unsafe {
        raw_syscall(RUNTIME_PROCESS_INFO, target, info as *mut _ as u64, mode, 0)
    })?;
    if found == 0 {
        return Ok(false);
    }
    if found != 1 {
        return Err(INVALID);
    }
    info.argv.validate(MAX_ARGC)?;
    info.environment.validate(MAX_ENV_EXT)?;
    if info.pid == 0
        || info.birth_ms > info.observed_ms
        || info.cwd_len == 0
        || info.cwd_len > MAX_PATH as u64
        || info.cwd[0] != b'/'
    {
        return Err(INVALID);
    }
    core::str::from_utf8(&info.cwd[..info.cwd_len as usize]).map_err(|_| INVALID)?;
    Ok(true)
}

pub fn process_snapshot(index: usize, info: &mut ProcessSnapshot) -> Result<bool> {
    snapshot(index as u64, PROCESS_SNAPSHOT_INDEX, info)
}

pub fn process_snapshot_pid(pid: u64, info: &mut ProcessSnapshot) -> Result<()> {
    if snapshot(pid, PROCESS_SNAPSHOT_PID, info)? {
        Ok(())
    } else {
        Err(NO_PROCESS)
    }
}

pub fn boot_info() -> Result<KernelBootInfo> {
    let mut info = KernelBootInfo::default();
    let found = result(unsafe {
        raw_syscall(
            RUNTIME_PROCESS_INFO,
            0,
            &mut info as *mut _ as u64,
            PROCESS_BOOT_INFO,
            0,
        )
    })?;
    if found != 1 {
        return Err(INVALID);
    }
    Ok(info)
}

pub fn memory_info() -> Result<RuntimeMemoryInfo> {
    let mut info = RuntimeMemoryInfo::default();
    result(unsafe { raw_syscall(RUNTIME_MEMORY_INFO, &mut info as *mut _ as u64, 0, 0, 0) })?;
    Ok(info)
}
