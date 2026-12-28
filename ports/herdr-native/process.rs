use std::fs::File;
use std::io;
use std::process::{Child, Command, ExitStatus, Stdio};

pub fn check_via(target: &str) -> io::Result<()> {
    if target.trim().is_empty() || target.chars().any(char::is_control) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "native bridge needs one command line"));
    }
    if target.contains([';', '&', '<', '>', '$', '`', '(', ')']) {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "native bridge supports the Minik shell command/pipeline grammar, not POSIX expansions or scripts",
        ));
    }
    Ok(())
}

pub fn via_add_hint(target: &str) -> String {
    format!("hc machine add --via '{}' --name <name>", target.replace('\'', r"'\''"))
}

pub fn via_command(target: &str, line: &str) -> io::Result<Command> {
    check_via(target)?;
    let mut command = Command::new("sh");
    command.arg("-c").arg(format!("{target} '{}'", line.replace('\'', r"'\''")));
    Ok(command)
}

pub fn drop_unreachable_displays(env: &mut std::collections::BTreeMap<String, String>) {
    let local_x = env.get("DISPLAY").is_some_and(|display| {
        display.rsplit_once(':').is_some_and(|(host, rest)| {
            matches!(host, "" | "unix")
                && rest.split('.').next().is_some_and(|number| number.parse::<u32>().is_ok())
        })
    });
    if local_x {
        eprintln!("native program environment: local X11 backend is unavailable");
        env.remove("DISPLAY");
        env.remove("XAUTHORITY");
    }
    if env.remove("WAYLAND_DISPLAY").is_some() {
        eprintln!("native program environment: Wayland backend is unavailable");
    }
}

pub fn spawn_detached(mut command: Command, log: File, clean: bool) -> io::Result<()> {
    if clean {
        let environment: Vec<_> = command
            .get_envs()
            .filter_map(|(key, value)| Some((key.to_owned(), value?.to_owned())))
            .collect();
        command.env_clear().envs(environment);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log)
        .new_session(true);

    // Reserve the reaper before spawning, so thread exhaustion cannot orphan a child.
    let (sender, receiver) = std::sync::mpsc::channel::<Child>();
    let reaper = std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(move || {
            if let Ok(mut child) = receiver.recv() {
                loop {
                    match child.wait() {
                        Ok(_) => break,
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                        Err(error) => {
                            eprintln!("native Herdr service wait failed: {error}");
                            break;
                        }
                    }
                }
            }
        })?;
    let child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            drop(sender);
            if reaper.join().is_err() {
                eprintln!("native Herdr cancelled service reaper panicked");
            }
            return Err(error);
        }
    };
    if let Err(error) = sender.send(child) {
        let mut child = error.0;
        let kill = child.kill();
        let wait = child.wait();
        return Err(io::Error::new(
            io::ErrorKind::BrokenPipe,
            format!("native Herdr service reaper disappeared: kill={kill:?}, wait={wait:?}"),
        ));
    }
    drop(reaper);
    Ok(())
}

pub fn exit_signal(status: &ExitStatus) -> Option<i32> {
    status.native_signal()
}

pub fn loaded_build_id() -> io::Result<String> {
    use std::fmt::Write;
    let mut info = minik_abi::ExecutableInfo::default();
    super::native::call(minik_abi::EXECUTABLE_INFO, (&raw mut info) as u64, 0, 0)?;
    let mut id = String::from("elf-sha256:");
    for byte in info.sha256 {
        write!(id, "{byte:02x}").expect("formatting native executable hash failed");
    }
    Ok(id)
}

pub fn parent_pid() -> u32 {
    for index in 0.. {
        let mut info = minik_abi::ProcessInfo::EMPTY;
        let found = super::native::call(minik_abi::PROCESS_INFO, index, (&raw mut info) as u64, 0)
            .expect("native parent process query failed");
        assert_ne!(found, 0, "native current process missing");
        if info.pid == u64::from(std::process::id()) {
            return u32::try_from(info.parent)
                .expect("native parent PID exceeds original core protocol");
        }
    }
    unreachable!()
}

pub async fn termination() {
    use minik_abi as abi;
    let term = 1u64 << abi::SIGNAL_TERM;
    super::native::call(abi::SIGNAL_MASK, term, 0, 0)
        .expect("native core termination notification installation failed");
    loop {
        let signals = super::native::call(abi::SIGNAL_TAKE, 0, 0, 0)
            .expect("native core termination notification read failed")
            as u64;
        if signals & term != 0 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
}
