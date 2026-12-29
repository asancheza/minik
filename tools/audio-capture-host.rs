//! HOST register/DMA model around the REAL AC97 playback/capture drivers.
//! This proves software contracts, not actual codec/VM microphone availability.
#![allow(static_mut_refs, dead_code)]
extern crate minik_abi;
use std::sync::atomic::{AtomicU64, Ordering};
#[macro_export]
macro_rules! log { ($($arg:tt)*) => { eprint!($($arg)*) }; }
mod clock {
    use super::*;
    pub static NOW: AtomicU64 = AtomicU64::new(1000);
    pub fn millis() -> u64 {
        NOW.fetch_add(1, Ordering::SeqCst)
    }
}
mod display {
    pub fn check(pid: u64) -> Result<(), i64> {
        if pid == 99 {
            Ok(())
        } else {
            Err(minik_abi::PERMISSION)
        }
    }
}
mod memory {
    #[repr(align(4096))]
    struct Pages([[u8; 4096]; 128]);
    static mut PAGES: Pages = Pages([[0; 4096]; 128]);
    static mut USED: [bool; 128] = [false; 128];
    pub static mut FAIL_AFTER: usize = usize::MAX;
    pub unsafe fn allocate_dma_pages(_: usize) -> Result<u64, i64> {
        if count() == FAIL_AFTER {
            return Err(minik_abi::NO_MEMORY);
        }
        let index = (1..128).find(|i| !USED[*i]).ok_or(minik_abi::NO_MEMORY)?;
        USED[index] = true;
        Ok(index as u64 * 4096)
    }
    pub unsafe fn release_dma_pages(page: u64, _: usize) {
        assert!(USED[page as usize / 4096], "double release");
        USED[page as usize / 4096] = false;
    }
    pub unsafe fn direct(page: u64) -> *mut u8 {
        PAGES.0[page as usize / 4096].as_mut_ptr()
    }
    pub unsafe fn count() -> usize {
        USED.iter().filter(|n| **n).count()
    }
}
mod io {
    pub static mut REGS: [u32; 65536] = [0; 65536];
    pub static mut PCI: u32 = 0;
    pub static mut HANG_STOP: bool = false;
    pub unsafe fn inl(port: u16) -> u32 {
        if port == 0xcfc {
            if (PCI >> 8) & 0x7ff != 8 {
                return u32::MAX;
            }
            return match PCI & 0xfc {
                0 => 0x24158086,
                4 => 5 | 1 << 10,
                0x10 => 0x1001,
                0x14 => 0x2001,
                _ => 0,
            };
        }
        REGS[port as usize]
    }
    pub unsafe fn inb(port: u16) -> u8 {
        inl(port) as u8
    }
    pub unsafe fn inw(port: u16) -> u16 {
        inl(port) as u16
    }
    pub unsafe fn outl(port: u16, value: u32) {
        if port == 0xcf8 {
            PCI = value;
        } else {
            REGS[port as usize] = value;
        }
    }
    pub unsafe fn outw(port: u16, value: u16) {
        if port == 0x2006 || port == 0x2016 {
            REGS[port as usize] &= !(value as u32 & 0x1c);
        } else {
            REGS[port as usize] = value as u32;
        }
    }
    pub unsafe fn outb(port: u16, value: u8) {
        if port == 0x200b || port == 0x201b {
            let base = port - 11;
            if value == 0 {
                if !(HANG_STOP && port == 0x200b) {
                    REGS[(base + 6) as usize] |= 1;
                }
            } else if value == 2 {
                REGS[(base + 4) as usize] = 0;
                REGS[(base + 6) as usize] = 1;
                REGS[(base + 8) as usize] = if port == 0x200b { 2048 } else { 0 };
            } else if value == 1 {
                REGS[(base + 6) as usize] &= !1;
            }
            REGS[port as usize] = if value == 2 { 0 } else { value as u32 };
        } else {
            REGS[port as usize] = value as u32;
        }
    }
}
#[path = "../kernel/src/audio.rs"]
mod audio;
#[path = "../kernel/src/audio_input.rs"]
mod audio_input;

#[test]
fn actual_driver_consumption_adc_session_errors_and_reclaim() {
    use minik_abi::*;
    unsafe {
        assert_eq!(
            audio::capture_open(99, CAPTURE_MICROPHONE),
            Err(UNAVAILABLE)
        );
        io::REGS[0x2030] = 0x100;
        io::REGS[0x1026] = 1;
        io::REGS[0x2006] = 1;
        audio::init().unwrap();
        assert_eq!(memory::count(), 33);
        assert_eq!(audio::capture_open(98, CAPTURE_INTERNAL), Err(PERMISSION));
        audio::open(8, 48000, 2, 16).unwrap();
        let submitted = [1u8, 0, 2, 0, 3, 0, 4, 0, 5, 0, 6, 0, 7, 0, 8, 0];
        audio::write(8, &submitted).unwrap();
        let first = audio::capture_open(99, CAPTURE_INTERNAL).unwrap();
        assert_eq!(audio::capture_open(99, CAPTURE_MICROPHONE), Err(BUSY));
        assert_eq!(
            audio::capture_read(99, first).unwrap().frames,
            0,
            "queued is not played"
        );
        io::REGS[0x2018] = 8;
        audio::control(8, AUDIO_PLAY, 0).unwrap();
        io::REGS[0x2018] = 0;
        assert_eq!(
            audio::capture_read(99, first).unwrap().frames,
            0,
            "zero PICB during DMA startup is not consumed output"
        );
        io::REGS[0x2018] = 4;
        let p = audio::capture_read(99, first).unwrap();
        assert_eq!(p.frames, 2);
        assert_eq!(&p.samples[..4], &[1, 2, 3, 4]);
        assert_eq!(
            audio::capture_read(99, first).unwrap().frames,
            0,
            "do not duplicate partial samples"
        );
        io::REGS[0x2018] = 0;
        io::REGS[0x2016] = 5;
        let p = audio::capture_read(99, first).unwrap();
        assert_eq!(p.frames, 2);
        assert_eq!(&p.samples[..4], &[5, 6, 7, 8]);
        audio::capture_close(99, first).unwrap();
        assert_eq!(
            audio::status(8).unwrap().played_frames,
            4,
            "capture never owns playback"
        );
        audio::close(8).unwrap();
        memory::FAIL_AFTER = 36;
        assert_eq!(audio::capture_open(99, CAPTURE_MICROPHONE), Err(NO_MEMORY));
        assert_eq!(memory::count(), 33, "partial ADC allocation reclaimed");
        memory::FAIL_AFTER = usize::MAX;
        let next = audio::capture_open(99, CAPTURE_MICROPHONE).unwrap();
        assert_ne!(first, next);
        assert_eq!(memory::count(), 66);
        assert_eq!(
            audio::capture_close(99, first),
            Err(PERMISSION),
            "retired handle cannot close new WM client"
        );
        let bdl = io::REGS[0x2000] as u64;
        let page = memory::direct(bdl).cast::<u32>().read() as u64;
        let pcm = memory::direct(page).cast::<i16>();
        for (i, sample) in [10, 20, 30, 40].into_iter().enumerate() {
            pcm.add(i).write(sample);
        }
        io::REGS[0x2008] = 0;
        assert_eq!(
            audio::capture_read(99, next).unwrap().frames,
            0,
            "zero PICB before the first loaded descriptor is not ADC samples"
        );
        io::REGS[0x2008] = 2044;
        let p = audio::capture_read(99, next).unwrap();
        assert_eq!(p.source, CAPTURE_MICROPHONE);
        assert_eq!(p.frames, 2);
        assert_eq!(
            &p.samples[..4],
            &[10, 20, 30, 40],
            "real DMA bytes, no generated waveform"
        );
        assert_eq!(audio::capture_read(99, next).unwrap().frames, 0);
        io::REGS[0x2004] = 31;
        io::REGS[0x2008] = 0;
        io::REGS[0x2006] = 5;
        let p = audio::capture_read(99, next).unwrap();
        assert_eq!(p.overruns, 1);
        assert!(p.dropped_frames > 0);
        audio::capture_retire(99);
        assert_eq!(memory::count(), 33, "retirement releases all input DMA");
        assert_eq!(audio::capture_read(99, next).err(), Some(PERMISSION));
        audio::open(8, 48000, 2, 16).unwrap();
        audio::write(8, &submitted).unwrap();
        io::REGS[0x2018] = 8;
        audio::control(8, AUDIO_PLAY, 0).unwrap();
        io::REGS[0x2018] = 4;
        assert_eq!(audio::status(8).unwrap().played_frames, 2);
        let both = audio::capture_open(99, CAPTURE_BOTH).unwrap();
        assert_eq!(
            audio::capture_read(99, both).unwrap().frames,
            0,
            "no historical PCM on opt-in"
        );
        io::REGS[0x2018] = 2;
        io::REGS[0x2008] = 2046;
        let p = audio::capture_read(99, both).unwrap();
        assert_eq!((p.source, p.frames), (CAPTURE_INTERNAL, 1));
        assert_eq!(&p.samples[..2], &[5, 6]);
        let p = audio::capture_read(99, both).unwrap();
        assert_eq!(
            (p.source, p.frames),
            (CAPTURE_MICROPHONE, 1),
            "both sources remain distinguishable"
        );
        io::REGS[0x2006] = 16;
        assert_eq!(audio::capture_read(99, both).err(), Some(UNAVAILABLE));
        audio::capture_close(99, both).unwrap();
        assert_eq!(
            memory::count(),
            33,
            "input error still reclaims DMA on close"
        );
        assert_eq!(audio::status(8).unwrap().played_frames, 3);
        audio::close(8).unwrap();
        let last = audio::capture_open(99, CAPTURE_MICROPHONE).unwrap();
        io::HANG_STOP = true;
        assert_eq!(audio::capture_close(99, last), Err(TIMED_OUT));
        assert_eq!(
            memory::count(),
            66,
            "non-halting DMA is quarantined, never freed"
        );
        assert_eq!(audio::capture_open(99, CAPTURE_MICROPHONE), Err(TIMED_OUT));
    }
}
