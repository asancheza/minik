//! Native exports for the original core's platform module.
mod native;
#[path = "pty.rs"]
mod terminal;
mod reactor;
mod ipc;
mod random;
mod files;
mod process;
mod endpoint;
pub mod observation;
pub mod scope;
pub mod async_process;
pub mod console;
pub mod env_codec;

pub use ipc::{
    AsyncListener, AsyncRead, AsyncWrite, BoundListener, Listener, Stream,
    connect, listen, remove_endpoint, reply_closed,
};
pub use terminal::{Process, Pty, PtyIo, spawn_pty, wait};
pub use random::{random_bytes, try_random_bytes};
pub use files::{
    data_dirs, is_link, open_secret_temp, open_state_temp, private_dir, private_file,
    rename_noreplace, sha256_file, tighten_private_dir, try_lock,
    private_launch_file, secure_state_dir,
    hostname, machine_id,
};
pub use process::{exit_signal, loaded_build_id, parent_pid, spawn_detached, termination};
pub use process::{check_via, drop_unreachable_displays, via_add_hint, via_command};
pub use async_process::{ExecGroup, exec_group, exited};
pub use endpoint::{endpoints, holder_endpoints};
pub use observation::boot_id;

pub fn resume_user() -> Option<String> {
    match files::user_id() {
        Ok(uid) => (uid != 0).then(|| uid.to_string()),
        Err(error) => {
            eprintln!("native resume user observation failed: {error}");
            None
        }
    }
}

pub fn resume_process(pid: u32) -> super::ProcessState {
    let observe = || -> std::io::Result<super::ResumeProcess> {
        let mut info = minik_abi::ProcessSnapshot::default();
        observation::snapshot_pid(pid, &mut info)?;
        let parent = u32::try_from(info.parent).map_err(std::io::Error::other)?;
        let uid = u32::try_from(info.uid).map_err(std::io::Error::other)?;
        Ok(super::ResumeProcess {
            identity: crate::resume::Identity { pid, start: info.birth_ms },
            parent,
            user: uid.to_string(),
        })
    };
    match observe() {
        Ok(process) => super::ProcessState::Alive(process),
        Err(error) if error.raw_os_error() == Some(minik_abi::NO_PROCESS as i32) => {
            super::ProcessState::Gone
        }
        Err(error) => {
            eprintln!("native resume process observation failed: {error}");
            super::ProcessState::Unknown
        }
    }
}

pub fn resume_shutdown_signal(signal: i32) -> bool {
    signal == minik_abi::SIGNAL_HUP as i32 || signal == minik_abi::SIGNAL_TERM as i32
}

pub fn resume_shell(
    _shell: &[String],
    _helper: &std::path::Path,
    _file: &std::path::Path,
    _first: bool,
) -> Option<Vec<String>> {
    eprintln!("native OSC7577 shell replay is unsupported: Minik has no in-place exec backend");
    None
}

pub fn run_resume(_argv: &[String], _cwd: &str) -> std::io::Result<i32> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "native OSC7577 replay requires a genuine in-place exec backend",
    ))
}

pub fn resume_fallback(_shell: &[String]) -> i32 {
    eprintln!("native OSC7577 fallback is unsupported: spawn+wait is not in-place exec");
    1
}

pub const MAX_SOCKET_PATH: usize = minik_abi::MAX_PATH;

pub fn check_socket(path: &std::path::Path) -> Result<(), crate::rpc::RpcError> {
    endpoint::check_socket(path, crate::paths::HOLDER_ID).map_err(|error| {
        crate::rpc::RpcError::new("usage", error.to_string(), "use a shorter HC_SESSION or HC_SOCKET")
    })
}

pub fn may_autostart(_explicit: bool) -> Result<(), crate::rpc::RpcError> {
    Ok(())
}

pub fn status_may_start_core() -> bool {
    true
}

pub fn connect_error(_error: &std::io::Error, _existing_only: bool) -> Option<crate::rpc::RpcError> {
    None
}

pub fn shell_line(line: &str) -> Vec<String> {
    vec!["sh".into(), "-c".into(), line.into()]
}

pub fn own_shell() -> Vec<String> {
    vec![
        std::env::var("SHELL")
            .ok()
            .filter(|shell| !shell.is_empty())
            .unwrap_or_else(|| "/bin/sh".into()),
    ]
}

pub fn merge_env(
    env: &mut std::collections::BTreeMap<String, String>,
    extra: std::collections::BTreeMap<String, String>,
) {
    env.extend(extra);
}
