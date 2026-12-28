#![no_main]
#![feature(minik_process)]

#[path = "../../async_process.rs"]
#[allow(dead_code)]
mod async_process;
#[path = "../../console.rs"]
mod console;
#[path = "../../files.rs"]
#[allow(dead_code)]
mod files;
#[path = "../../endpoint.rs"]
#[allow(dead_code)]
mod endpoint;
#[path = "../../env_codec.rs"]
mod env_codec;
#[path = "../../observation.rs"]
mod observation;
#[path = "../../scope.rs"]
mod scope;
#[path = "../../ipc.rs"]
mod ipc;
#[path = "../../native.rs"]
mod native;
#[path = "../../process.rs"]
#[allow(dead_code)]
mod process;
#[path = "../../pty.rs"]
#[allow(dead_code)]
mod pty;
#[path = "../../random.rs"]
mod random;
#[path = "../../reactor.rs"]
#[allow(dead_code)]
mod reactor;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, IsTerminal, Read, Seek, SeekFrom, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    if std::env::args().nth(1).as_deref() == Some("bridge-data") {
        let mut args = std::env::args().skip(2);
        std::io::stdout().write_all(args.next().unwrap().as_bytes()).unwrap();
        assert!(args.next().is_none());
        std::process::exit(0);
    }
    if std::env::args().nth(1).as_deref() == Some("observer-sleeper") {
        loop { std::thread::sleep(std::time::Duration::from_millis(10)); }
    }
    if matches!(std::env::args().nth(1).as_deref(), Some("scope-carrier" | "runtime-carrier")) {
        let runtime = std::env::args().nth(1).as_deref() == Some("runtime-carrier");
        let mut command = std::process::Command::new("probe");
        command.arg("observer-sleeper").env_remove(if runtime { "HC_RUNTIME" } else { "HC_SCOPE" });
        let mut child = command.spawn().unwrap();
        println!("{}", child.id());
        let status = child.wait().unwrap();
        std::process::exit(status.code().unwrap_or(1));
    }
    if std::env::args().nth(1).as_deref() == Some("codec") {
        assert_eq!(std::env::var("EMPTY").unwrap(), "");
        assert_eq!(std::env::var("UNICODE").unwrap(), "niño");
        assert_eq!(std::env::var("Case").unwrap(), "upper");
        assert_eq!(std::env::var("case").unwrap(), "lower");
        assert_eq!(std::env::vars_os().count(), 4);
        println!("native codec child");
        std::process::exit(0);
    }
    if std::env::args().nth(1).as_deref() == Some("marker-crash") {
        let path = std::env::args().nth(2).unwrap();
        std::mem::forget(ipc::listen(std::path::Path::new(&path)).unwrap());
        std::process::exit(0);
    }
    if std::env::args().nth(1).as_deref() == Some("native-meta") {
        println!("PARENT={}", process::parent_pid());
        println!("BUILD={}", process::loaded_build_id().unwrap());
        std::process::exit(0);
    }
    if std::env::args().nth(1).as_deref() == Some("native-termination") {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            let end = process::termination();
            tokio::pin!(end);
            tokio::select! {
                () = &mut end => panic!("unsolicited native termination"),
                _ = tokio::time::sleep(std::time::Duration::from_millis(10)) => {}
            }
            println!("ready");
            end.await;
        });
        std::process::exit(7);
    }
    if matches!(
        std::env::args().nth(1).as_deref(),
        Some("foreign-listener" | "foreign-accept")
    ) {
        native::call(minik_abi::SET_IDENTITY, 321, 321, 0).unwrap();
        let path = std::path::Path::new("/tmp/hc-ipc-foreign");
        if std::env::args().nth(1).as_deref() == Some("foreign-accept") {
            let bound = ipc::AsyncListener::bind(path).unwrap();
            let mut listener = ipc::AsyncListener::serve(bound).unwrap();
            println!("foreign");
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            assert_eq!(
                runtime.block_on(listener.accept()).err().unwrap().kind(),
                ErrorKind::PermissionDenied
            );
            println!("rejected");
        } else {
            let _listener = ipc::listen(path).unwrap();
            println!("foreign");
            assert_eq!(std::io::stdin().read(&mut [0u8; 1]).unwrap(), 0);
        }
        std::process::exit(0);
    }
    if std::env::args().nth(1).as_deref() == Some("service-parent") {
        let mut command = std::process::Command::new("probe");
        command.arg("service-child").env("HC_SERVICE", "live");
        process::spawn_detached(
            command,
            files::private_file(std::path::Path::new("/tmp/hc-detached-native.log")).unwrap(),
            true,
        )
        .unwrap();
        std::process::exit(0);
    }
    if std::env::args().nth(1).as_deref() == Some("service-child") {
        assert_eq!(
            std::env::vars().collect::<std::collections::BTreeMap<_, _>>(),
            [("HC_SERVICE".into(), "live".into())].into()
        );
        let mut session = minik_abi::SessionInfo::default();
        native::call(
            minik_abi::PROCESS_SESSION,
            1,
            u64::from(std::process::id()),
            (&raw mut session) as u64,
        )
        .unwrap();
        assert_eq!(session.session, session.pid);
        assert_eq!(session.group, session.pid);
        assert_eq!(session.tty, 0);
        eprintln!("PID={}", session.pid);
        assert_eq!(std::io::stdin().read(&mut [0u8; 1]).unwrap(), 0);
        std::thread::sleep(std::time::Duration::from_millis(100));
        std::io::stdout().write_all(&vec![b'n'; 32768]).unwrap();
        eprintln!("MINIK_HERDR_SERVICE_READY");
        std::process::exit(0);
    }
    if std::env::args().nth(1).as_deref() == Some("foreign-file") {
        native::call(minik_abi::SET_IDENTITY, 321, 321, 0).unwrap();
        assert_eq!(files::user_id().unwrap(), 321);
        let mut file = files::private_file(std::path::Path::new("/tmp/hc-private-foreign/foreign")).unwrap();
        assert!(files::private_launch_file(&file, std::path::Path::new("/tmp/hc-private-foreign/foreign")).unwrap());
        file.write_all(b"foreign").unwrap();
        let directory = std::path::Path::new("/tmp/hc-private-foreign/user");
        files::private_dir(directory).unwrap();
        files::secure_state_dir(directory).unwrap();
        assert_eq!(files::secure_state_dir(directory.parent().unwrap()).unwrap_err().kind(), ErrorKind::PermissionDenied);
        std::process::exit(0);
    }
    if std::env::args().nth(1).as_deref() == Some("rng-unavailable") {
        random::try_random_bytes(&mut []).unwrap();
        getrandom::fill(&mut []).unwrap();
        let mut bytes = [0xa7u8; 513];
        assert_eq!(
            random::try_random_bytes(&mut bytes)
                .unwrap_err()
                .raw_os_error(),
            Some(minik_abi::UNAVAILABLE as i32)
        );
        assert_eq!(bytes, [0xa7; 513]);
        assert_eq!(
            getrandom::fill(&mut bytes).unwrap_err(),
            getrandom::Error::new_custom((-minik_abi::UNAVAILABLE) as u16)
        );
        println!("MINIK_HERDR_LOCAL_RANDOM_UNAVAILABLE no_fallback empty_ok");
        std::process::exit(0);
    }
    if std::env::args().any(|arg| arg == "abort") {
        let _bytes = vec![19u8; 16384];
        panic!("MINIK_HERDR_LOCAL_ABORT");
    }
    if std::env::args().nth(1).as_deref() == Some("console-child") {
        console_child();
    }
    if std::env::args().nth(1).as_deref() == Some("console-pipe") {
        let _raw = console::RawMode::try_enter().unwrap();
        assert!(!console::stdin().is_terminal());
        assert!(!console::stdout().is_terminal());
        assert_eq!(
            console::try_window_size().unwrap_err().raw_os_error(),
            Some(minik_abi::NOT_TTY as i32)
        );
        assert!(console::read_stdin(0).is_none());
        console::out(b"pipe\n");
        std::process::exit(0);
    }
    if std::env::args().nth(1).as_deref() == Some("process-child") {
        assert_eq!(
            std::env::args().skip(2).collect::<Vec<_>>(),
            ["a b", "", "line\nbreak", "a'b"]
        );
        let bytes = [b'o'; 768];
        for _ in 0..4 {
            std::io::stdout().write_all(&bytes).unwrap();
            std::io::stderr().write_all(&[b'e'; 768]).unwrap();
        }
        std::process::exit(7);
    }
    if std::env::args().nth(1).as_deref() == Some("process-high") {
        std::process::exit(255);
    }
    if std::env::args().nth(1).as_deref() == Some("process-profile") {
        let mut session = minik_abi::SessionInfo::default();
        native::call(
            minik_abi::PROCESS_SESSION,
            1,
            u64::from(std::process::id()),
            (&raw mut session) as u64,
        )
        .unwrap();
        assert_eq!(session.session, session.pid);
        assert_eq!(session.group, session.pid);
        assert_eq!(session.tty, 0);
        println!(
            "{}",
            native::call(minik_abi::VM_GET_LIMIT, 0, 0, 0).unwrap()
        );
        std::process::exit(0);
    }
    if std::env::args().nth(1).as_deref() == Some("process-context") {
        let mut session = minik_abi::SessionInfo::default();
        native::call(
            minik_abi::PROCESS_SESSION,
            1,
            u64::from(std::process::id()),
            (&raw mut session) as u64,
        )
        .unwrap();
        if std::env::args().nth(2).as_deref() == Some("detached") {
            assert_eq!(session.session, session.pid);
            assert_eq!(session.group, session.pid);
            assert_eq!(session.tty, 0);
        } else {
            let ids: Vec<u64> = std::env::args()
                .skip(3)
                .map(|id| id.parse().unwrap())
                .collect();
            assert_eq!(
                [session.session, session.group, session.tty],
                ids.as_slice()
            );
        }
        println!(
            "ENV={:?}",
            std::env::vars().collect::<std::collections::BTreeMap<_, _>>()
        );
        println!("CWD={}", std::env::current_dir().unwrap().display());
        println!("EXE={}", std::env::current_exe().unwrap().display());
        std::process::exit(0);
    }
    if std::env::args().nth(1).as_deref() == Some("process-many") {
        assert_eq!(std::env::args().skip(2).collect::<Vec<_>>(), vec!["x"; 17]);
        std::process::exit(0);
    }
    if std::env::args().nth(1).as_deref() == Some("process-idle") {
        loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    }
    if std::env::args().nth(1).as_deref() == Some("process-fault") {
        unsafe { core::arch::asm!("ud2", options(noreturn)) };
    }
    let fds = native::call(minik_abi::FD_COUNT, 0, 0, 0).unwrap();
    random::try_random_bytes(&mut []).unwrap();
    getrandom::fill(&mut []).unwrap();
    let mut random_bytes = [0u8; 1025];
    random::try_random_bytes(&mut random_bytes).unwrap();
    random::random_bytes(&mut random_bytes);
    getrandom::fill(&mut random_bytes).unwrap();
    let mut uninitialized = [std::mem::MaybeUninit::<u8>::uninit(); 513];
    getrandom::fill_uninit(&mut uninitialized).unwrap();
    println!("MINIK_HERDR_LOCAL_RANDOM native65 custom_getrandom chunks");
    native_metadata();
    shell_commands();
    native_bridge_environment();
    filesystem();
    private_files();
    environment_codec_hash();
    native_observation_scope();
    detached_service();
    async_exec();
    pipes_and_terminals();
    processes();
    half_close();
    ipc_namespace();
    holder_discovery();
    core_ipc();
    core_console();
    assert_eq!(native::call(minik_abi::FD_COUNT, 0, 0, 0).unwrap(), fds);
    println!("MINIK_HERDR_LOCAL_PASS");
    std::process::exit(0)
}

fn native_bridge_environment() {
    for line in ["", "niño 'quoted' | ; $(not-run)\n"] {
        let output = process::via_command("probe bridge-data", line).unwrap().output().unwrap();
        assert!(output.status.success(), "{:?}", output.stderr);
        assert_eq!(output.stdout, line.as_bytes());
        assert!(output.stderr.is_empty());
    }
    assert_eq!(process::check_via("probe; other").unwrap_err().kind(), ErrorKind::Unsupported);
    assert_eq!(process::check_via("").unwrap_err().kind(), ErrorKind::InvalidInput);
    let mut env = std::collections::BTreeMap::from([
        ("DISPLAY".into(), ":0.1".into()), ("XAUTHORITY".into(), "/tmp/authority".into()),
        ("WAYLAND_DISPLAY".into(), "wayland-0".into()), ("HC_SCOPE".into(), "scope".into()),
    ]);
    process::drop_unreachable_displays(&mut env);
    assert_eq!(env, std::collections::BTreeMap::from([("HC_SCOPE".into(), "scope".into())]));
    env.insert("DISPLAY".into(), "remote:2".into());
    process::drop_unreachable_displays(&mut env);
    assert_eq!(env["DISPLAY"], "remote:2");
    let path = std::path::Path::new("/tmp/hc-configured-identity");
    assert_eq!(files::identity_file(path).unwrap(), None);
    fs::write(path, b" configured-id\n").unwrap();
    assert_eq!(files::identity_file(path).unwrap().as_deref(), Some("configured-id"));
    fs::write(path, b" \n").unwrap();
    assert_eq!(files::identity_file(path).unwrap(), None);
    fs::write(path, b"\xff").unwrap();
    assert_eq!(files::identity_file(path).unwrap_err().kind(), ErrorKind::InvalidData);
    fs::write(path, b"bad\nidentity").unwrap();
    assert_eq!(files::identity_file(path).unwrap_err().kind(), ErrorKind::InvalidData);
    fs::remove_file(path).unwrap();
    println!("MINIK_HERDR_LOCAL_BRIDGE actual_command opaque_arg empty_quote_utf8 display_absence configured_identity");
}

fn native_observation_scope() {
    use std::io::BufRead;
    let directory = std::path::Path::new("/tmp/hc-observation");
    files::private_dir(directory).unwrap();
    let token = format!("{}-scope", observation::monotonic_ms().unwrap());
    let spawn = |role: &str, runtime: bool, value: &str| {
        let mut command = std::process::Command::new("probe");
        command.arg(role).arg("").arg("a b").arg("niño").current_dir(directory)
            .env("HC_SCOPE", value).env("EMPTY", "").stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
        if runtime { command.env("HC_RUNTIME", "1"); }
        command.spawn().unwrap()
    };
    let mut owned = spawn("scope-carrier", false, &token);
    let mut reader = std::io::BufReader::new(owned.stdout.take().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let descendant: u32 = line.trim().parse().unwrap();
    drop(reader);
    let mut protected = spawn("runtime-carrier", true, &token);
    let mut reader = std::io::BufReader::new(protected.stdout.take().unwrap());
    line.clear();
    reader.read_line(&mut line).unwrap();
    let protected_descendant: u32 = line.trim().parse().unwrap();
    drop(reader);
    let mut other = spawn("observer-sleeper", false, "another-scope");
    let mut info = minik_abi::ProcessSnapshot::default();
    observation::snapshot_pid(owned.id(), &mut info).unwrap();
    assert_eq!(info.parent, u64::from(std::process::id()));
    assert!(info.birth_ms <= info.observed_ms);
    let birth = info.birth_ms;
    assert_eq!(info.argv.iter().collect::<Vec<_>>(), ["probe", "scope-carrier", "", "a b", "niño"]);
    assert_eq!(info.environment.get("EMPTY"), Some(""));
    assert_eq!(info.environment.get("ABSENT"), None);
    assert_eq!(observation::cwd(&info).unwrap(), directory.to_str().unwrap());
    let boot = observation::boot_id().unwrap();
    assert_eq!(observation::boot_id().unwrap(), boot);
    let members = scope::members(std::slice::from_ref(&token)).unwrap();
    assert_eq!(members.iter().map(|member| member.pid).collect::<std::collections::HashSet<_>>(), std::collections::HashSet::from([owned.id(), descendant]));
    let moved = directory.with_extension("moved");
    fs::rename(directory, &moved).unwrap();
    observation::snapshot_pid(owned.id(), &mut info).unwrap();
    assert_eq!(info.birth_ms, birth);
    assert_eq!(observation::cwd(&info).unwrap(), moved.to_str().unwrap());
    scope::sweep(std::slice::from_ref(&token)).unwrap();
    assert_eq!(process::exit_signal(&owned.wait().unwrap()), Some(1));
    assert!(scope::members(std::slice::from_ref(&token)).unwrap().is_empty());
    observation::snapshot_pid(other.id(), &mut info).unwrap();
    observation::snapshot_pid(protected.id(), &mut info).unwrap();
    observation::snapshot_pid(protected_descendant, &mut info).unwrap();
    native::call(minik_abi::PROCESS_SIGNAL, u64::from(protected_descendant), minik_abi::SIGNAL_KILL, 0).unwrap();
    protected.wait().unwrap();
    other.kill().unwrap(); other.wait().unwrap();
    assert_eq!(observation::snapshot_pid(owned.id(), &mut info).unwrap_err().raw_os_error(), Some(minik_abi::NO_PROCESS as i32));
    fs::remove_dir(&moved).unwrap();
    println!("MINIK_HERDR_LOCAL_OBSERVE actual_argv_env_cwd birth_boot descendant_sweep runtime_protection rename");
}

fn environment_codec_hash() {
    let vars: Vec<(std::ffi::OsString, std::ffi::OsString)> = [
        ("EMPTY", ""), ("UNICODE", "niño"), ("Case", "upper"), ("case", "lower"),
    ].into_iter().map(|(key, value)| (key.into(), value.into())).collect();
    let mut bytes = Vec::new();
    env_codec::serialize(&vars, &mut serde_json::Serializer::new(&mut bytes)).unwrap();
    let path = std::path::Path::new("/tmp/hc-env-codec");
    let mut file = files::private_file(path).unwrap();
    file.write_all(&bytes).unwrap();
    drop(file);
    let saved = fs::read(path).unwrap();
    let mut reader = serde_json::Deserializer::from_slice(&saved);
    let restored = env_codec::deserialize(&mut reader).unwrap();
    reader.end().unwrap();
    assert_eq!(restored, vars);
    let mut child = std::process::Command::new("probe");
    child.arg("codec").env_clear().envs(restored);
    let output = child.output().unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"native codec child\n");
    fs::remove_file(path).unwrap();
    let mut file = files::private_file(path).unwrap();
    assert_eq!(files::sha256_file(path).unwrap(), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    let payload: Vec<u8> = (0..minik_abi::FILE_CAPACITY).map(|n| (n % 251) as u8).collect();
    file.write_all(&payload).unwrap();
    drop(file);
    assert_eq!(files::sha256_file(path).unwrap(), "d67c656e01756650d77717b0839985a056ec28ffe174601d690fc407a2ceffca");
    fs::remove_file(path).unwrap();
    assert_eq!(files::sha256_file(path).unwrap_err().kind(), ErrorKind::NotFound);
    let executable = std::env::current_exe().unwrap();
    assert!(fs::metadata(&executable).unwrap().len() > 20000);
    assert_eq!(files::sha256_file(&executable).unwrap(), process::loaded_build_id().unwrap().strip_prefix("elf-sha256:").unwrap());
    println!("MINIK_HERDR_LOCAL_CODEC utf8 empty case actual_child sha256_elf ram4096 empty_digest io_errors");
}

fn holder_discovery() {
    let directory = std::path::Path::new("/tmp/hc-marker-native");
    files::private_dir(directory).unwrap();
    let runtime = directory.join("runtime");
    files::private_dir(&runtime).unwrap();
    let previous_runtime = std::env::var_os("XDG_RUNTIME_DIR");
    unsafe { std::env::set_var("XDG_RUNTIME_DIR", &runtime); }
    assert_eq!(endpoint::endpoints(directory).unwrap().0, runtime.join("herdr-core"));
    unsafe { std::env::remove_var("XDG_RUNTIME_DIR"); }
    let mut caller = minik_abi::Identity::default();
    native::call(minik_abi::IDENTITY, (&raw mut caller) as u64, 0, 0).unwrap();
    let default_runtime = std::path::PathBuf::from(format!("/run/user/{}", caller.uid));
    let expected = if default_runtime.is_dir() { default_runtime.join("herdr-core") } else { directory.to_path_buf() };
    assert_eq!(endpoint::endpoints(directory).unwrap().0, expected);
    if let Some(previous) = previous_runtime { unsafe { std::env::set_var("XDG_RUNTIME_DIR", previous); } }
    fs::remove_dir(&runtime).unwrap();
    let longest = directory.join(format!("{}.sock", "s".repeat(26)));
    endpoint::check_socket(&longest, 8).unwrap();
    let holder = longest.with_extension("holder.sock");
    let generation47 = std::path::PathBuf::from(format!("{}.00000000.sock", holder.to_str().unwrap().strip_suffix(".sock").unwrap()));
    assert_eq!(generation47.file_name().unwrap().len(), 47);
    let maximum_listener = ipc::listen(&generation47).unwrap();
    drop(maximum_listener);
    assert!(!generation47.try_exists().unwrap());
    assert_eq!(endpoint::check_socket(&directory.join(format!("{}.sock", "s".repeat(27))), 8).unwrap_err().kind(), ErrorKind::InvalidInput);
    assert_eq!(endpoint::check_socket(std::path::Path::new("bad\0.sock"), 8).unwrap_err().kind(), ErrorKind::InvalidInput);
    let legacy = directory.join("default.holder.sock");
    let generation = directory.join("default.holder.abcd1234.sock");
    let prefix = format!("{}/default.holder.", directory.display());
    let unpublished = endpoint::Marker::reserve(&legacy).unwrap();
    assert!(endpoint::holder_endpoints(&legacy, &prefix).unwrap().is_empty());
    assert!(!legacy.try_exists().unwrap());
    assert_eq!(ipc::connect(&legacy).err().unwrap().kind(), ErrorKind::NotFound);
    drop(unpublished);
    let first = ipc::listen(&legacy).unwrap();
    let second = ipc::listen(&generation).unwrap();
    assert_eq!(
        endpoint::holder_endpoints(&legacy, &prefix).unwrap(),
        [generation.clone(), legacy.clone()]
    );
    let mut client = ipc::connect(&generation).unwrap();
    let mut server = second.incoming().next().unwrap().unwrap();
    client.write_all(b"actual binding").unwrap();
    let mut bytes = [0u8; 14];
    server.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"actual binding");
    drop(client); drop(server);
    ipc::remove_endpoint(&generation);
    assert!(generation.is_file());
    drop(second);
    assert!(!generation.try_exists().unwrap());
    drop(first);
    assert!(endpoint::holder_endpoints(&legacy, &prefix).unwrap().is_empty());
    let stale = directory.join("default.holder.ffffffff.sock");
    assert!(std::process::Command::new("probe").arg("marker-crash").arg(&stale).output().unwrap().status.success());
    assert_eq!(ipc::connect(&stale).err().unwrap().kind(), ErrorKind::NotFound);
    let revived = ipc::listen(&stale).unwrap();
    assert_eq!(endpoint::holder_endpoints(&legacy, &prefix).unwrap().as_slice(), std::slice::from_ref(&stale));
    drop(revived);
    assert!(!stale.try_exists().unwrap());
    let protected = ipc::listen(&legacy).unwrap();
    let displaced = directory.join("displaced");
    fs::rename(&legacy, &displaced).unwrap();
    fs::write(&legacy, b"replacement data").unwrap();
    drop(protected);
    assert_eq!(fs::read(&legacy).unwrap(), b"replacement data");
    fs::remove_file(&legacy).unwrap();
    fs::remove_file(&displaced).unwrap();
    let mut full = Vec::new();
    while native::call(minik_abi::FD_COUNT, 0, 0, 0).unwrap() < 15 {
        full.push(native::Fd(native::call(minik_abi::FD_NULL, minik_abi::OPEN_READ, 0, 0).unwrap() as u64));
    }
    assert_eq!(ipc::listen(&legacy).err().unwrap().raw_os_error(), Some(minik_abi::NO_FDS as i32));
    drop(full);
    assert!(!legacy.try_exists().unwrap());
    fs::remove_dir(directory).unwrap();
    println!("MINIK_HERDR_LOCAL_HOLDERS real_markers sorted bind fd_lock stale_rebind replacement_guard rollback atomic_publish");
}

fn native_metadata() {
    use std::process::{Command, Stdio};
    let build = process::loaded_build_id().unwrap();
    println!("MINIK_HERDR_LOCAL_BUILD {build}");
    let output = Command::new("probe").arg("native-meta").output().unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("PARENT={}\nBUILD={build}\n", std::process::id())
    );
    let mut child = Command::new("probe")
        .arg("native-termination")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut output = child.stdout.take().unwrap();
    let mut ready = [0u8; 6];
    output.read_exact(&mut ready).unwrap();
    assert_eq!(&ready, b"ready\n");
    native::call(
        minik_abi::PROCESS_SIGNAL,
        u64::from(child.id()),
        minik_abi::SIGNAL_TERM,
        0,
    )
    .unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(7));
    println!("MINIK_HERDR_LOCAL_METADATA actual_parent loaded_elf_hash graceful_term");
}

fn async_exec() {
    use async_process::{Command, ExecGroup};
    use std::process::Stdio;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let fds = native::call(minik_abi::FD_COUNT, 0, 0, 0).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    runtime.block_on(async {
        let mut command = Command::new("sh");
        command
            .args(["-c", "cat | cat"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        async_process::exec_group(&mut command);
        let mut child = command.spawn().unwrap();
        let group = ExecGroup::new(&child).unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let data: Vec<u8> = (0..16384).map(|i| (i % 251) as u8).collect();
        let mut output = Vec::new();
        let mut errors = Vec::new();
        let send = async {
            stdin.write_all(&data).await.unwrap();
            stdin.shutdown().await.unwrap();
        };
        let read = stdout.read_to_end(&mut output);
        let error = stderr.read_to_end(&mut errors);
        let wait = async {
            async_process::exited(&mut child).await;
            assert!(child.id().is_some());
            group.end();
            group.kill();
            assert!(child.wait().await.unwrap().success());
            assert_eq!(child.id(), None);
            assert!(child.wait().await.unwrap().success());
        };
        let (_, out, err, _) = tokio::join!(send, read, error, wait);
        out.unwrap();
        err.unwrap();
        assert_eq!(output, data);
        assert!(errors.is_empty());
        drop(stdin);
        drop(stdout);
        drop(stderr);
        drop(child);
        let mut command = Command::new("probe");
        command
            .args(["process-high"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        async_process::exec_group(&mut command);
        let mut child = command.spawn().unwrap();
        assert_eq!(child.wait().await.unwrap().code(), Some(255));
        drop(child);
        let mut command = Command::new("probe");
        command.args(["process-idle"]).kill_on_drop(true);
        async_process::exec_group(&mut command);
        let mut child = command.spawn().unwrap();
        let group = ExecGroup::new(&child).unwrap();
        group.kill();
        assert_eq!(child.wait().await.unwrap().native_signal(), Some(9));
        drop(child);
        let mut child = command.spawn().unwrap();
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(15), child.wait())
                .await
                .is_err()
        );
        child.start_kill().unwrap();
        assert_eq!(child.wait().await.unwrap().native_signal(), Some(9));
        drop(child);
        drop(command.spawn().unwrap());
        let mut missing = Command::new("no-such-native-exec");
        assert_eq!(missing.spawn().err().unwrap().kind(), ErrorKind::NotFound);
        let mut unowned = Command::new("probe");
        unowned.kill_on_drop(false);
        assert_eq!(
            unowned.spawn().err().unwrap().kind(),
            ErrorKind::Unsupported
        );
    });
    drop(runtime);
    assert_eq!(native::call(minik_abi::FD_COUNT, 0, 0, 0).unwrap(), fds);
    println!("MINIK_HERDR_LOCAL_EXEC async16k nonreaping_exit wait255 groupkill cancel_cleanup");
}

fn ipc_namespace() {
    use std::process::{Command, Stdio};
    let path = std::path::Path::new("/tmp/hc-ipc-data");
    fs::write(path, b"not an endpoint").unwrap();
    assert_eq!(
        ipc::listen(path).err().unwrap().kind(),
        ErrorKind::AlreadyExists
    );
    assert_eq!(
        ipc::AsyncListener::bind(path).err().unwrap().kind(),
        ErrorKind::AlreadyExists
    );
    ipc::remove_endpoint(path);
    assert_eq!(fs::read(path).unwrap(), b"not an endpoint");
    fs::remove_file(path).unwrap();
    for name in [
        "".to_string(),
        "bad\0name".to_string(),
        "x".repeat(minik_abi::MAX_PATH + 1),
    ] {
        assert_eq!(
            ipc::listen(std::path::Path::new(&name))
                .err()
                .unwrap()
                .kind(),
            ErrorKind::InvalidInput
        );
        assert_eq!(
            ipc::connect(std::path::Path::new(&name))
                .err()
                .unwrap()
                .kind(),
            ErrorKind::InvalidInput
        );
    }
    let boundary = format!(
        "/tmp/{}/{}/{}",
        "x".repeat(40),
        "y".repeat(40),
        "z".repeat(41)
    );
    assert_eq!(boundary.len(), minik_abi::MAX_PATH);
    let path = std::path::Path::new(&boundary);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let listener = ipc::listen(path).unwrap();
    assert!(path.is_file());
    ipc::remove_endpoint(path);
    assert_eq!(
        ipc::listen(path).err().unwrap().kind(),
        ErrorKind::WouldBlock
    );
    let client = ipc::connect(path).unwrap();
    let server = listener.incoming().next().unwrap().unwrap();
    drop(client);
    drop(server);
    drop(listener);
    drop(ipc::listen(path).unwrap());
    fs::remove_dir_all(path.parent().unwrap().parent().unwrap()).unwrap();
    let path = std::path::Path::new("/tmp/hc-ipc-foreign");
    for role in ["foreign-listener", "foreign-accept"] {
        let mut child = Command::new("probe")
            .arg(role)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut output = child.stdout.take().unwrap();
        let mut ready = [0u8; 8];
        output.read_exact(&mut ready).unwrap();
        assert_eq!(&ready, b"foreign\n");
        let raw = if role == "foreign-listener" {
            assert_eq!(
                ipc::connect(path).err().unwrap().kind(),
                ErrorKind::PermissionDenied
            );
            None
        } else {
            let text = path.to_str().unwrap();
            Some(native::Fd(
                native::call(
                    minik_abi::LOCAL_CONNECT,
                    text.as_ptr() as u64,
                    text.len() as u64,
                    0,
                )
                .unwrap() as u64,
            ))
        };
        drop(child.stdin.take());
        if raw.is_some() {
            let mut rejected = [0u8; 9];
            output.read_exact(&mut rejected).unwrap();
            assert_eq!(&rejected, b"rejected\n");
        }
        assert!(child.wait().unwrap().success());
        drop(raw);
    }
    println!("MINIK_HERDR_LOCAL_NAMESPACE no_file_deletion fd_lifetime exact128 peer_uid");
}

fn detached_service() {
    let path = std::path::Path::new("/tmp/hc-detached-native.log");
    for orphan in [true, false] {
        if orphan {
            let output = std::process::Command::new("probe")
                .arg("service-parent")
                .output()
                .unwrap();
            assert!(output.status.success());
            assert!(output.stdout.is_empty());
            assert!(output.stderr.is_empty());
        } else {
            let mut command = std::process::Command::new("probe");
            command.arg("service-child").env("HC_SERVICE", "live");
            process::spawn_detached(command, files::private_file(path).unwrap(), true).unwrap();
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let pid: u64 = loop {
            let log = fs::read_to_string(path).unwrap();
            if log.ends_with("\nMINIK_HERDR_SERVICE_READY\n") {
                let pid = log.lines().next().unwrap().strip_prefix("PID=").unwrap();
                break pid.parse().unwrap();
            }
            assert!(std::time::Instant::now() < deadline, "{log}");
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        loop {
            let mut found = false;
            for index in 0.. {
                let mut info = minik_abi::ProcessInfo::EMPTY;
                if native::call(minik_abi::PROCESS_INFO, index, (&raw mut info) as u64, 0).unwrap()
                    == 0
                {
                    break;
                }
                found |= info.pid == pid;
            }
            if !found {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "service {pid} was not reaped"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        fs::remove_file(path).unwrap();
    }
    let fds = native::call(minik_abi::FD_COUNT, 0, 0, 0).unwrap();
    assert_eq!(
        process::spawn_detached(
            std::process::Command::new("no-such-native-service"),
            files::private_file(path).unwrap(),
            true,
        )
        .unwrap_err()
        .kind(),
        ErrorKind::NotFound
    );
    assert_eq!(native::call(minik_abi::FD_COUNT, 0, 0, 0).unwrap(), fds);
    assert!(fs::read(path).unwrap().is_empty());
    fs::remove_file(path).unwrap();
    println!("MINIK_HERDR_LOCAL_SERVICE orphan_session null_stdio clean_env reaper_cleanup");
}

fn shell_commands() {
    use std::process::{Command, Stdio};
    let fds = native::call(minik_abi::FD_COUNT, 0, 0, 0).unwrap();
    let cwd = std::env::current_dir().unwrap();
    for (command, status, stdout) in [
        ("", 0, "".as_bytes()),
        ("pwd", 0, "/tmp\n".as_bytes()),
        ("echo alpha  β", 0, "alpha  β\n".as_bytes()),
        ("exit 7", 7, "".as_bytes()),
        ("exit 255", 255, "".as_bytes()),
        (
            "cat | probe process-high",
            255,
            "sh: exit status 255\n".as_bytes(),
        ),
    ] {
        let output = Command::new("/bin/sh")
            .args(["-c", command])
            .current_dir("/tmp")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{command}");
        assert_eq!(output.stdout, stdout, "{command}");
        assert!(output.stderr.is_empty());
    }
    let mut child = Command::new("sh")
        .args(["-c", "cat | cat"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let bytes: Vec<u8> = (0..512).map(|index| (index % 256) as u8).collect();
    child.stdin.take().unwrap().write_all(&bytes).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, bytes);
    assert!(output.stderr.is_empty());
    for command in [
        "no-such-native-command",
        "cat &",
        "terminal raw",
        "exit 256",
    ] {
        let output = Command::new("sh").args(["-c", command]).output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{command}");
        assert!(
            String::from_utf8(output.stdout)
                .unwrap()
                .contains("sh: command:")
        );
    }
    let output = Command::new("sh").arg("-c").output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("sh: usage:")
    );
    let (terminal, mut child) = pty::spawn_pty(
        &["sh".into(), "-c".into(), "echo shell".into()],
        &std::collections::BTreeMap::new(),
        "/tmp",
        73,
        19,
    )
    .unwrap();
    let mut output = Vec::new();
    terminal.reader().unwrap().read_to_end(&mut output).unwrap();
    assert_eq!(output, b"shell\r\n");
    assert!(terminal.termios().unwrap() == minik_abi::Termios::COOKED);
    assert_eq!(pty::wait(&mut child).unwrap(), (Some(0), None));
    drop(terminal);
    assert_eq!(std::env::current_dir().unwrap(), cwd);
    assert_eq!(native::call(minik_abi::FD_COUNT, 0, 0, 0).unwrap(), fds);
    println!(
        "MINIK_HERDR_LOCAL_SHELL command_mode counted_utf8 empty pipe binary tail_status no_prompt tty_preserved"
    );
}

fn console_child() -> ! {
    use minik_abi as abi;
    let mut original = abi::Termios::default();
    native::call(abi::TTY_GET, 0, (&raw mut original) as u64, 0).unwrap();
    let flags = native::call(abi::FD_FLAGS, 0, 0, 0).unwrap();
    assert!(original == abi::Termios::COOKED);
    {
        let _raw = console::RawMode::enter();
        let mut current = abi::Termios::default();
        native::call(abi::TTY_GET, 0, (&raw mut current) as u64, 0).unwrap();
        assert!(current == abi::Termios::RAW);
        assert!(console::stdin().is_terminal());
        assert!(console::stdout().is_terminal());
        assert_eq!(console::window_size(), (73, 19));
        assert!(console::read_stdin(0).unwrap().is_empty());
        assert_eq!(
            console::try_read_stdin(-2).unwrap_err().kind(),
            ErrorKind::InvalidInput
        );
        console::out(b"console ready\n");
        let mut input = Vec::new();
        while input.len() < 7 {
            let bytes = console::read_stdin(2000).expect("console closed");
            assert!(!bytes.is_empty(), "console input timed out");
            input.extend_from_slice(&bytes);
        }
        assert_eq!(input, b"a\0\x03\x1b[DX");
    }
    let mut restored = abi::Termios::default();
    native::call(abi::TTY_GET, 0, (&raw mut restored) as u64, 0).unwrap();
    assert!(restored == original);
    assert_eq!(native::call(abi::FD_FLAGS, 0, 0, 0).unwrap(), flags);
    console::catch_termination();
    assert!(!console::terminated());
    console::out(b"console restored; termination ready\n");
    assert!(console::read_stdin(2000).unwrap().is_empty());
    assert!(console::terminated());
    console::out(b"console terminated\n");
    std::process::exit(7)
}

fn core_console() {
    fn until(reader: &mut pty::PtyIo, output: &mut Vec<u8>, marker: &[u8]) {
        while !output.windows(marker.len()).any(|bytes| bytes == marker) {
            let mut bytes = [0u8; 256];
            let count = reader.read(&mut bytes).unwrap();
            assert_ne!(count, 0, "console child closed before marker");
            output.extend_from_slice(&bytes[..count]);
        }
    }
    let (terminal, mut child) = pty::spawn_pty(
        &["probe".into(), "console-child".into()],
        &std::env::vars().collect(),
        "/tmp",
        73,
        19,
    )
    .unwrap();
    let mut reader = terminal.reader().unwrap();
    let mut writer = terminal.writer().unwrap();
    let mut output = Vec::new();
    until(&mut reader, &mut output, b"console ready\n");
    writer.write_all(b"a\0\x03\x1b[DX").unwrap();
    until(&mut reader, &mut output, b"termination ready");
    terminal
        .signal(child.id(), minik_abi::SIGNAL_TERM as i32)
        .unwrap();
    until(&mut reader, &mut output, b"console terminated");
    assert_eq!(pty::wait(&mut child).unwrap(), (Some(7), None));
    let output = std::process::Command::new("probe")
        .arg("console-pipe")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"pipe\n");
    let (terminal, mut child) = pty::spawn_pty(
        &["probe".into(), "process-idle".into()],
        &std::env::vars().collect(),
        "/tmp",
        80,
        24,
    )
    .unwrap();
    assert_eq!(
        terminal.hang_up(0, true).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
    terminal.hang_up(child.id(), false).unwrap();
    assert!(child.session().is_ok());
    terminal.hang_up(child.id(), true).unwrap();
    assert_eq!(pty::wait(&mut child).unwrap(), (None, Some(1)));
    println!("MINIK_HERDR_LOCAL_CONSOLE raw bytes geometry restore notifications pipe");
}

fn core_ipc() {
    use std::time::Duration;
    let (mut a, mut b) = ipc::Stream::pair().unwrap();
    assert!(a.supports_half_close());
    assert_eq!(
        a.set_write_timeout(Some(Duration::ZERO))
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidInput
    );
    a.set_read_timeout(Some(Duration::from_millis(20))).unwrap();
    let mut clone = a.try_clone().unwrap();
    assert_eq!(
        clone.read(&mut [0; 1]).unwrap_err().kind(),
        ErrorKind::TimedOut
    );
    drop(clone);
    a.set_read_timeout(None).unwrap();
    let writer = std::thread::spawn(move || {
        b.write_all(&vec![b'x'; 5000]).unwrap();
        b.shutdown(std::net::Shutdown::Write).unwrap();
        let mut reply = Vec::new();
        b.read_to_end(&mut reply).unwrap();
        assert_eq!(reply, b"reverse");
    });
    let mut bytes = Vec::new();
    a.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, vec![b'x'; 5000]);
    a.write_all(b"reverse").unwrap();
    a.shutdown(std::net::Shutdown::Write).unwrap();
    writer.join().unwrap();
    drop(a);

    let path = std::path::PathBuf::from(format!("/tmp/hc-ipc-{}", std::process::id()));
    let listener = ipc::listen(&path).unwrap();
    let server = std::thread::spawn(move || {
        let mut stream = listener.incoming().next().unwrap().unwrap();
        let mut request = [0; 4];
        stream.read_exact(&mut request).unwrap();
        assert_eq!(&request, b"sync");
        stream.write_all(b"ok").unwrap();
        stream.shutdown(std::net::Shutdown::Write).unwrap();
    });
    let mut client = ipc::connect(&path).unwrap();
    client.write_all(b"sync").unwrap();
    let mut reply = Vec::new();
    client.read_to_end(&mut reply).unwrap();
    assert_eq!(reply, b"ok");
    drop(client);
    server.join().unwrap();
    ipc::remove_endpoint(&path);

    let bound = ipc::AsyncListener::bind(&path).unwrap();
    let mut listener = ipc::AsyncListener::serve(bound).unwrap();
    let client_path = path.clone();
    let client = std::thread::spawn(move || {
        let mut stream = ipc::connect(&client_path).unwrap();
        stream.write_all(&vec![b'a'; 5000]).unwrap();
        stream.shutdown(std::net::Shutdown::Write).unwrap();
        let mut reply = Vec::new();
        stream.read_to_end(&mut reply).unwrap();
        assert_eq!(reply, b"owned writer");
        stream.shutdown(std::net::Shutdown::Read).unwrap();
    });
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_stack_size(64 * 1024)
        .enable_time()
        .build()
        .unwrap();
    runtime.block_on(async {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (mut read, mut write) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        read.read_to_end(&mut request).await.unwrap();
        assert_eq!(request, vec![b'a'; 5000]);
        write.write_all(b"owned writer").await.unwrap();
        drop(write);
        ipc::reply_closed(&read).await;
    });
    client.join().unwrap();
    drop(listener);
    drop(runtime);
    ipc::remove_endpoint(&path);
    println!("MINIK_HERDR_LOCAL_IPC");
}

fn pipes_and_terminals() {
    let (mut read, write) = std::io::pipe().unwrap();
    let mut clone = write.try_clone().unwrap();
    drop(write);
    let worker = std::thread::spawn(move || clone.write_all(&vec![b'p'; 5000]).unwrap());
    let mut bytes = Vec::new();
    read.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, vec![b'p'; 5000]);
    worker.join().unwrap();
    drop(read);
    let mut pair = minik_abi::PtyPair::default();
    native::call(minik_abi::PTY_OPEN, (&raw mut pair) as u64, 0, 0).unwrap();
    let master = native::Fd(pair.master);
    let slave = native::Fd(pair.slave);
    assert!(unsafe { BorrowedFd::borrow_raw(master.0 as i32) }.is_terminal());
    assert!(unsafe { BorrowedFd::borrow_raw(slave.0 as i32) }.is_terminal());
    println!("MINIK_HERDR_LOCAL_PIPE_TTY");
}

fn processes() {
    use std::process::{Command, Stdio};
    let output = Command::new("probe")
        .args(["process-child", "a b", "", "line\nbreak", "a'b"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(7));
    assert!(!output.status.success());
    assert_eq!(output.stdout, vec![b'o'; 3072]);
    assert_eq!(output.stderr, vec![b'e'; 3072]);
    let status = Command::new("probe").arg("process-high").status().unwrap();
    assert_eq!(status.code(), Some(255));
    assert_eq!(
        Command::new("probe")
            .arg("process-high")
            .arg("x".repeat(237))
            .status()
            .unwrap()
            .code(),
        Some(255)
    );
    let error = Command::new("probe")
        .arg("process-high")
        .arg("x".repeat(238))
        .spawn()
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
    assert!(error.to_string().contains("legacy command"));
    fs::write("/tmp/hc-native-cat", b"legacy argv\n").unwrap();
    let output = Command::new("cat")
        .arg("/tmp/hc-native-cat")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"legacy argv\n");
    fs::remove_file("/tmp/hc-native-cat").unwrap();
    assert!(
        Command::new("probe")
            .arg("process-many")
            .args(["x"; 17])
            .status()
            .unwrap()
            .success()
    );
    let status = Command::new("probe").arg("process-fault").status().unwrap();
    assert_eq!(status.code(), None);
    assert_eq!(status.native_signal(), None);
    assert!(status.to_string().contains("x86 exception: 6"));
    let mut child = Command::new("probe").arg("process-idle").spawn().unwrap();
    assert_eq!(child.try_wait().unwrap_err().kind(), ErrorKind::Unsupported);
    child.kill().unwrap();
    let status = child.wait().unwrap();
    assert_eq!(status.code(), None);
    assert!(status.to_string().contains("signal: 9"));
    assert_eq!(status.native_signal(), Some(9));
    assert_eq!(child.wait().unwrap(), status);
    assert_eq!(child.try_wait().unwrap(), Some(status));
    child.kill().unwrap();
    process_contexts();
    let discarded = Command::new("probe")
        .args(["process-child", "a b", "", "line\nbreak", "a'b"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(discarded.status.code(), Some(7));
    assert!(discarded.stdout.is_empty() && discarded.stderr.is_empty());
    assert_eq!(
        Command::new("probe")
            .arg("x".repeat(256))
            .spawn()
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidInput
    );
    assert_eq!(
        Command::new("probe")
            .args([""; 128])
            .spawn()
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidInput
    );
    for _ in 0..20 {
        assert!(
            Command::new("hc-definitely-missing")
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .is_err()
        );
    }

    fn process_contexts() {
        use std::collections::BTreeMap;
        use std::process::Command;
        let original = std::env::current_dir().unwrap();
        fs::create_dir_all("/tmp/hc-cwd/nested").unwrap();
        std::env::set_current_dir("/tmp/hc-cwd/nested").unwrap();
        let parent_dir = std::env::current_dir().unwrap();
        let parent_env: BTreeMap<_, _> = std::env::vars().collect();
        let mut session = minik_abi::SessionInfo::default();
        native::call(
            minik_abi::PROCESS_SESSION,
            1,
            u64::from(std::process::id()),
            (&raw mut session) as u64,
        )
        .unwrap();
        let ids = [
            session.session.to_string(),
            session.group.to_string(),
            session.tty.to_string(),
        ];
        let mut expected = parent_env.clone();
        expected.insert("HC_NATIVE".into(), "child".into());
        expected.insert("EMPTY".into(), String::new());
        let removed = parent_env
            .keys()
            .next()
            .map(String::as_str)
            .unwrap_or("ABSENT");
        expected.remove(removed);
        let output = Command::new("../bin/probe")
            .args(["process-context", "inherited"])
            .args(&ids)
            .env("HC_NATIVE", "child")
            .env("EMPTY", "")
            .env_remove(removed)
            .current_dir("/tmp")
            .new_session(true)
            .new_session(false)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(
            output.stdout,
            format!("ENV={expected:?}\nCWD=/tmp\nEXE=/bin/probe\n").as_bytes()
        );
        let replacement: BTreeMap<_, _> = [
            ("HC_NATIVE".to_string(), "child".to_string()),
            ("EMPTY".to_string(), String::new()),
        ]
        .into();
        let output = Command::new("../bin/probe")
            .args(["process-context", "detached"])
            .env_clear()
            .env("REMOVED", "before")
            .env_remove("REMOVED")
            .envs(&replacement)
            .current_dir("/tmp")
            .new_session(true)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(
            output.stdout,
            format!("ENV={replacement:?}\nCWD=/tmp\nEXE=/bin/probe\n").as_bytes()
        );
        for (case, quota) in [(0, 2048), (1, 2048), (2, 512), (3, 2048), (4, 512)] {
            let mut command = Command::new("probe");
            command.arg("process-profile");
            match case {
                0 => command.large_native(true).new_session(true),
                1 => command.new_session(true).large_native(true),
                2 => command
                    .new_session(true)
                    .large_native(true)
                    .large_native(false),
                3 => command
                    .large_native(true)
                    .new_session(true)
                    .new_session(false)
                    .new_session(true),
                _ => command.new_session(true),
            };
            let output = command.output().unwrap();
            assert!(output.status.success());
            assert_eq!(output.stdout, format!("{quota}\n").as_bytes());
        }
        let oversized: BTreeMap<_, _> = (0..17)
            .map(|n| (format!("KEY{n}"), "v".to_string()))
            .collect();
        assert_eq!(
            Command::new("probe")
                .env_clear()
                .envs(oversized)
                .spawn()
                .unwrap_err()
                .kind(),
            ErrorKind::InvalidInput
        );
        assert_eq!(
            Command::new("probe")
                .current_dir("/tmp/hc-missing")
                .output()
                .unwrap_err()
                .kind(),
            ErrorKind::NotFound
        );
        assert_eq!(std::env::current_dir().unwrap(), parent_dir);
        assert_eq!(std::env::vars().collect::<BTreeMap<_, _>>(), parent_env);
        std::env::set_current_dir(original).unwrap();
        fs::remove_dir("/tmp/hc-cwd/nested").unwrap();
        fs::remove_dir("/tmp/hc-cwd").unwrap();
        println!(
            "MINIK_HERDR_LOCAL_GENERIC env clear unset cwd relative_exec session no_parent_mutation"
        );
    }
    println!(
        "MINIK_HERDR_LOCAL_PROCESS argv pipes readiness status failed_spawn=20 explicit_unsupported"
    );
    let (terminal, mut child) = pty::spawn_pty(
        &["probe".into(), "process-idle".into()],
        &std::collections::BTreeMap::new(),
        "/",
        80,
        24,
    )
    .unwrap();
    terminal
        .signal(child.id(), minik_abi::SIGNAL_TERM as i32)
        .unwrap();
    assert_eq!(pty::wait(&mut child).unwrap(), (None, Some(15)));
    assert_eq!(pty::wait(&mut child).unwrap(), (None, Some(15)));
}

fn half_close() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let reactor = reactor::Reactor::new().unwrap();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_stack_size(64 * 1024)
        .enable_time()
        .build()
        .unwrap();
    runtime.block_on(async {
        let (mut left, mut right) = reactor.pair().unwrap();
        let send = async {
            left.write_all(&vec![b'l'; 8192]).await.unwrap();
            left.shutdown().await.unwrap();
            let mut reply = Vec::new();
            left.read_to_end(&mut reply).await.unwrap();
            assert_eq!(reply, vec![b'r'; 8192]);
        };
        let receive = async {
            let mut bytes = Vec::new();
            right.read_to_end(&mut bytes).await.unwrap();
            assert_eq!(bytes, vec![b'l'; 8192]);
            right.write_all(&vec![b'r'; 8192]).await.unwrap();
            right.shutdown().await.unwrap();
        };
        tokio::join!(send, receive);
    });
    drop(runtime);
    drop(reactor);
    println!("MINIK_HERDR_LOCAL_HALF_CLOSE drain eof reverse_write typed_wait");
}

fn private_files() {
    use std::path::Path;
    let root = Path::new("/tmp/hc-private-native");
    let nested = root.join("one/two");
    files::private_dir(&nested).unwrap();
    for path in [root.to_path_buf(), root.join("one"), nested.clone()] {
        let text = path.to_str().unwrap();
        let fd = native::call4(
            minik_abi::FD_OPEN,
            text.as_ptr() as u64,
            text.len() as u64,
            minik_abi::OPEN_READ | minik_abi::OPEN_DIRECTORY,
            0,
        )
        .unwrap();
        let mut stat = minik_abi::FileStat::default();
        native::call(minik_abi::FSTAT, fd as u64, (&raw mut stat) as u64, 0).unwrap();
        assert_eq!(stat.mode, 0o700);
        assert_eq!(stat.kind, 1);
        files::secure_state_dir(&path).unwrap();
        if path == nested {
            native::call(minik_abi::FD_CHMOD, fd as u64, 0o755, 0).unwrap();
            files::private_dir(&nested).unwrap();
            native::call(minik_abi::FSTAT, fd as u64, (&raw mut stat) as u64, 0).unwrap();
            assert_eq!(stat.mode, 0o755);
            assert_eq!(files::secure_state_dir(&nested).unwrap_err().kind(), ErrorKind::PermissionDenied);
            files::tighten_private_dir(&nested).unwrap();
            native::call(minik_abi::FSTAT, fd as u64, (&raw mut stat) as u64, 0).unwrap();
            assert_eq!(stat.mode, 0o700);
            files::secure_state_dir(&nested).unwrap();
        }
        native::call(minik_abi::FD_CLOSE, fd as u64, 0, 0).unwrap();
    }
    let directory = File::open(&nested).unwrap_err();
    assert_eq!(directory.kind(), ErrorKind::IsADirectory);
    let mut file = files::private_file(&nested.join("state")).unwrap();
    let mut stat = minik_abi::FileStat::default();
    native::call(
        minik_abi::FSTAT,
        std::os::fd::AsRawFd::as_raw_fd(&file) as u64,
        (&raw mut stat) as u64,
        0,
    )
    .unwrap();
    assert_eq!(stat.mode, 0o600);
    assert!(files::private_launch_file(&file, &nested.join("state")).unwrap());
    native::call(minik_abi::FD_CHMOD, std::os::fd::AsRawFd::as_raw_fd(&file) as u64, 0o640, 0).unwrap();
    assert!(!files::private_launch_file(&file, &nested.join("state")).unwrap());
    native::call(minik_abi::FD_CHMOD, std::os::fd::AsRawFd::as_raw_fd(&file) as u64, 0o600, 0).unwrap();
    file.write_all(b"private").unwrap();
    assert!(files::try_lock(&file));
    let other = File::open(nested.join("state")).unwrap();
    assert!(!files::try_lock(&other));
    drop(other);
    drop(file);
    assert_eq!(
        files::private_file(&nested.join("state"))
            .unwrap_err()
            .kind(),
        ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(nested.join("state")).unwrap(), b"private");
    let mut replaced = files::open_state_temp(&nested.join("state")).unwrap();
    assert_eq!(replaced.metadata().unwrap().len(), 0);
    replaced.write_all(b"replacement").unwrap();
    drop(replaced);
    let secret = files::open_secret_temp(&nested.join("secret")).unwrap();
    assert!(!files::is_link(
        &fs::metadata(nested.join("secret")).unwrap()
    ));
    files::rename_noreplace(&nested.join("secret"), &nested.join("published")).unwrap();
    let replacement = files::private_file(&nested.join("secret")).unwrap();
    assert!(!files::private_launch_file(&secret, &nested.join("secret")).unwrap());
    assert!(files::private_launch_file(&replacement, &nested.join("secret")).unwrap());
    native::call(minik_abi::FD_CHMOD, std::os::fd::AsRawFd::as_raw_fd(&replacement) as u64, 0o640, 0).unwrap();
    assert!(files::private_launch_file(&secret, &nested.join("published")).unwrap());
    assert!(!files::private_launch_file(&secret, &nested.join("secret")).unwrap());
    assert!(!files::private_launch_file(&replacement, &nested.join("secret")).unwrap());
    drop(replacement);
    drop(secret);
    let unlinked_path = nested.join("unlinked");
    let unlinked = files::private_file(&unlinked_path).unwrap();
    fs::remove_file(&unlinked_path).unwrap();
    assert_eq!(files::private_launch_file(&unlinked, &unlinked_path).unwrap_err().kind(), ErrorKind::NotFound);
    drop(unlinked);
    assert_eq!(
        files::rename_noreplace(&nested.join("state"), &nested.join("published"))
            .unwrap_err()
            .kind(),
        ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(nested.join("state")).unwrap(), b"replacement");
    files::tighten_private_dir(&nested).unwrap();
    let foreign = "/tmp/hc-private-foreign";
    let directory = native::call4(
        minik_abi::FD_OPEN,
        foreign.as_ptr() as u64,
        foreign.len() as u64,
        minik_abi::OPEN_READ
            | minik_abi::OPEN_CREATE
            | minik_abi::OPEN_EXCLUSIVE
            | minik_abi::OPEN_MODE
            | minik_abi::OPEN_DIRECTORY,
        0o777,
    )
    .unwrap();
    native::call(minik_abi::FD_CLOSE, directory as u64, 0, 0).unwrap();
    assert!(
        std::process::Command::new("probe")
            .arg("foreign-file")
            .output()
            .unwrap()
            .status
            .success()
    );
    assert_eq!(
        files::open_state_temp(Path::new("/tmp/hc-private-foreign/foreign"))
            .unwrap_err()
            .kind(),
        ErrorKind::PermissionDenied
    );
    assert_eq!(
        fs::read("/tmp/hc-private-foreign/foreign").unwrap(),
        b"foreign"
    );
    let file = File::open("/tmp/hc-private-foreign/foreign").unwrap();
    assert!(!files::private_launch_file(&file, Path::new("/tmp/hc-private-foreign/foreign")).unwrap());
    drop(file);
    assert_eq!(files::secure_state_dir(Path::new("/tmp/hc-private-foreign/user")).unwrap_err().kind(), ErrorKind::PermissionDenied);
    fs::remove_dir_all(foreign).unwrap();
    fs::remove_dir_all(root).unwrap();
    println!(
        "MINIK_HERDR_LOCAL_PRIVATE atomic600 recursive700 nooverwrite retained_fd foreign_denial lock"
    );
    println!("MINIK_HERDR_LOCAL_RESUME_SECURITY retained_fd_validation owner_private real_uid");
}

fn filesystem() {
    let path = "/tmp/hc-local-fs";
    fs::create_dir_all(path).unwrap();
    let file_path = format!("{path}/state.json");
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&file_path)
        .unwrap();
    file.write_all(b"[1,2]").unwrap();
    file.sync_all().unwrap();
    assert_eq!(file.metadata().unwrap().len(), 5);
    assert!(file.metadata().unwrap().is_file());
    assert_eq!(
        file.metadata().unwrap().modified().unwrap_err().kind(),
        ErrorKind::Unsupported
    );
    file.seek(SeekFrom::Start(0)).unwrap();
    let owned = file.as_fd().try_clone_to_owned().unwrap();
    let mut clone = File::from(owned);
    let mut text = String::new();
    clone.read_to_string(&mut text).unwrap();
    assert_eq!(text, "[1,2]");
    assert_eq!(file.stream_position().unwrap(), 5);
    file.try_lock().unwrap();
    clone.try_lock().unwrap();
    let other = File::open(&file_path).unwrap();
    assert!(matches!(
        other.try_lock(),
        Err(fs::TryLockError::WouldBlock)
    ));
    file.unlock().unwrap();
    other.try_lock().unwrap();
    other.unlock().unwrap();
    drop(other);
    assert!(!file.is_terminal());
    file.set_len(3).unwrap();
    assert_eq!(fs::read(&file_path).unwrap(), b"[1,");
    assert_eq!(
        file.seek(SeekFrom::Start(u64::MAX)).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
    assert_eq!(
        OpenOptions::new()
            .write(true)
            .truncate(true)
            .create_new(true)
            .open(&file_path)
            .unwrap_err()
            .kind(),
        ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(&file_path).unwrap(), b"[1,");
    let owned: OwnedFd = clone.into();
    drop(owned);
    drop(file);
    let mut names = fs::read_dir(path)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect::<Vec<_>>();
    names.sort();
    assert_eq!(names, ["state.json"]);
    fs::rename(&file_path, format!("{path}/renamed.json")).unwrap();
    assert!(!fs::exists(&file_path).unwrap());
    assert!(fs::metadata(path).unwrap().is_dir());
    assert_eq!(
        fs::remove_dir(path).unwrap_err().kind(),
        ErrorKind::DirectoryNotEmpty
    );
    fs::remove_file(format!("{path}/renamed.json")).unwrap();
    fs::remove_dir(path).unwrap();
    let original = std::env::current_dir().unwrap();
    fs::create_dir_all(format!("{path}/nested")).unwrap();
    std::env::set_current_dir(path).unwrap();
    assert_eq!(std::env::current_dir().unwrap().to_str().unwrap(), path);
    fs::write("one", b"1").unwrap();
    fs::write("two", b"2").unwrap();
    fs::write("nested/three", b"3").unwrap();
    std::env::set_current_dir(original).unwrap();
    fs::remove_dir_all(path).unwrap();
    let exclusive = format!("{path}-exclusive");
    // create_new must ignore truncate, including when append is also selected.
    #[allow(clippy::nonsensical_open_options)]
    let mut created = OpenOptions::new()
        .read(true)
        .append(true)
        .truncate(true)
        .create_new(true)
        .open(&exclusive)
        .unwrap();
    created.write_all(b"exclusive").unwrap();
    assert_eq!(
        OpenOptions::new()
            .write(true)
            .truncate(true)
            .create_new(true)
            .open(&exclusive)
            .unwrap_err()
            .kind(),
        ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(&exclusive).unwrap(), b"exclusive");
    let mut permissions = created.metadata().unwrap().permissions();
    permissions.set_readonly(true);
    fs::rename(&exclusive, format!("{exclusive}-renamed")).unwrap();
    fs::remove_file(format!("{exclusive}-renamed")).unwrap();
    created.set_permissions(permissions).unwrap();
    assert!(created.metadata().unwrap().permissions().readonly());
    assert_eq!(created.metadata().unwrap().len(), 9);
    drop(created);
    let joined = std::env::join_paths(["/bin", "", "/tmp/ü"]).unwrap();
    assert_eq!(
        std::env::split_paths(&joined).collect::<Vec<_>>(),
        [std::path::PathBuf::from("/bin"), "".into(), "/tmp/ü".into()]
    );
    assert_eq!(
        std::env::current_exe().unwrap(),
        std::path::Path::new("/bin/probe")
    );
    println!("MINIK_HERDR_LOCAL_FS");
}
