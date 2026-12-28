use crate::native::call;
use crate::reactor::Reactor;
use minik_abi as abi;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_stack_size(64 * 1024)
        .max_blocking_threads(2)
        .enable_time()
        .build()
        .unwrap()
}

pub fn run() {
    let descriptors = call(abi::FD_COUNT, 0, 0, 0).unwrap();
    for _ in 0..20 {
        let reactor = Reactor::new().unwrap();
        let runtime = runtime();
        let (mut read, mut write) = reactor.pair().unwrap();
        runtime.block_on(async {
            let sending = tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(5)).await;
                let bytes: Vec<_> = (0..32768).map(|i| (i % 251) as u8).collect();
                write.write_all(&bytes).await.unwrap();
            });
            let mut bytes = vec![0u8; 32768];
            read.read_exact(&mut bytes).await.unwrap();
            assert!(
                bytes
                    .iter()
                    .enumerate()
                    .all(|(i, &byte)| byte == (i % 251) as u8)
            );
            sending.await.unwrap();
            assert_eq!(read.read(&mut [0; 1]).await.unwrap(), 0);
            assert!(read.peer_read_closed().unwrap());
        });
    }
    assert_eq!(call(abi::FD_COUNT, 0, 0, 0).unwrap(), descriptors);
    for _ in 0..3 {
        let reactor = Arc::new(Reactor::new().unwrap());
        let listener = reactor.bind("/tmp/hc-native-reactor.sock").unwrap();
        let connector = reactor.clone();
        let connecting =
            std::thread::spawn(move || connector.connect("/tmp/hc-native-reactor.sock").unwrap());
        let runtime = runtime();
        let mut accepted = runtime.block_on(listener.accept(&reactor)).unwrap();
        let mut client = connecting.join().unwrap();
        runtime.block_on(async {
            let bytes = b"{\"id\":7,\"method\":\"ping\"}\n";
            client.write_all(bytes).await.unwrap();
            let mut frame = vec![0; bytes.len()];
            accepted.read_exact(&mut frame).await.unwrap();
            assert_eq!(&frame, bytes);
            accepted.write_all(b"native-reply\n").await.unwrap();
            let mut reply = [0u8; 13];
            client.read_exact(&mut reply).await.unwrap();
            assert_eq!(&reply, b"native-reply\n");
            accepted.shutdown().await.unwrap();
            assert_eq!(client.read(&mut [0u8; 1]).await.unwrap(), 0);
        });
    }
    assert_eq!(call(abi::FD_COUNT, 0, 0, 0).unwrap(), descriptors);
    for _ in 0..3 {
        let reactor = Reactor::new().unwrap();
        let runtime = runtime();
        let (mut read, peer) = reactor.pair().unwrap();
        runtime.block_on(async {
            let pending = tokio::spawn(async move { read.read(&mut [0; 1]).await });
            tokio::time::sleep(Duration::from_millis(5)).await;
            assert!(!pending.is_finished());
            drop(reactor);
            assert_eq!(
                pending.await.unwrap().unwrap_err().kind(),
                std::io::ErrorKind::BrokenPipe
            );
        });
        drop(peer);
    }
    {
        let reactor = Reactor::new().unwrap();
        let mut pairs = Vec::new();
        for _ in 0..4 {
            pairs.push(reactor.pair().unwrap());
        }
        assert_eq!(
            reactor.pair().err().unwrap().kind(),
            std::io::ErrorKind::OutOfMemory
        );
    }
    assert_eq!(call(abi::FD_COUNT, 0, 0, 0).unwrap(), descriptors);
    println!("MINIK_HERDR_REACTOR streams=20 bytes=32768 listeners=3 pending_shutdown=3 limit=8");
}
