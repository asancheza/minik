#![no_main]
use interprocess::{
    TryClone,
    local_socket::{GenericFilePath, ListenerNonblockingMode, ListenerOptions, Stream, prelude::*},
};
use std::{
    io::{Read, Write},
    sync::{
        Arc,
        atomic::{AtomicUsize, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

fn syscall(number: u64, a: u64, b: u64, c: u64) -> i64 {
    let result: i64;
    unsafe {
        std::arch::asm!("int 0x80", inlateout("rax") number => result,
                       in("rdi") a, in("rsi") b, in("rdx") c, in("r10") 0u64,
                       options(nostack));
    }
    result
}
fn fd_count() -> i64 {
    let result = syscall(minik_abi::FD_COUNT, 0, 0, 0);
    assert!(result >= 0);
    result
}
fn connect(path: &std::path::Path) -> Stream {
    Stream::connect(path.to_fs_name::<GenericFilePath>().unwrap()).unwrap()
}
fn main() {
    if std::env::args().nth(1).as_deref() == Some("child") {
        let path = std::env::args().nth(2).unwrap();
        let mut stream = connect(std::path::Path::new(&path));
        stream.write_all(b"from_child").unwrap();
        let mut response = [0; 5];
        stream.read_exact(&mut response).unwrap();
        assert_eq!(&response, b"reply");
        return;
    }
    let baseline = fd_count();
    let directory = std::env::temp_dir().join(format!("hr-ipc-{}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    for cycle in 0..3 {
        let path = directory.join(format!("socket-{cycle}"));
        let listener = ListenerOptions::new()
            .name(path.as_path().to_fs_name::<GenericFilePath>().unwrap())
            .nonblocking(ListenerNonblockingMode::Accept)
            .create_sync()
            .unwrap();
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        assert!(
            ListenerOptions::new()
                .name(path.as_path().to_fs_name::<GenericFilePath>().unwrap())
                .create_sync()
                .is_err()
        );
        let mut client = connect(&path);
        let mut server = listener.accept().unwrap();
        assert_eq!(server.peer_creds().unwrap().pid(), Some(std::process::id()));
        assert_eq!(client.peer_creds().unwrap().euid(), Some(0));
        assert_eq!(client.peer_creds().unwrap().egid(), Some(0));
        assert!(client.peer_creds().unwrap().groups().is_none());
        server.set_nonblocking(true).unwrap();
        assert_eq!(
            server.read(&mut [0]).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        server.set_nonblocking(false).unwrap();
        assert!(server.set_recv_timeout(Some(Duration::ZERO)).is_err());
        server
            .set_recv_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        let before = Instant::now();
        assert_eq!(
            server.read(&mut [0]).unwrap_err().kind(),
            std::io::ErrorKind::TimedOut
        );
        assert!(before.elapsed() >= Duration::from_millis(20));
        server.set_recv_timeout(None).unwrap();
        client.set_nonblocking(true).unwrap();
        let mut filled = 0;
        loop {
            match client.write(&[b'q'; 1024]) {
                Ok(count) => {
                    assert!(count > 0);
                    filled += count;
                    assert!(filled <= 131072);
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                result => panic!("unexpected nonblocking write: {result:?}"),
            }
        }
        assert!(filled > 0);
        client.set_nonblocking(false).unwrap();
        client
            .set_send_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        let before = Instant::now();
        assert_eq!(
            client.write(b"full").unwrap_err().kind(),
            std::io::ErrorKind::TimedOut
        );
        assert!(before.elapsed() >= Duration::from_millis(20));
        let mut drained = vec![0; filled];
        server.read_exact(&mut drained).unwrap();
        assert!(drained.iter().all(|byte| *byte == b'q'));
        client.set_send_timeout(None).unwrap();

        let mut clone = client.try_clone().unwrap();
        let writer = std::thread::spawn(move || {
            for chunk in 0..64u8 {
                clone.write_all(&vec![chunk; 1024]).unwrap();
            }
        });
        for chunk in 0..64u8 {
            let mut buffer = vec![0; 1024];
            server.read_exact(&mut buffer).unwrap();
            assert!(buffer.iter().all(|byte| *byte == chunk));
        }
        writer.join().unwrap();
        server.write_all(b"response").unwrap();
        let mut response = [0; 8];
        client.read_exact(&mut response).unwrap();
        assert_eq!(&response, b"response");
        let (reader_a, writer_a) = client.split();
        let (reader_b, writer_b) = connect(&path).split();
        let error = Stream::reunite(reader_a, writer_b).unwrap_err();
        let client = Stream::reunite(error.rh, writer_a).unwrap();
        let other = Stream::reunite(reader_b, error.sh).unwrap();
        drop(other);
        let mut other_server = listener.accept().unwrap();
        assert_eq!(other_server.read(&mut [0]).unwrap(), 0);
        drop(other_server);
        drop(client);
        assert_eq!(server.read(&mut [0]).unwrap(), 0);
        drop(server);
        drop(listener);
        assert!(!path.exists());
        assert_eq!(fd_count(), baseline);
    }
    let path = directory.join("process");
    let listener = ListenerOptions::new()
        .name(path.as_path().to_fs_name::<GenericFilePath>().unwrap())
        .create_sync()
        .unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("child")
        .arg(&path)
        .spawn()
        .unwrap();
    let mut stream = listener.accept().unwrap();
    assert_eq!(stream.peer_creds().unwrap().pid(), Some(child.id()));
    let mut request = [0; 10];
    stream.read_exact(&mut request).unwrap();
    assert_eq!(&request, b"from_child");
    stream.write_all(b"reply").unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(0));
    assert_eq!(stream.read(&mut [0]).unwrap(), 0);
    drop(stream);
    drop(listener);
    drop(child);
    assert_eq!(fd_count(), baseline);
    let path = directory.join("retained");
    let mut listener = ListenerOptions::new()
        .name(path.as_path().to_fs_name::<GenericFilePath>().unwrap())
        .create_sync()
        .unwrap();
    listener.do_not_reclaim_name_on_drop();
    drop(listener);
    assert!(path.exists());
    assert!(Stream::connect(path.as_path().to_fs_name::<GenericFilePath>().unwrap()).is_err());
    let listener = ListenerOptions::new()
        .name(path.as_path().to_fs_name::<GenericFilePath>().unwrap())
        .create_sync()
        .unwrap();
    drop(listener);
    assert!(!path.exists());
    let (mut writer, mut reader) = interprocess::unnamed_pipe::pipe().unwrap();
    writer.write_all(b"native pipe").unwrap();
    drop(writer);
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, b"native pipe");
    drop(reader);
    std::fs::remove_dir(directory).unwrap();
    assert_eq!(fd_count(), baseline);

    let observed = Arc::new(AtomicUsize::new(0));
    let delivered = Arc::new(AtomicU64::new(0));
    let callback = observed.clone();
    let bitmap = delivered.clone();
    ctrlc::minik_prepare_signals().unwrap();
    assert_eq!(syscall(minik_abi::PROCESS_SIGNAL, std::process::id() as u64,
                       minik_abi::SIGNAL_HUP, 0), 0);
    ctrlc::set_handler(move || {
        bitmap.store(ctrlc::minik_delivered_signals(), Ordering::Relaxed);
        callback.fetch_add(1, Ordering::Release);
    })
    .unwrap();
    assert!(matches!(
        ctrlc::set_handler(|| {}),
        Err(ctrlc::Error::MultipleHandlers)
    ));
    let deadline = Instant::now() + Duration::from_secs(2);
    while observed.load(Ordering::Acquire) == 0 {
        assert!(Instant::now() < deadline, "prepared SIGHUP was lost before handler registration");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(delivered.load(Ordering::Acquire), 1 << minik_abi::SIGNAL_HUP);
    for (index, signal) in [
        minik_abi::SIGNAL_INT,
        minik_abi::SIGNAL_HUP,
        minik_abi::SIGNAL_TERM,
    ]
    .into_iter()
    .enumerate()
    {
        let expected = index + 2;
        assert_eq!(
            syscall(
                minik_abi::PROCESS_SIGNAL,
                std::process::id() as u64,
                signal,
                0
            ),
            0
        );
        let deadline = Instant::now() + Duration::from_secs(2);
        while observed.load(Ordering::Acquire) < expected {
            assert!(
                Instant::now() < deadline,
                "real queued signal {signal} was not delivered"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(delivered.load(Ordering::Acquire), 1 << signal);
    }
    assert_eq!(fd_count(), baseline);
    println!(
        "MINIK_INTERPROCESS_PASS named_stream real_credentials nonblocking timeout clones split_reunite burst eof stale_rebind pipes int_hup_term exact_fds"
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    main();
    std::process::exit(0)
}
