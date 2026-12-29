//! HOST-only deterministic file/device fixtures. Never built into Minik.
pub mod os {
    extern crate std;
    pub(crate) use std::eprintln;
    use std::{
        cell::RefCell,
        collections::{BTreeMap, VecDeque},
        string::{String, ToString},
        vec::Vec,
    };
    pub type Result<T> = core::result::Result<T, i64>;
    pub const INVALID: i64 = -1;
    pub const NOT_FOUND: i64 = -2;
    pub const TOO_LARGE: i64 = -4;
    pub const IS_DIR: i64 = -6;
    pub const EXISTS: i64 = -7;
    pub const WOULD_BLOCK: i64 = -11;
    pub const TIMED_OUT: i64 = -13;
    pub const UNAVAILABLE: i64 = -23;
    pub const BUSY: i64 = -42;
    pub const DISK_IO: i64 = -81;
    pub const FS_VERSION: i64 = -83;
    pub const OPEN_READ: u64 = 1;
    pub const OPEN_WRITE: u64 = 2;
    pub const OPEN_CREATE: u64 = 4;
    pub const OPEN_EXCLUSIVE: u64 = 32;
    pub const FD_TRUNCATE: u64 = 232;
    pub const CAPTURE_MICROPHONE: u64 = 2;
    pub const AUDIO_PLAY: u64 = 1;
    pub const AUDIO_PAUSE: u64 = 2;
    pub const AUDIO_DRAIN: u64 = 4;
    pub const AUDIO_RUNNING: u64 = 2;
    pub const AUDIO_DRAINED: u64 = 4;
    pub const AUDIO_FAILED: u64 = 8;
    #[derive(Clone, Copy)]
    pub struct AudioPacket {
        pub source: u64,
        pub frames: u64,
        pub dropped_frames: u64,
        pub overruns: u64,
        pub samples: [i16; 2048],
    }
    impl AudioPacket {
        pub const EMPTY: Self = Self {
            source: 0,
            frames: 0,
            dropped_frames: 0,
            overruns: 0,
            samples: [0; 2048],
        };
    }
    pub struct DirectoryEntry {
        pub name: [u8; 48],
        pub kind: u64,
    }
    pub struct Stat {
        pub size: u64,
    }
    #[derive(Default)]
    pub struct State {
        pub files: BTreeMap<String, Vec<u8>>,
        fds: BTreeMap<u64, (String, usize)>,
        next_fd: u64,
        directory: bool,
        pub now: u64,
        pub limit: usize,
        pub capacity_queries: Vec<(String, bool)>,
        pub capacity_error: Option<i64>,
        pub create_error: Option<i64>,
        pub unlink_error: Option<i64>,
        pub capture_attempts: usize,
        pub input_owned: bool,
        pub output_owned: bool,
        pub packets: VecDeque<AudioPacket>,
        pub output_samples: Vec<i16>,
        pub running: bool,
        pub draining: bool,
        pub played: u64,
        pub write_budget: Option<usize>,
        pub flush_failure: bool,
        pub flush_failure_at: Option<usize>,
        pub flushes: usize,
        pub legacy_fs: bool,
    }
    std::thread_local! { static STATE: RefCell<State> = RefCell::new(State::default()); }
    pub fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
        STATE.with(|s| f(&mut s.borrow_mut()))
    }
    pub fn reset() {
        with(|s| {
            *s = State {
                limit: 2 * 1024 * 1024,
                now: 1,
                ..State::default()
            }
        });
    }
    pub fn open_fds() -> usize {
        with(|s| s.fds.len())
    }
    pub fn fixture_pcm(frames: usize) {
        with(|s| {
            let mut p = AudioPacket::EMPTY;
            p.frames = frames as u64;
            p.source = CAPTURE_MICROPHONE;
            for (i, sample) in p.samples[..frames * 2].iter_mut().enumerate() {
                *sample = if i % 2 == 0 { -1234 } else { 3210 };
            }
            s.packets.push_back(p);
        });
    }
    pub fn monotonic_ms() -> Result<u64> {
        Ok(with(|s| s.now))
    }
    pub fn error_message(_: i64) -> &'static str {
        "HOST injected error"
    }
    pub fn create(path: &str, directory: bool) -> Result<()> {
        with(|s| {
            if directory {
                if s.directory {
                    return Err(EXISTS);
                }
                s.directory = true;
            } else {
                if s.files.contains_key(path) {
                    return Err(EXISTS);
                }
                s.files.insert(path.to_string(), Vec::new());
            }
            Ok(())
        })
    }
    pub fn open(path: &str, _: u64) -> Result<u64> {
        with(|s| {
            if !s.files.contains_key(path) {
                return Err(NOT_FOUND);
            }
            s.next_fd += 1;
            s.fds.insert(s.next_fd, (path.to_string(), 0));
            Ok(s.next_fd)
        })
    }
    pub fn open_mode(path: &str, flags: u64, mode: u64) -> Result<u64> {
        assert_eq!(flags, OPEN_WRITE | OPEN_CREATE | OPEN_EXCLUSIVE);
        assert_eq!(mode, 0o600);
        with(|s| {
            if s.files.contains_key(path) || (path == super::super::ROOT && s.directory) {
                return Err(EXISTS);
            }
            if path.rsplit_once('/').map(|(parent, _)| parent) != Some(super::super::ROOT)
                || !s.directory
            {
                return Err(NOT_FOUND);
            }
            if let Some(error) = s.create_error {
                return Err(error);
            }
            s.files.insert(path.to_string(), Vec::new());
            s.next_fd += 1;
            s.fds.insert(s.next_fd, (path.to_string(), 0));
            Ok(s.next_fd)
        })
    }
    pub fn close(fd: u64) -> Result<()> {
        with(|s| s.fds.remove(&fd).map(|_| ()).ok_or(INVALID))
    }
    pub fn chmod_fd(_: u64, _: u64) -> Result<()> {
        Ok(())
    }
    pub fn file_limit(path: &str) -> Result<usize> {
        with(|s| {
            let regular = s.files.contains_key(path);
            s.capacity_queries.push((path.to_string(), regular));
            if path == super::super::ROOT && s.directory {
                return Err(IS_DIR);
            }
            if !regular
                && !(s.directory
                    && path.rsplit_once('/').map(|(parent, _)| parent)
                        == Some(super::super::ROOT))
            {
                return Err(NOT_FOUND);
            }
            if let Some(error) = s.capacity_error {
                return Err(error);
            }
            Ok(s.limit)
        })
    }
    pub fn read(fd: u64, bytes: &mut [u8]) -> Result<usize> {
        with(|s| {
            let (path, offset) = s.fds.get_mut(&fd).ok_or(INVALID)?;
            let data = s.files.get(path).ok_or(NOT_FOUND)?;
            let n = bytes.len().min(data.len().saturating_sub(*offset));
            bytes[..n].copy_from_slice(&data[*offset..*offset + n]);
            *offset += n;
            Ok(n)
        })
    }
    pub fn write_fd(fd: u64, bytes: &[u8]) -> Result<usize> {
        with(|s| {
            let (path, offset) = s.fds.get_mut(&fd).ok_or(INVALID)?;
            let mut n = bytes.len();
            if let Some(budget) = &mut s.write_budget {
                if *budget == 0 {
                    return Err(DISK_IO);
                }
                n = n.min(*budget);
                *budget -= n;
            }
            let data = s.files.get_mut(path).ok_or(NOT_FOUND)?;
            data.resize(data.len().max(*offset + n), 0);
            data[*offset..*offset + n].copy_from_slice(&bytes[..n]);
            *offset += n;
            Ok(n)
        })
    }
    pub fn write_all(fd: u64, mut bytes: &[u8]) -> Result<()> {
        while !bytes.is_empty() {
            let n = write_fd(fd, bytes)?;
            bytes = &bytes[n..];
        }
        Ok(())
    }
    pub fn seek(fd: u64, at: i64, _: u64) -> Result<usize> {
        with(|s| {
            s.fds.get_mut(&fd).ok_or(INVALID)?.1 = at as usize;
            Ok(at as usize)
        })
    }
    pub fn unlink(path: &str) -> Result<()> {
        with(|s| {
            if let Some(error) = s.unlink_error {
                return Err(error);
            }
            s.files.remove(path).map(|_| ()).ok_or(NOT_FOUND)
        })
    }
    pub fn rename_no_replace(from: &str, to: &str) -> Result<()> {
        with(|s| {
            if from == to && s.directory && from == super::super::ROOT {
                return Err(if s.legacy_fs { FS_VERSION } else { EXISTS });
            }
            if s.files.contains_key(to) {
                return Err(EXISTS);
            }
            let data = s.files.remove(from).ok_or(NOT_FOUND)?;
            s.files.insert(to.to_string(), data);
            for (path, _) in s.fds.values_mut() {
                if path == from {
                    *path = to.to_string();
                }
            }
            Ok(())
        })
    }
    pub fn storage_flush() -> Result<()> {
        if with(|s| {
            s.flushes += 1;
            s.flush_failure || s.flush_failure_at == Some(s.flushes)
        }) {
            Err(DISK_IO)
        } else {
            Ok(())
        }
    }
    pub fn read_dir(_: &str, index: usize) -> Result<Option<DirectoryEntry>> {
        with(|s| {
            Ok(s.files.keys().nth(index).map(|p| {
                let file = p.rsplit('/').next().unwrap().as_bytes();
                let mut name = [0; 48];
                name[..file.len()].copy_from_slice(file);
                DirectoryEntry { name, kind: 0 }
            }))
        })
    }
    pub unsafe fn raw_syscall(op: u64, fd: u64, length: u64, _: u64, _: u64) -> i64 {
        assert_eq!(op, FD_TRUNCATE);
        with(|s| {
            let path = &s.fds.get(&fd).unwrap().0;
            s.files.get_mut(path).unwrap().resize(length as usize, 0);
        });
        0
    }
    pub mod control {
        use super::*;
        pub fn chmod(_: &str, _: u64) -> Result<()> {
            Ok(())
        }
        pub fn fstat(fd: u64) -> Result<Stat> {
            with(|s| {
                Ok(Stat {
                    size: s
                        .files
                        .get(&s.fds.get(&fd).ok_or(INVALID)?.0)
                        .ok_or(NOT_FOUND)?
                        .len() as u64,
                })
            })
        }
    }
    pub mod audio {
        use super::*;
        pub struct Capture;
        impl Capture {
            pub fn open(source: u64) -> Result<Self> {
                assert_eq!(source, CAPTURE_MICROPHONE);
                with(|s| {
                    s.capture_attempts += 1;
                    if s.input_owned {
                        Err(BUSY)
                    } else {
                        s.input_owned = true;
                        Ok(Self)
                    }
                })
            }
            pub fn read(&self, p: &mut AudioPacket) -> Result<()> {
                *p = with(|s| s.packets.pop_front().unwrap_or(AudioPacket::EMPTY));
                Ok(())
            }
            pub fn close(self) -> Result<()> {
                drop(self);
                Ok(())
            }
        }
        impl Drop for Capture {
            fn drop(&mut self) {
                with(|s| s.input_owned = false);
            }
        }
        pub struct Output;
        pub struct Status {
            pub flags: u64,
            pub error: i64,
            pub played_frames: u64,
            pub queued_frames: u64,
        }
        impl Output {
            pub fn open() -> Result<Self> {
                with(|s| {
                    if s.output_owned {
                        return Err(BUSY);
                    }
                    s.output_owned = true;
                    s.running = false;
                    s.draining = false;
                    s.played = 0;
                    s.output_samples.clear();
                    Ok(Self)
                })
            }
            pub fn write(&self, pcm: &[i16]) -> Result<usize> {
                with(|s| s.output_samples.extend_from_slice(pcm));
                Ok(pcm.len())
            }
            pub fn status(&self) -> Result<Status> {
                Ok(with(|s| Status {
                    flags: if s.running { AUDIO_RUNNING } else { 0 }
                        | if s.draining && s.played == s.output_samples.len() as u64 / 2 {
                            AUDIO_DRAINED
                        } else {
                            0
                        },
                    error: 0,
                    played_frames: s.played,
                    queued_frames: s.output_samples.len() as u64 / 2 - s.played,
                }))
            }
            pub fn control(&self, op: u64, _: u64) -> Result<()> {
                with(|s| match op {
                    AUDIO_PLAY => s.running = true,
                    AUDIO_PAUSE => s.running = false,
                    AUDIO_DRAIN => s.draining = true,
                    _ => panic!("unexpected output control"),
                });
                Ok(())
            }
        }
        impl Drop for Output {
            fn drop(&mut self) {
                with(|s| s.output_owned = false);
            }
        }
    }
}
