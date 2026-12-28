//! Native observations and explicit daemon containment for the original TUI.
use super::{ForegroundJob, ForegroundProcess, Signal};
use crate::minik::{files, native::call, observation};
use minik_abi as abi;
use std::{
    io,
    path::{Path, PathBuf},
    process::Command,
};

fn observe(pid: u32) -> io::Result<abi::ProcessSnapshot> {
    let mut info = abi::ProcessSnapshot::default();
    observation::snapshot_pid(pid, &mut info)?;
    Ok(info)
}
fn session(pid: u32) -> io::Result<abi::SessionInfo> {
    let mut info = abi::SessionInfo::default();
    call(
        abi::PROCESS_SESSION,
        1,
        u64::from(pid),
        (&raw mut info) as u64,
    )?;
    Ok(info)
}
fn reported<T>(operation: &str, result: io::Result<T>) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(error) if error.raw_os_error() == Some(abi::NO_PROCESS as i32) => None,
        Err(error) => {
            tracing::warn!(%error, operation, "native process observation failed");
            None
        }
    }
}
pub fn process_exists(pid: u32) -> bool {
    pid != 0 && reported("existence", call(abi::PROCESS_SIGNAL, u64::from(pid), 0, 0)).is_some()
}
pub fn process_start_token(pid: u32) -> Option<u64> {
    reported("birth identity", observe(pid)).map(|info| info.birth_ms)
}
pub fn process_cwd(pid: u32) -> Option<PathBuf> {
    let info = reported("cwd", observe(pid))?;
    reported("cwd text", observation::cwd(&info)).map(PathBuf::from)
}
pub fn live_pane_process_group(shell: u32, pid: u32, birth: u64) -> Option<u32> {
    let info = reported("pane process", observe(pid))?;
    let member = reported("pane member session", session(pid))?;
    let shell = reported("pane shell session", session(shell))?;
    if info.birth_ms != birth || member.session != shell.session || !process_exists(pid) {
        return None;
    }
    reported(
        "pane group width",
        u32::try_from(member.group).map_err(io::Error::other),
    )
    .filter(|group| *group != 0)
}
pub fn session_processes(child: u32) -> Vec<u32> {
    let Some(parent) = reported("session leader", session(child)) else {
        return Vec::new();
    };
    let mut members = Vec::new();
    for index in 0.. {
        let mut info = abi::ProcessSnapshot::default();
        match observation::snapshot_index(index, &mut info) {
            Ok(false) => break,
            Err(error) => {
                tracing::warn!(%error, "native session enumeration failed");
                break;
            }
            Ok(true) => {}
        }
        let Some(pid) = reported(
            "session PID width",
            u32::try_from(info.pid).map_err(io::Error::other),
        ) else {
            continue;
        };
        if reported("member session", session(pid))
            .is_some_and(|member| member.session == parent.session)
            && process_exists(pid)
        {
            members.push(pid);
        }
    }
    members
}
pub fn foreground_process_group_id(child: u32) -> Option<u32> {
    reported(
        "terminal foreground group",
        portable_pty::minik_foreground_group(child),
    )
    .flatten()
}
fn foreground_process(pid: u32) -> io::Result<ForegroundProcess> {
    let info = observe(pid)?;
    let argv: Vec<String> = info.argv.iter().map(str::to_owned).collect();
    let name_length = info
        .name
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(info.name.len());
    let name = std::str::from_utf8(&info.name[..name_length])
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?
        .to_owned();
    Ok(ForegroundProcess {
        pid,
        name,
        argv0: argv.first().cloned(),
        cmdline: Some(argv.join(" ")),
        argv: Some(argv),
    })
}
pub fn foreground_group_leader_job(group: u32) -> Option<ForegroundJob> {
    let leader = reported("foreground leader session", session(group))?;
    if leader.group != u64::from(group) || !process_exists(group) {
        return None;
    }
    let process = reported("foreground leader", foreground_process(group))?;
    Some(ForegroundJob {
        process_group_id: group,
        processes: vec![process],
    })
}
pub fn foreground_job(child: u32) -> Option<ForegroundJob> {
    let group = foreground_process_group_id(child)?;
    let processes = session_processes(child)
        .into_iter()
        .filter_map(|pid| {
            let info = reported("foreground member group", session(pid))?;
            if info.group != u64::from(group) {
                return None;
            }
            reported("foreground member", foreground_process(pid))
        })
        .collect();
    Some(ForegroundJob {
        process_group_id: group,
        processes,
    })
}
pub(crate) fn available_pane_shell(child: u32) -> Option<String> {
    let job = foreground_job(child)?;
    if job.process_group_id != child || job.processes.iter().any(|process| process.pid != child) {
        return None;
    }
    job.processes
        .into_iter()
        .find(|process| process.pid == child)
        .map(|process| process.name)
        .filter(|name| super::is_pane_shell_process_name(name))
}
pub fn signal_processes(pids: &[u32], signal: Signal) {
    let signal = match signal {
        Signal::Hangup => abi::SIGNAL_HUP,
        Signal::Terminate => abi::SIGNAL_TERM,
        Signal::Kill => abi::SIGNAL_KILL,
    };
    for &pid in pids {
        if pid == 0 {
            tracing::warn!("refusing native signal to implicit process group");
            continue;
        }
        reported(
            "signal",
            call(abi::PROCESS_SIGNAL, u64::from(pid), signal, 0),
        );
    }
}
pub fn detach_server_daemon_command(command: &mut Command) {
    // This hook launches the original executable itself, never arbitrary user commands.
    command.new_session(true).private_native(true);
}
pub fn current_process_is_detached_server_daemon() -> bool {
    let pid = std::process::id();
    reported("daemon session", session(pid))
        .is_some_and(|info| info.session == u64::from(pid) && info.tty == 0)
}
pub(crate) fn hostname() -> Option<String> {
    reported("hostname", files::identity_file(Path::new("/etc/hostname"))).flatten()
}
pub(crate) fn local_datetime() -> Option<time::PrimitiveDateTime> {
    let seconds = reported("realtime", call(abi::UNIX_TIME, 0, 0, 0))?;
    let datetime = reported(
        "UTC datetime",
        time::OffsetDateTime::from_unix_timestamp(seconds as i64).map_err(io::Error::other),
    )?;
    Some(time::PrimitiveDateTime::new(
        datetime.date(),
        datetime.time(),
    ))
}
pub(crate) fn status_commands_supported() -> bool {
    true
}
pub(crate) fn configure_status_command(command: &mut Command) {
    command.new_session(true);
}
pub(crate) struct StatusCommandGuard(crate::minik::async_process::ExecGroup);
impl StatusCommandGuard {
    pub(crate) fn new(child: &crate::minik::async_process::Child) -> io::Result<Self> {
        crate::minik::async_process::ExecGroup::new(child).map(Self)
    }
    pub(crate) fn terminate(&mut self) {
        self.0.end();
    }
}
impl Drop for StatusCommandGuard {
    fn drop(&mut self) {
        self.0.kill();
    }
}
pub(crate) fn set_default_plugin_pane_pwd(env: &mut Vec<(String, String)>, cwd: &Path) {
    if !env.iter().any(|(key, _)| key == "PWD") {
        match cwd.to_str() {
            Some(path) => env.push(("PWD".into(), path.into())),
            None => tracing::warn!("native plugin cwd is not UTF-8"),
        }
    }
}
pub(crate) fn interactive_shell_command(argv: &[String], _shell_name: &str) -> Option<String> {
    let mut argv = argv.iter();
    let mut command = quote(argv.next()?);
    for argument in argv {
        command.push(' ');
        command.push_str(&quote(argument));
    }
    Some(command)
}
fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}
pub(crate) fn detached_custom_command_process_platform(line: &str) -> Command {
    let mut command = Command::new("/bin/sh");
    command.arg("-c").arg(line).new_session(true);
    command
}
