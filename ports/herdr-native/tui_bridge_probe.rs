#![no_main]
#![feature(minik_process)]
#[path = "tui_platform.rs"]
mod bridge;
#[path = "files.rs"]
pub mod files;
#[path = "ghostty_io.rs"]
mod ghostty_io;
#[path = "native.rs"]
pub mod native;
#[path = "observation.rs"]
pub mod observation;
mod minik {
    pub use crate::{files, native, observation};
}
mod ipc {
    pub type LocalStream = interprocess::local_socket::Stream;
}
#[derive(Debug, PartialEq, Eq)]
enum ServerQuitSignal {
    Interrupt,
    Terminate,
}
use interprocess::local_socket::{prelude::*, GenericFilePath, ListenerOptions};
use std::{
    io::{Read, Write},
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

fn pair(path: &std::path::Path) -> (ipc::LocalStream, ipc::LocalStream) {
    let listener = ListenerOptions::new()
        .name(path.to_fs_name::<GenericFilePath>().unwrap())
        .create_sync()
        .unwrap();
    let client = ipc::LocalStream::connect(path.to_fs_name::<GenericFilePath>().unwrap()).unwrap();
    let server = listener.accept().unwrap();
    drop(listener);
    (client, server)
}
fn main() {
    if std::env::args().nth(1).as_deref() == Some("tty-child") {
        bridge::initialize_terminal().unwrap();
        let mut session = minik_abi::SessionInfo::default();
        native::call(
            minik_abi::PROCESS_SESSION,
            1,
            std::process::id() as u64,
            (&raw mut session) as u64,
        )
        .unwrap();
        assert_eq!(session.session, std::process::id() as u64);
        assert_ne!(session.tty, 0);
        crossterm::terminal::enable_raw_mode().unwrap();
        crossterm::terminal::disable_raw_mode().unwrap();
        println!("MINIK_TUI_CONTROLLING_TERMINAL");
        return;
    }
    let baseline = native::call(minik_abi::FD_COUNT, 0, 0, 0).unwrap();
    assert_eq!(
        native::call(minik_abi::TTY_CONTROL, 0, 1, 0)
            .unwrap_err()
            .raw_os_error(),
        Some(minik_abi::UNAVAILABLE as i32)
    );
    bridge::initialize_terminal().unwrap();
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    let mut pair_fds = [0u64; 2];
    native::call(minik_abi::PTY_OPEN, pair_fds.as_mut_ptr() as u64, 0, 0).unwrap();
    let master = native::Fd(pair_fds[0]);
    let slave = unsafe { OwnedFd::from_raw_fd(pair_fds[1] as i32) };
    let mut terminal_child = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("tty-child")
        .new_session(true)
        .stdin(std::process::Stdio::from(std::fs::File::from(
            slave.try_clone().unwrap(),
        )))
        .stdout(std::process::Stdio::from(std::fs::File::from(
            slave.try_clone().unwrap(),
        )))
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    drop(slave);
    let mut output = Vec::new();
    let mut bytes = [0; 128];
    loop {
        match bridge::read_fd(master.0 as i32, &mut bytes) {
            Ok(0) => break,
            Ok(count) => output.extend_from_slice(&bytes[..count]),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                bridge::poll_fd_readable(master.0 as i32, -1).unwrap();
            }
            Err(error) => panic!("native controlling terminal failed: {error}"),
        }
    }
    assert!(String::from_utf8(output)
        .unwrap()
        .contains("MINIK_TUI_CONTROLLING_TERMINAL"));
    assert!(terminal_child.wait().unwrap().success());
    drop(terminal_child);
    drop(master);
    let directory = std::path::Path::new("/data").join(format!("hr-bridge-{}", std::process::id()));
    files::private_dir(&directory).unwrap();
    let sockets = std::env::temp_dir().join(format!("hr-bridge-{}", std::process::id()));
    files::private_dir(&sockets).unwrap();
    let sync_fds = native::call(minik_abi::FD_COUNT, 0, 0, 0).unwrap();
    for parent in [&directory, &sockets] {
        files::sync_directory(parent).unwrap();
        assert_eq!(
            files::sync_directory(&parent.join("missing")).unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
        let regular = parent.join("regular");
        drop(files::private_file(&regular).unwrap());
        assert_eq!(
            files::sync_directory(&regular).unwrap_err().kind(),
            std::io::ErrorKind::NotADirectory
        );
        std::fs::remove_file(regular).unwrap();
    }
    assert_eq!(native::call(minik_abi::FD_COUNT, 0, 0, 0).unwrap(), sync_fds);
    assert_eq!(
        bridge::create_config_temporary(&sockets.join("unsafe"), true)
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::PermissionDenied
    );
    assert!(!sockets.join("unsafe").exists());
    let (mut client, mut server) = pair(&sockets.join("read"));
    server.set_nonblocking(true).unwrap();
    let reader = std::thread::spawn(move || {
        let mut bytes = [0; 5];
        bridge::ClientStreamReader(&mut server)
            .read_exact(&mut bytes)
            .unwrap();
        assert_eq!(&bytes, b"hello");
    });
    std::thread::sleep(Duration::from_millis(20));
    client.write_all(b"hello").unwrap();
    reader.join().unwrap();
    drop(client);

    let mut child = std::process::Command::new("cat")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe_writer = bridge::ChildPipe::new_writer(child.stdin.take().unwrap()).unwrap();
    let mut pipe_reader = bridge::ChildPipe::new_reader(child.stdout.take().unwrap()).unwrap();
    pipe_writer.write_all(b"native pipe\n").unwrap();
    drop(pipe_writer);
    let mut received = Vec::new();
    let mut bytes = [0; 32];
    loop {
        match pipe_reader.read(&mut bytes) {
            Ok(0) => break,
            Ok(count) => received.extend_from_slice(&bytes[..count]),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                pipe_reader.wait(false).unwrap()
            }
            Err(error) => panic!("native child pipe failed: {error}"),
        }
    }
    assert_eq!(received, b"native pipe\n");
    assert!(child.wait().unwrap().success());
    drop(child);
    drop(pipe_reader);

    let (client, server) = pair(&sockets.join("cancel"));
    let wake = bridge::RemoteBridgeWake::new().unwrap();
    wake.cancel().unwrap();
    let before = Instant::now();
    wake.wait(&server).unwrap();
    assert!(before.elapsed() < Duration::from_millis(200));
    drop(wake);
    drop(client);
    drop(server);

    let (client, mut server) = pair(&sockets.join("full"));
    client.set_nonblocking(true).unwrap();
    client
        .set_send_timeout(Some(Duration::from_millis(30)))
        .unwrap();
    assert_eq!(
        bridge::write_client_stream(&client, &vec![7; 65536])
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::TimedOut
    );
    let mut buffered = Vec::new();
    server.read_to_end(&mut buffered).unwrap();
    assert!(!buffered.is_empty() && buffered.len() < 65536);
    drop(server);
    drop(client);

    let path = directory.join("config");
    drop(bridge::create_config_temporary(&path, true).unwrap());
    bridge::write_config_temporary(None, &path, b"original").unwrap();
    bridge::check_config_write_target(&path).unwrap();
    let (retained, old_node) = bridge::socket_identity(&path).unwrap();
    let previous = directory.join("previous");
    std::fs::rename(&path, &previous).unwrap();
    drop(bridge::create_config_temporary(&path, true).unwrap());
    bridge::write_config_temporary(Some(&previous), &path, b"replacement").unwrap();
    let (new_retained, new_node) = bridge::socket_identity(&path).unwrap();
    assert_ne!(old_node, new_node);
    assert_eq!(std::fs::read(&previous).unwrap(), b"original");
    assert_eq!(std::fs::read(&path).unwrap(), b"replacement");
    native::call(
        minik_abi::FD_CHMOD,
        new_retained.as_raw_fd() as u64,
        0o622,
        0,
    )
    .unwrap();
    assert_eq!(
        bridge::check_config_write_target(&path).unwrap_err().kind(),
        std::io::ErrorKind::PermissionDenied
    );
    assert_eq!(
        bridge::write_config_temporary(None, &path, b"unsafe")
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::PermissionDenied
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"replacement");
    drop(retained);
    drop(new_retained);
    std::fs::remove_file(path).unwrap();
    std::fs::remove_file(previous).unwrap();
    std::fs::remove_dir(directory).unwrap();
    std::fs::remove_dir(sockets).unwrap();
    assert_eq!(
        native::call(minik_abi::FD_COUNT, 0, 0, 0).unwrap(),
        baseline
    );

    let value = Arc::new(AtomicU32::new(0));
    let sleeper = value.clone();
    let thread = std::thread::spawn(move || unsafe {
        ghostty_io::herdr_minik_futex_wait(sleeper.as_ptr(), 0, u64::MAX);
        assert_eq!(sleeper.load(Ordering::Acquire), 1);
    });
    std::thread::sleep(Duration::from_millis(30));
    value.store(1, Ordering::Release);
    unsafe {
        ghostty_io::herdr_minik_futex_wake(value.as_ptr(), 1);
    }
    thread.join().unwrap();
    let before = Instant::now();
    unsafe {
        ghostty_io::herdr_minik_futex_wait(value.as_ptr(), 0, u64::MAX);
    }
    assert!(before.elapsed() < Duration::from_millis(200));
    let before = ghostty_io::herdr_minik_monotonic_ms();
    unsafe {
        ghostty_io::herdr_minik_futex_wait(value.as_ptr(), 1, 30_000_000);
    }
    assert!(ghostty_io::herdr_minik_monotonic_ms() >= before + 20);
    assert!(ghostty_io::herdr_minik_realtime_seconds() > 1_000_000_000);

    bridge::ignore_server_hangup();
    native::call(
        minik_abi::PROCESS_SIGNAL,
        std::process::id() as u64,
        minik_abi::SIGNAL_HUP,
        0,
    )
    .unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    bridge::spawn_server_signal_monitor(move |signal| {
        sender.send(signal).unwrap();
    });
    let deadline = Instant::now() + Duration::from_secs(2);
    while !bridge::recent_server_hangup() {
        assert!(
            Instant::now() < deadline,
            "native HUP timestamp was not recorded"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        receiver.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Empty)
    );
    for (signal, expected) in [
        (minik_abi::SIGNAL_INT, ServerQuitSignal::Interrupt),
        (minik_abi::SIGNAL_TERM, ServerQuitSignal::Terminate),
    ] {
        native::call(
            minik_abi::PROCESS_SIGNAL,
            std::process::id() as u64,
            signal,
            0,
        )
        .unwrap();
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(2)).unwrap(),
            expected
        );
    }
    assert_eq!(
        native::call(minik_abi::FD_COUNT, 0, 0, 0).unwrap(),
        baseline
    );
    println!("MINIK_TUI_BRIDGE_PASS actual_streams wake_before_wait writer_timeout retained_identity protected_config clocks futex typed_signals exact_fds");
}
#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    main();
    std::process::exit(0)
}
