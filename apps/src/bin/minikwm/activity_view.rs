use super::{Rect, Row};
use core::fmt::Write;
use minik_apps::desktop::Text;
use minik_user as os;

const PROCESSES: usize = 16;
const CPUS: usize = 4;
const HISTORY: usize = 40;

pub struct Activity {
    processes: [os::RuntimeProcessInfo; PROCESSES],
    count: usize,
    cpus: [os::RuntimeCpuInfo; CPUS],
    cpu_count: usize,
    memory: Option<os::RuntimeMemoryInfo>,
    history: [(u64, u64); HISTORY],
    samples: usize,
    query: Text<32>,
    sort: usize,
    descending: bool,
    offset: usize,
    memory_tab: bool,
    status: Text<192>,
    last_sample: Option<u64>,
    dirty: bool,
}
impl Activity {
    #[inline(never)]
    pub fn new() -> Self {
        let mut activity = Self {
            processes: [os::RuntimeProcessInfo::default(); PROCESSES],
            count: 0,
            cpus: [os::RuntimeCpuInfo::default(); CPUS],
            cpu_count: 0,
            memory: None,
            history: [(0, 0); HISTORY],
            samples: 0,
            query: Text::default(),
            sort: 0,
            descending: false,
            offset: 0,
            memory_tab: false,
            status: Text::default(),
            last_sample: None,
            dirty: true,
        };
        activity.service();
        activity
    }
    fn error(&mut self, operation: &str, error: i64) {
        self.status.set("").expect("empty");
        write!(
            self.status,
            "{} unavailable: {} ({})",
            operation,
            os::error_message(error),
            error
        )
        .expect("bounded status");
        os::eprintln!("activity: {}", self.status.as_str());
    }
    fn sample(&mut self) -> os::Result<()> {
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
        let mut cpus = [os::RuntimeCpuInfo::default(); CPUS];
        let mut cpu_count = 0;
        let mut delta = (0u64, 0u64);
        for (index, target) in cpus.iter_mut().enumerate() {
            match os::runtime::cpu_info(index)? {
                Some(cpu) => {
                    if self.last_sample.is_some()
                        && index < self.cpu_count
                        && cpu.logical_id == self.cpus[index].logical_id
                    {
                        delta.0 = delta
                            .0
                            .saturating_add(cpu.user_us.saturating_sub(self.cpus[index].user_us));
                        delta.1 = delta.1.saturating_add(
                            cpu.kernel_us.saturating_sub(self.cpus[index].kernel_us),
                        );
                    }
                    *target = cpu;
                    cpu_count += 1;
                }
                None => break,
            }
        }
        let memory = os::runtime::memory_info()?;
        if self.last_sample.is_some() && self.cpu_count == cpu_count {
            self.history.rotate_left(1);
            self.history[HISTORY - 1] = delta;
            self.samples = (self.samples + 1).min(HISTORY);
        }
        self.processes = processes;
        self.count = count;
        self.cpus = cpus;
        self.cpu_count = cpu_count;
        self.memory = Some(memory);
        self.status
            .set("GPU / energy / threads / calibrated CPU %: unavailable")
            .expect("bounded");
        Ok(())
    }
    pub fn service(&mut self) {
        let now = match os::monotonic_ms() {
            Ok(now) => now,
            Err(error) => {
                self.error("Clock", error);
                self.dirty = true;
                return;
            }
        };
        if self
            .last_sample
            .is_some_and(|last| now.saturating_sub(last) < 1000)
        {
            return;
        }
        match self.sample() {
            Ok(()) => self.trace(),
            Err(error) => {
                self.count = 0;
                self.cpu_count = 0;
                self.memory = None;
                self.samples = 0;
                self.error("Native counters", error);
            }
        }
        self.last_sample = Some(now);
        self.dirty = true;
    }
    pub fn take_dirty(&mut self) -> bool {
        core::mem::replace(&mut self.dirty, false)
    }
    fn name(process: &os::RuntimeProcessInfo) -> &str {
        let end = process
            .name
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(process.name.len());
        core::str::from_utf8(&process.name[..end]).unwrap_or("[non-UTF8 name]")
    }
    fn indices(&self) -> ([usize; PROCESSES], usize) {
        let mut indices = [0; PROCESSES];
        let mut count = 0;
        for (index, process) in self.processes[..self.count].iter().enumerate() {
            let mut pid: Text<24> = Text::default();
            write!(pid, "{}", process.pid).expect("PID");
            if matches_query(Self::name(process), self.query.as_str())
                || pid.as_str().contains(self.query.as_str())
            {
                indices[count] = index;
                count += 1;
            }
        }
        indices[..count].sort_unstable_by(|&a, &b| {
            let a = &self.processes[a];
            let b = &self.processes[b];
            let order = match self.sort {
                1 => Self::name(a).cmp(Self::name(b)),
                2 => a.user_us.cmp(&b.user_us),
                3 => a.kernel_us.cmp(&b.kernel_us),
                4 => a.owned_frames.cmp(&b.owned_frames),
                _ => a.pid.cmp(&b.pid),
            }
            .then(a.pid.cmp(&b.pid));
            if self.descending {
                order.reverse()
            } else {
                order
            }
        });
        (indices, count)
    }
    pub fn key(&mut self, key: u16, bytes: &[u8]) {
        if key & 128 != 0 && key < 256 {
            return;
        }
        match key {
            0x148 => self.offset = self.offset.saturating_sub(1),
            0x150 => self.offset = (self.offset + 1).min(PROCESSES - 1),
            _ => match bytes {
                b"\x1b" => {
                    self.query.set("").expect("empty");
                    self.offset = 0;
                }
                b"\x08" | b"\x7f" => {
                    self.query.pop();
                    self.offset = 0;
                }
                b"\t" => self.memory_tab = !self.memory_tab,
                b"\r" => {
                    self.sort = (self.sort + 1) % 5;
                    self.descending = !self.descending;
                }
                _ => {
                    for &byte in bytes {
                        if !self.query.push(byte) {
                            self.status
                                .set("Search limit: 32 printable ASCII characters")
                                .expect("bounded");
                        }
                    }
                    self.offset = 0;
                }
            },
        }
        self.dirty = true;
        self.trace();
    }
    pub fn click(&mut self, x: i32, y: i32, r: Rect) {
        if y >= r.y + 54 && y < r.y + 88 {
            if x < r.x + 120 {
                self.memory_tab = false;
            } else if x < r.x + 240 {
                self.memory_tab = true;
            } else if x >= r.x + r.w - 48 {
                self.query.set("").expect("empty");
                self.offset = 0;
            }
        }
        if y >= r.y + 122 && y < r.y + 152 {
            let local = x - r.x - 16;
            let column = if local < 60 {
                0
            } else if local < r.w - 360 {
                1
            } else if local < r.w - 260 {
                2
            } else if local < r.w - 160 {
                3
            } else {
                4
            };
            if self.sort == column {
                self.descending = !self.descending;
            } else {
                self.sort = column;
                self.descending = column >= 2;
            }
        }
        self.dirty = true;
        self.trace();
    }
    pub fn trace(&self) {
        let (_, filtered) = self.indices();
        os::println!("activity-ui: processes={} filtered={} cpus={} history={} query={} sort={} descending={} memory={} status={}",
            self.count, filtered, self.cpu_count, self.samples, self.query.as_str(),
            self.sort, self.descending, self.memory.is_some(), self.status.as_str());
        for cpu in &self.cpus[..self.cpu_count] {
            os::println!(
                "activity-cpu: id={} user-us={} kernel-us={} sample-us={}",
                cpu.logical_id,
                cpu.user_us,
                cpu.kernel_us,
                cpu.sample_us
            );
        }
        if let Some(m) = self.memory {
            os::println!(
                "activity-memory: total={} free={} owned={} live={}",
                m.total_frames,
                m.free_frames,
                m.process_owned_frames,
                m.live_processes
            );
        }
        for p in &self.processes[..self.count] {
            os::println!(
                "activity-process: pid={} user-us={} kernel-us={} owned={} name={}",
                p.pid,
                p.user_us,
                p.kernel_us,
                p.owned_frames,
                Self::name(p)
            );
        }
    }
    pub fn draw(&self, row: &mut Row<'_>, r: Rect, light: bool) {
        let bg = if light { 0xf5f6fa } else { 0x20252b };
        let card = if light { 0xffffff } else { 0x2b3139 };
        let fg = if light { 0x222a36 } else { 0xf0f2f5 };
        let muted = if light { 0x596574 } else { 0xa9b5c4 };
        row.rect(r, bg);
        for (i, text) in ["CPU", "Memory"].iter().enumerate() {
            let b = Rect {
                x: r.x + 16 + i as i32 * 112,
                y: r.y + 54,
                w: 104,
                h: 34,
            };
            row.rounded(
                b,
                12,
                if self.memory_tab == (i == 1) {
                    0x677be8
                } else {
                    card
                },
                255,
            );
            row.text(
                b.x + 18,
                b.y + 7,
                text,
                if self.memory_tab == (i == 1) {
                    0xffffff
                } else {
                    fg
                },
            );
        }
        let search = Rect {
            x: r.x + 256,
            y: r.y + 54,
            w: r.w - 272,
            h: 34,
        };
        row.rounded(search, 12, card, 255);
        row.text(
            search.x + 12,
            search.y + 7,
            if self.query.as_str().is_empty() {
                "Type to search name / PID"
            } else {
                self.query.as_str()
            },
            muted,
        );
        row.text(search.x + search.w - 24, search.y + 7, "x", muted);
        row.text(
            r.x + 20,
            r.y + 96,
            "Native boundary counters / not calibrated CPU utilization",
            muted,
        );
        let columns = [16, 76, r.w - 344, r.w - 244, r.w - 144];
        for (i, title) in ["PID", "Process name", "User ms", "Kernel ms", "Owned KiB"]
            .iter()
            .enumerate()
        {
            row.text(
                r.x + columns[i],
                r.y + 128,
                title,
                if i == self.sort { 0x8498ff } else { fg },
            );
        }
        let (indices, count) = self.indices();
        let visible = ((r.h - 330) / 30).max(1) as usize;
        let offset = self.offset.min(count.saturating_sub(visible));
        for (line, &index) in indices[offset..count].iter().take(visible).enumerate() {
            let p = &self.processes[index];
            let y = r.y + 156 + line as i32 * 30;
            row.rounded(
                Rect {
                    x: r.x + 12,
                    y,
                    w: r.w - 24,
                    h: 28,
                },
                4,
                if line % 2 == 0 { card } else { bg },
                255,
            );
            let values = [
                p.pid,
                0,
                p.user_us / 1000,
                p.kernel_us / 1000,
                p.owned_frames.saturating_mul(4),
            ];
            for i in 0..5 {
                let mut text: Text<32> = Text::default();
                if i == 1 {
                    let name = Self::name(p);
                    let max = ((r.w - 424) / 10).max(1) as usize;
                    let end = name.char_indices().nth(max).map_or(name.len(), |(i, _)| i);
                    row.text(r.x + columns[i], y + 5, &name[..end], fg);
                } else {
                    write!(text, "{}", values[i]).expect("counter");
                    row.text(r.x + columns[i], y + 5, text.as_str(), fg);
                }
            }
        }
        if count == 0 {
            row.text(
                r.x + 20,
                r.y + 170,
                "No matching processes / Esc clears search",
                muted,
            );
        }
        let bottom = r.y + r.h - 164;
        row.rounded(
            Rect {
                x: r.x + 16,
                y: bottom,
                w: r.w - 32,
                h: 106,
            },
            12,
            card,
            255,
        );
        let mut text: Text<128> = Text::default();
        if let Some(m) = self.memory {
            write!(
                text,
                "{} CPUs / {} live / free {} KiB / total {} KiB",
                self.cpu_count,
                m.live_processes,
                m.free_frames.saturating_mul(4),
                m.total_frames.saturating_mul(4)
            )
            .expect("bounded");
        } else {
            text.set("System memory: unavailable").expect("bounded");
        }
        row.text(r.x + 28, bottom + 10, text.as_str(), fg);
        if self.memory_tab {
            text.set("").expect("empty");
            if let Some(m) = self.memory {
                write!(
                    text,
                    "Process-owned {} KiB / includes page tables; not RSS",
                    m.process_owned_frames.saturating_mul(4)
                )
                .expect("bounded");
                row.text(r.x + 28, bottom + 40, text.as_str(), muted);
                let width = r.w - 64;
                row.rounded(
                    Rect {
                        x: r.x + 28,
                        y: bottom + 76,
                        w: width,
                        h: 12,
                    },
                    5,
                    bg,
                    255,
                );
                if m.total_frames > 0 {
                    row.rect(
                        Rect {
                            x: r.x + 28,
                            y: bottom + 76,
                            w: (m.process_owned_frames.min(m.total_frames) * width as u64
                                / m.total_frames) as i32,
                            h: 12,
                        },
                        0x8498ff,
                    );
                }
            }
        } else {
            let max = self
                .history
                .iter()
                .map(|(a, b)| a.saturating_add(*b))
                .max()
                .unwrap_or(0);
            text.set("").expect("empty");
            write!(
                text,
                "Boundary deltas / user blue / kernel amber / peak {} us",
                max
            )
            .expect("bounded");
            row.text(r.x + 28, bottom + 34, text.as_str(), muted);
            let width = r.w - 64;
            for index in HISTORY - self.samples..HISTORY {
                let (user, kernel) = self.history[index];
                let x = r.x + 28 + index as i32 * width / HISTORY as i32;
                let h = (user.saturating_add(kernel) * 34 / max.max(1)) as i32;
                let kh = (kernel * 34 / max.max(1)) as i32;
                let w = (width / HISTORY as i32 - 2).max(1);
                row.rect(
                    Rect {
                        x,
                        y: bottom + 96 - h,
                        w,
                        h: h - kh,
                    },
                    0x8498ff,
                );
                row.rect(
                    Rect {
                        x,
                        y: bottom + 96 - kh,
                        w,
                        h: kh,
                    },
                    0xf0b759,
                );
            }
        }
        row.text(r.x + 20, r.y + r.h - 48, self.status.as_str(), muted);
        row.text(
            r.x + 20,
            r.y + r.h - 24,
            "1s sampling / headers sort / arrows scroll / Tab tabs / read only",
            muted,
        );
    }
}
fn matches_query(name: &str, query: &str) -> bool {
    query.is_empty()
        || name
            .as_bytes()
            .windows(query.len())
            .any(|part| part.eq_ignore_ascii_case(query.as_bytes()))
}
