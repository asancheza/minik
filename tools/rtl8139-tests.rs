#![allow(dead_code)]
use std::sync::{
    atomic::{AtomicU16, AtomicU64, Ordering::SeqCst},
    Mutex,
};

const PORT: u16 = 0x1000;

mod clock {
    pub fn millis() -> u64 {
        micros() / 1000
    }
    pub fn micros() -> u64 {
        static NOW: super::AtomicU64 = super::AtomicU64::new(0);
        NOW.fetch_add(7, super::SeqCst)
    }
}

mod smp {
    pub const MAX_CPUS: usize = 4;
    std::thread_local! { pub static GATE: std::cell::Cell<bool> = const { std::cell::Cell::new(true) }; }
    pub fn assert_gate() {
        GATE.with(|held| assert!(held.get(), "missing gate"));
    }
    pub fn cpu() -> usize {
        0
    }
    pub fn count() -> usize {
        1
    }
    pub fn scheduling_info(_: usize) -> minik_abi::SchedulerInfo {
        Default::default()
    }
}

mod memory {
    pub fn direct(address: u64) -> *mut u8 {
        address as *mut u8
    }
    pub fn allocate_dma_pages(_: usize) -> Result<u64, i64> {
        Err(minik_abi::NO_MEMORY)
    }
}

mod irq {
    pub const NETWORK: usize = 0;
    pub static PENDING: super::AtomicU16 = super::AtomicU16::new(0);
    pub static TAKES: super::AtomicU64 = super::AtomicU64::new(0);
    pub fn register(_: usize, _: u16, _: u8, _: u8) -> Result<(), i64> {
        Err(minik_abi::INVALID)
    }
    pub fn take(_: usize) -> u16 {
        TAKES.fetch_add(1, super::SeqCst);
        PENDING.swap(0, super::SeqCst)
    }
    pub fn rx_errors(status: u16) -> bool {
        status & 0x52 != 0
    }
}

mod io {
    use super::*;
    pub struct Ports {
        pub queued: usize,
        pub capr: Vec<u16>,
        pub resetting: bool,
        pub resets: usize,
        pub tx_ready: bool,
        pub tx: Vec<(u16, u32)>,
    }
    pub static STATE: Mutex<Ports> = Mutex::new(Ports {
        queued: 0,
        capr: Vec::new(),
        resetting: false,
        resets: 0,
        tx_ready: false,
        tx: Vec::new(),
    });
    pub unsafe fn inb(port: u16) -> u8 {
        assert_eq!(port, PORT + 0x37);
        u8::from(STATE.lock().unwrap().queued == 0)
    }
    pub unsafe fn inl(port: u16) -> u32 {
        assert!((PORT + 0x10..=PORT + 0x1c).contains(&port));
        u32::from(STATE.lock().unwrap().tx_ready) << 13
    }
    pub unsafe fn outb(port: u16, value: u8) {
        assert_eq!(port, PORT + 0x37);
        let mut state = STATE.lock().unwrap();
        match value {
            4 => {
                state.resetting = true;
                state.resets += 1;
            }
            0x0c => {
                assert!(state.resetting);
                state.resetting = false;
                state.queued = 0;
            }
            _ => panic!("unexpected command {value}"),
        }
    }
    pub unsafe fn outl(port: u16, value: u32) {
        if port == PORT + 0x30 {
            assert!(STATE.lock().unwrap().resetting);
        } else {
            assert!((PORT + 0x10..=PORT + 0x1c).contains(&port));
            STATE.lock().unwrap().tx.push((port, value));
        }
    }
    pub unsafe fn outw(port: u16, value: u16) {
        assert_eq!(port, PORT + 0x38);
        let mut state = STATE.lock().unwrap();
        state.capr.push(value);
        if !state.resetting {
            assert!(state.queued != 0);
            state.queued -= 1;
        }
    }
}

#[macro_export]
macro_rules! log {
    ($($arg:tt)*) => { let _ = format_args!($($arg)*); };
}

mod rtl8139 {
    include!("../kernel/src/rtl8139.rs");

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::{io, irq, smp, SeqCst};
        use std::{
            sync::{Arc, Mutex, MutexGuard},
            thread,
        };

        static SERIAL: Mutex<()> = Mutex::new(());

        fn device(dma: u64) -> Device {
            Device {
                hardware: Hardware {
                    port: crate::PORT,
                    dma,
                    mac: [1; 6],
                    rx_offset: 0,
                    tx_slot: 0,
                    received: 0,
                    transmitted: 0,
                },
                rx: RxQueue::NEW,
                harvest: [Harvest::ZERO; smp::MAX_CPUS],
            }
        }

        struct Fixture {
            _serial: MutexGuard<'static, ()>,
            dma: Box<[u64; 2560]>,
            next: usize,
        }
        impl Fixture {
            fn new() -> Self {
                let serial = SERIAL.lock().unwrap();
                let mut dma = Box::new([0; 2560]);
                *DEVICE.try_lock().unwrap() = Some(device(dma.as_mut_ptr() as u64));
                let mut ports = io::STATE.lock().unwrap();
                ports.queued = 0;
                ports.capr.clear();
                ports.resetting = false;
                ports.resets = 0;
                ports.tx_ready = false;
                ports.tx.clear();
                irq::PENDING.store(0, SeqCst);
                irq::TAKES.store(0, SeqCst);
                Self {
                    _serial: serial,
                    dma,
                    next: 0,
                }
            }
            fn inject(&mut self, payload: &[u8], status: u16) {
                let bytes = unsafe {
                    core::slice::from_raw_parts_mut(self.dma.as_mut_ptr().cast::<u8>(), 5 * 4096)
                };
                let length = payload.len() + 4;
                bytes[self.next..self.next + 2].copy_from_slice(&status.to_le_bytes());
                bytes[self.next + 2..self.next + 4].copy_from_slice(&(length as u16).to_le_bytes());
                bytes[self.next + 4..self.next + 4 + payload.len()].copy_from_slice(payload);
                self.next = (self.next + length + 4).next_multiple_of(4) % RX_RING;
                io::STATE.lock().unwrap().queued += 1;
            }
        }
        impl Drop for Fixture {
            fn drop(&mut self) {
                *DEVICE.try_lock().unwrap() = None;
            }
        }

        #[test]
        fn guard_exclusion_publication_and_reuse_across_host_threads() {
            let capsule = Arc::new(Capsule::NEW);
            *capsule.try_lock().unwrap() = Some(device(0));
            let held = capsule.try_lock().unwrap();
            assert!(capsule.try_lock().is_none());
            drop(held);
            let threads: Vec<_> = (0..4)
                .map(|_| {
                    let capsule = capsule.clone();
                    thread::spawn(move || {
                        for _ in 0..1000 {
                            loop {
                                if let Some(mut guard) = capsule.try_lock() {
                                    guard.as_mut().unwrap().hardware.received += 1;
                                    break;
                                }
                                thread::yield_now();
                            }
                        }
                    })
                })
                .collect();
            for worker in threads {
                worker.join().unwrap();
            }
            assert_eq!(
                capsule
                    .try_lock()
                    .unwrap()
                    .as_ref()
                    .unwrap()
                    .hardware
                    .received,
                4000
            );
        }

        #[test]
        fn production_rx_fifo_owns_bytes_and_wraps_queue_and_dma_cursor() {
            let mut fixture = Fixture::new();
            fixture.next = RX_RING - 16;
            DEVICE
                .try_lock()
                .unwrap()
                .as_mut()
                .unwrap()
                .hardware
                .rx_offset = fixture.next;
            let mut output = [0; FRAME_CAPACITY];
            for round in 0..5 {
                for id in 0..RX_QUEUE_CAPACITY {
                    fixture.inject(&[round * 4 + id as u8; 32], 1);
                }
                assert_eq!(receive(&mut output), Ok(Some(32)));
                assert_eq!(&output[..32], &[round * 4; 32]);
                fixture.dma.fill(0);
                for id in 1..RX_QUEUE_CAPACITY {
                    assert_eq!(receive(&mut output), Ok(Some(32)));
                    assert_eq!(&output[..32], &[round * 4 + id as u8; 32]);
                }
                assert_eq!(receive(&mut output), Ok(None));
            }
            assert_eq!(stats(), Ok((20, 0)));
            assert_eq!(io::STATE.lock().unwrap().capr.len(), 20);
        }

        #[test]
        fn full_queue_does_not_consume_capr_or_irq_and_reset_preserves_owned_prefix() {
            let mut fixture = Fixture::new();
            for id in 0..5 {
                fixture.inject(&[id; 32], 1);
            }
            DEVICE.try_lock().unwrap().as_mut().unwrap().harvest();
            let takes = irq::TAKES.load(SeqCst);
            irq::PENDING.store(2, SeqCst);
            DEVICE.try_lock().unwrap().as_mut().unwrap().harvest();
            assert_eq!(irq::TAKES.load(SeqCst), takes);
            assert_eq!(irq::PENDING.load(SeqCst), 2);
            assert_eq!(io::STATE.lock().unwrap().capr.len(), 4);
            let mut output = [0; FRAME_CAPACITY];
            for id in 0..4 {
                assert_eq!(receive(&mut output), Ok(Some(32)));
                assert_eq!(&output[..32], &[id; 32]);
            }
            assert_eq!(receive(&mut output), Err(INVALID));
            assert_eq!(io::STATE.lock().unwrap().resets, 1);
            fixture.next = 0;
            fixture.inject(&[9; 32], 1);
            assert_eq!(receive(&mut output), Ok(Some(32)));
            assert_eq!(&output[..32], &[9; 32]);
            let capsule = DEVICE.try_lock().unwrap();
            let stats = capsule.as_ref().unwrap().harvest[0];
            assert_eq!((stats.frames, stats.errors, stats.full), (5, 1, 1));
            assert!(stats.elapsed_us >= stats.max_us && stats.max_us > 0);
        }

        #[test]
        fn malformed_ring_length_is_ordered_after_owned_data_then_reusable() {
            let mut fixture = Fixture::new();
            fixture.inject(&[3; 32], 1);
            let broken = fixture.next;
            fixture.inject(&[4; 32], 1);
            unsafe {
                fixture
                    .dma
                    .as_mut_ptr()
                    .cast::<u8>()
                    .add(broken + 2)
                    .cast::<u16>()
                    .write(17);
            }
            let mut output = [0xa5; FRAME_CAPACITY];
            assert_eq!(receive(&mut output), Ok(Some(32)));
            assert_eq!(&output[..32], &[3; 32]);
            output.fill(0xa5);
            assert_eq!(receive(&mut output), Err(INVALID));
            assert_eq!(output, [0xa5; FRAME_CAPACITY]);
            assert_eq!(io::STATE.lock().unwrap().resets, 1);
            fixture.next = 0;
            fixture.inject(&[5; 32], 1);
            assert_eq!(receive(&mut output), Ok(Some(32)));
            assert_eq!(&output[..32], &[5; 32]);
            report_harvest();
            assert!(DEVICE.try_lock().is_some());
        }

        #[test]
        fn production_tx_busy_padding_slot_reuse_and_invalid_input_preserve_state() {
            let fixture = Fixture::new();
            assert_eq!(send(&[1; 14]), Err(WOULD_BLOCK));
            assert!(io::STATE.lock().unwrap().tx.is_empty());
            assert!(fixture.dma.iter().all(|word| *word == 0));
            io::STATE.lock().unwrap().tx_ready = true;
            for id in 0..4 {
                assert_eq!(send(&[id; 14]), Ok(()));
            }
            let dma =
                unsafe { core::slice::from_raw_parts(fixture.dma.as_ptr().cast::<u8>(), 5 * 4096) };
            for slot in 0..4 {
                let start = TX_START as usize + slot * TX_SIZE as usize;
                assert_eq!(&dma[start..start + 14], &[slot as u8; 14]);
                assert_eq!(&dma[start + 14..start + 60], &[0; 46]);
            }
            assert_eq!(stats(), Ok((0, 4)));
            assert_eq!(
                DEVICE
                    .try_lock()
                    .unwrap()
                    .as_ref()
                    .unwrap()
                    .hardware
                    .tx_slot,
                0
            );
            assert_eq!(send(&[0; 1515]), Err(INVALID));
            *DEVICE.try_lock().unwrap() = None;
            assert_eq!(send(&[]), Err(INVALID));
            assert_eq!(send(&[0; 14]), Err(NETWORK_DOWN));
        }

        #[test]
        fn public_driver_requires_gate_and_busy_guard_does_not_touch_io() {
            let _fixture = Fixture::new();
            smp::GATE.with(|held| held.set(false));
            let denied = std::panic::catch_unwind(mac);
            smp::GATE.with(|held| held.set(true));
            assert!(denied.is_err());
            let held = DEVICE.try_lock().unwrap();
            assert_eq!(mac(), Err(WOULD_BLOCK));
            assert_eq!(receive(&mut [0; FRAME_CAPACITY]), Err(WOULD_BLOCK));
            assert_eq!(irq::TAKES.load(SeqCst), 0);
            assert!(io::STATE.lock().unwrap().capr.is_empty());
            drop(held);
            assert_eq!(mac(), Ok([1; 6]));
            println!(
                "RTL8139 capsule={} queue={} records={} payload_capacity={}",
                core::mem::size_of::<Capsule>(),
                core::mem::size_of::<RxQueue>(),
                RX_QUEUE_CAPACITY,
                RX_QUEUE_CAPACITY * FRAME_CAPACITY
            );
        }

        #[test]
        fn bad_status_advances_once_and_oversized_length_resets_without_copyout() {
            let mut fixture = Fixture::new();
            let mut output = [0xa5; FRAME_CAPACITY];
            fixture.inject(&[1; 14], 0);
            fixture.inject(&[2; 14], 1);
            assert_eq!(receive(&mut output), Err(INVALID));
            assert_eq!(output, [0xa5; FRAME_CAPACITY]);
            assert_eq!(io::STATE.lock().unwrap().capr.len(), 1);
            assert_eq!(io::STATE.lock().unwrap().resets, 0);
            assert_eq!(receive(&mut output), Ok(Some(14)));
            assert_eq!(&output[..14], &[2; 14]);
            fixture.inject(&[3; 1515], 1);
            output.fill(0xa5);
            assert_eq!(receive(&mut output), Err(INVALID));
            assert_eq!(output, [0xa5; FRAME_CAPACITY]);
            assert_eq!(io::STATE.lock().unwrap().resets, 1);
            fixture.next = 0;
            fixture.inject(&[4; 1514], 1);
            assert_eq!(receive(&mut output), Ok(Some(1514)));
            assert_eq!(&output[..1514], &[4; 1514]);
        }
    }
}
