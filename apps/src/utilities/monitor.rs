use super::matches;
use crate::desktop::Text;
use core::{cmp::Ordering, fmt::Write};
use minik_user as os;

pub const PROCESSES: usize = 16;
pub const HISTORY: usize = 40;
#[derive(Clone, Copy, Default)]
pub struct Sample {
    pub user: u64,
    pub kernel: u64,
    pub used_frames: u64,
    pub packets: Option<u64>,
}
pub struct Monitor {
    pub processes: [os::RuntimeProcessInfo; PROCESSES],
    pub count: usize,
    cpus: [os::RuntimeCpuInfo; 4],
    pub cpu_count: usize,
    pub memory: Option<os::RuntimeMemoryInfo>,
    pub network: Option<os::NetworkInfo>,
    pub history: [Sample; HISTORY],
    pub samples: usize,
    pub section: usize,
    pub query: Text<32>,
    pub sort: usize,
    pub descending: bool,
    pub offset: usize,
    pub status: Text<192>,
}
impl Monitor {
    #[inline(never)]
    pub fn new() -> Self {
        Self {
            processes: [os::RuntimeProcessInfo::default(); PROCESSES],
            count: 0,
            cpus: [os::RuntimeCpuInfo::default(); 4],
            cpu_count: 0,
            memory: None,
            network: None,
            history: [Sample::default(); HISTORY],
            samples: 0,
            section: 0,
            query: Text::default(),
            sort: 0,
            descending: false,
            offset: 0,
            status: Text::default(),
        }
    }
    fn snapshot(&mut self) -> os::Result<()> {
        let mut processes = [os::RuntimeProcessInfo::default(); PROCESSES];
        let mut count = 0;
        for (index, target) in processes.iter_mut().enumerate() {
            match os::runtime::process_info(index)? {
                Some(process) => {
                    *target = process;
                    count += 1;
                }
                None => break,
            }
        }
        let mut cpus = [os::RuntimeCpuInfo::default(); 4];
        let mut cpu_count = 0;
        let mut delta = Sample::default();
        for (index, target) in cpus.iter_mut().enumerate() {
            match os::runtime::cpu_info(index)? {
                Some(cpu) => {
                    if self.samples != 0
                        && index < self.cpu_count
                        && cpu.logical_id == self.cpus[index].logical_id
                    {
                        delta.user += cpu.user_us.saturating_sub(self.cpus[index].user_us);
                        delta.kernel += cpu.kernel_us.saturating_sub(self.cpus[index].kernel_us);
                    }
                    *target = cpu;
                    cpu_count += 1;
                }
                None => break,
            }
        }
        let memory = os::runtime::memory_info()?;
        delta.used_frames = memory.total_frames.saturating_sub(memory.free_frames);
        let network = match os::network_info() {
            Ok(network) => Some(network),
            Err(error) => {
                write!(
                    self.status,
                    "Network unavailable: {} ({}). ",
                    os::error_message(error),
                    error
                )
                .expect("bounded network status");
                os::eprintln!("app-monitor: {}", self.status.as_str());
                None
            }
        };
        if let (Some(previous), Some(current)) = (self.network, network) {
            if current.received >= previous.received && current.transmitted >= previous.transmitted
            {
                delta.packets = Some(
                    current.received - previous.received + current.transmitted
                        - previous.transmitted,
                );
            }
        }
        if self.samples != 0 && self.cpu_count != cpu_count {
            delta.user = 0;
            delta.kernel = 0;
            self.samples = 0;
        }
        self.history.rotate_left(1);
        self.history[HISTORY - 1] = delta;
        self.samples = (self.samples + 1).min(HISTORY);
        self.processes = processes;
        self.count = count;
        self.cpus = cpus;
        self.cpu_count = cpu_count;
        self.memory = Some(memory);
        self.network = network;
        self.status
            .write_str("CPU % / GPU / energy unavailable. Snapshot: up to 16 processes.")
            .expect("bounded");
        Ok(())
    }
    pub fn sample(&mut self) {
        self.status.set("").expect("empty");
        if let Err(error) = self.snapshot() {
            self.count = 0;
            self.cpu_count = 0;
            self.memory = None;
            self.network = None;
            self.samples = 0;
            self.status.set("").expect("empty");
            write!(
                self.status,
                "Native counters unavailable: {} ({})",
                os::error_message(error),
                error
            )
            .expect("bounded error");
            os::eprintln!("app-monitor: {}", self.status.as_str());
        }
        super::native::trace(format_args!(
            "app-monitor: sample={} processes={} cpus={} memory={} query={}",
            self.samples,
            self.count,
            self.cpu_count,
            self.memory.is_some(),
            self.query.as_str()
        ));
    }
    pub fn name(process: &os::RuntimeProcessInfo) -> &[u8] {
        let end = process
            .name
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(process.name.len());
        &process.name[..end]
    }
    pub fn indices(&self) -> ([usize; PROCESSES], usize) {
        let mut result = [0; PROCESSES];
        let mut count = 0;
        for (index, process) in self.processes[..self.count].iter().enumerate() {
            let mut pid = Text::<24>::default();
            write!(pid, "{}", process.pid).expect("u64 PID");
            if matches(Self::name(process), self.query.as_str().as_bytes())
                || matches(pid.as_str().as_bytes(), self.query.as_str().as_bytes())
            {
                result[count] = index;
                count += 1;
            }
        }
        result[..count].sort_unstable_by(|&a, &b| {
            let (a, b) = (&self.processes[a], &self.processes[b]);
            let order = match self.sort {
                1 => a.pid.cmp(&b.pid),
                2 => a.owned_frames.cmp(&b.owned_frames),
                3 => (a.user_us + a.kernel_us).cmp(&(b.user_us + b.kernel_us)),
                _ => Self::name(a).cmp(Self::name(b)),
            };
            let order = if order == Ordering::Equal {
                a.pid.cmp(&b.pid)
            } else {
                order
            };
            if self.descending {
                order.reverse()
            } else {
                order
            }
        });
        (result, count)
    }
    pub fn sort_by(&mut self, column: usize) {
        self.descending = self.sort == column && !self.descending;
        self.sort = column;
        self.offset = 0;
        os::eprintln!(
            "app-monitor: sort={} descending={}",
            column,
            self.descending
        );
    }
    pub fn key(&mut self, scan: u32, bytes: &[u8]) {
        if scan < 256 && scan & 128 != 0 {
            return;
        }
        match scan {
            329 | 328 => self.offset = self.offset.saturating_sub(1),
            337 | 336 => self.offset = (self.offset + 1).min(self.count.saturating_sub(1)),
            _ if bytes == [9] => self.sort_by((self.sort + 1) % 4),
            _ => {
                for &byte in bytes {
                    match byte {
                        12 | 27 => self.query.set("").expect("empty"),
                        8 | 127 => self.query.pop(),
                        32..=126 => {
                            if !self.query.push(byte) {
                                self.status
                                    .set("Search is limited to 32 ASCII characters.")
                                    .expect("bounded");
                                os::eprintln!("app-monitor: search capacity reached");
                            }
                        }
                        _ => (),
                    }
                }
                self.offset = 0;
            }
        }
    }
}
