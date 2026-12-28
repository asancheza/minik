use super::{
    columns,
    editor::Editor,
    line,
    monitor::{Monitor, HISTORY},
    native::State,
    preview, Mode,
};
use crate::desktop::Text;
use core::fmt::Write;
use minik_gui::{Box2, Canvas, Fault, Op, View};
use minik_user as os;

#[derive(Clone, Copy)]
struct Palette {
    main: u32,
    card: u32,
    sidebar: u32,
    ink: u32,
    muted: u32,
    line: u32,
    blue: u32,
    teal: u32,
    violet: u32,
}
impl Palette {
    fn new(light: bool) -> Self {
        if light {
            Self {
                main: 0xf3f5f9,
                card: 0xffffff,
                sidebar: 0xe8ebf1,
                ink: 0x20293b,
                muted: 0x667084,
                line: 0xdce2eb,
                blue: 0x1952b3,
                teal: 0x167e85,
                violet: 0x7859b5,
            }
        } else {
            Self {
                main: 0x202127,
                card: 0x292b33,
                sidebar: 0x24262e,
                ink: 0xf0f2f8,
                muted: 0xa9b0c1,
                line: 0x3b3e4a,
                blue: 0x508aee,
                teal: 0x5cbec2,
                violet: 0xaf92ec,
            }
        }
    }
}
struct Paint<'a> {
    canvas: Canvas<'a>,
    view: View,
    p: Palette,
}
impl Paint<'_> {
    fn round(
        &mut self,
        x: u16,
        y: u16,
        w: u16,
        h: u16,
        color: u32,
        radius: u8,
    ) -> Result<(), Fault> {
        if x >= self.view.width || y >= self.view.height || w == 0 || h == 0 {
            return Ok(());
        }
        self.canvas.push(Op::Rounded(
            Box2 {
                x,
                y,
                w: w.min(self.view.width - x),
                h: h.min(self.view.height - y),
            },
            color,
            radius,
        ))
    }
    fn text(&mut self, x: u16, y: u16, size: u8, text: &str, color: u32) -> Result<(), Fault> {
        if !text.is_ascii() {
            return Err(Fault::Text);
        }
        if x >= self.view.width || y + minik_gui::text_height(size) > self.view.height {
            return Ok(());
        }
        let advance = (u16::from(size) * 3 + 4) / 5;
        let count = usize::from((self.view.width - x) / advance)
            .min(96)
            .min(text.len());
        if count == 0 {
            return Ok(());
        }
        self.canvas.push(Op::Text {
            x,
            y,
            size,
            text: &text[..count],
            color,
        })
    }
    fn rule(&mut self, x0: u16, y0: u16, x1: u16, y1: u16, color: u32) -> Result<(), Fault> {
        if x0 >= self.view.width || y0 >= self.view.height {
            return Ok(());
        }
        self.canvas.push(Op::Line {
            x0,
            y0,
            x1: x1.min(self.view.width - 1),
            y1: y1.min(self.view.height - 1),
            color,
        })
    }
    fn button(&mut self, x: u16, y: u16, w: u16, label: &str, active: bool) -> Result<(), Fault> {
        self.round(
            x,
            y,
            w,
            32,
            if active { self.p.blue } else { self.p.card },
            8,
        )?;
        self.text(
            x + 10,
            y + 8,
            12,
            label,
            if active { 0xffffff } else { self.p.ink },
        )
    }
    fn icon(&mut self, x: u16, y: u16, mode: Mode) -> Result<(), Fault> {
        self.round(x, y, 34, 34, self.p.card, 9)?;
        match mode {
            Mode::Disk => {
                self.round(x + 5, y + 9, 24, 18, self.p.muted, 4)?;
                self.rule(x + 9, y + 15, x + 25, y + 15, self.p.card)?;
                self.round(x + 22, y + 21, 3, 3, self.p.teal, 1)?;
            }
            Mode::Editor => {
                self.round(x + 8, y + 5, 18, 25, self.p.blue, 3)?;
                for row in 0..3 {
                    self.rule(x + 11, y + 12 + row * 5, x + 22, y + 12 + row * 5, 0xffffff)?;
                }
            }
            Mode::Monitor => {
                for (i, (height, color)) in
                    [(10, self.p.blue), (21, self.p.teal), (15, self.p.violet)]
                        .into_iter()
                        .enumerate()
                {
                    self.round(x + 7 + i as u16 * 7, y + 28 - height, 4, height, color, 1)?;
                }
            }
        }
        Ok(())
    }
    fn card(
        &mut self,
        x: u16,
        y: u16,
        w: u16,
        label: &str,
        value: &str,
        detail: &str,
        accent: u32,
    ) -> Result<(), Fault> {
        self.round(x, y, w, 98, self.p.card, 12)?;
        self.round(x + 12, y + 16, 3, 64, accent, 1)?;
        self.text(x + 24, y + 14, 12, label, self.p.muted)?;
        self.text(x + 24, y + 38, 16, value, self.p.ink)?;
        self.text(x + 24, y + 72, 8, detail, self.p.muted)
    }
    fn footer(&mut self, status: &str) -> Result<(), Fault> {
        let y = self.view.height.saturating_sub(52);
        self.round(0, y, self.view.width, 52, self.p.main, 0)?;
        self.rule(0, y, self.view.width - 1, y, self.p.line)?;
        let width = usize::from(self.view.width.saturating_sub(32) / 8)
            .max(1)
            .min(96);
        let split = width.min(status.len());
        self.text(16, y + 7, 12, &status[..split], self.p.muted)?;
        if split < status.len() {
            self.text(16, y + 27, 12, &status[split..], self.p.muted)?;
        }
        Ok(())
    }
}
pub fn sidebar(view: View) -> u16 {
    if view.width >= 700 {
        152
    } else {
        0
    }
}
pub fn table_top(view: View) -> u16 {
    if view.width >= 700 {
        338
    } else {
        350
    }
}
pub fn editor_left(editor: &Editor, view: View) -> usize {
    let width = usize::from(view.width.saturating_sub(88) / 10).max(1);
    columns(&editor.document.bytes[editor.document.line_start()..editor.document.cursor])
        .saturating_sub(width - 1)
}
pub fn editor_bottom(editor: &Editor, view: View) -> u16 {
    view.height
        .saturating_sub(if editor.status.as_str().is_empty() {
            48
        } else {
            84
        })
}
pub fn editor_rows(editor: &Editor, view: View) -> usize {
    usize::from(editor_bottom(editor, view).saturating_sub(108) / 22).max(1)
}
pub fn dialog(view: View) -> (u16, u16, u16) {
    let width = view.width.saturating_sub(32).min(520);
    (
        (view.width - width) / 2,
        view.height.saturating_sub(160) / 2,
        width,
    )
}
fn numeric(value: u64) -> Text<32> {
    let mut text = Text::default();
    write!(text, "{}", value).expect("u64 number");
    text
}
fn bytes(value: u64) -> Text<32> {
    let mut text = Text::default();
    if value >= 1024 * 1024 {
        write!(
            text,
            "{}.{} MiB",
            value / (1024 * 1024),
            value % (1024 * 1024) * 10 / (1024 * 1024)
        )
        .expect("byte size");
    } else {
        write!(text, "{} KiB", value / 1024).expect("byte size");
    }
    text
}
fn header(paint: &mut Paint<'_>, mode: Mode, x: u16) -> Result<(), Fault> {
    paint.icon(x + 20, 18, mode)?;
    paint.text(
        x + 68,
        22,
        if paint.view.width >= 700 {
            24
        } else if mode == Mode::Editor {
            12
        } else {
            16
        },
        mode.title(),
        paint.p.ink,
    )
}
fn disk(paint: &mut Paint<'_>, info: Option<os::StorageInfo>) -> Result<(), Fault> {
    let side = sidebar(paint.view);
    if side != 0 {
        paint.round(0, 0, side, paint.view.height - 52, paint.p.sidebar, 0)?;
        paint.text(16, 24, 12, "STORAGE", paint.p.muted)?;
        if info.is_some_and(|s| s.sectors != 0) {
            paint.round(10, 66, side - 20, 64, paint.p.blue, 9)?;
            paint.text(24, 80, 16, "Minik disk", 0xffffff)?;
            paint.text(24, 108, 8, "Native block device", 0xffffff)?;
        } else {
            paint.text(16, 78, 12, "No device", paint.p.muted)?;
        }
    }
    header(paint, Mode::Disk, side)?;
    paint.button(paint.view.width - 108, 18, 88, "Refresh", true)?;
    let x = side + 20;
    let w = paint.view.width - x - 20;
    paint.round(x, 82, w, 124, paint.p.card, 12)?;
    paint.text(x + 20, 100, 16, "Backing device", paint.p.ink)?;
    let Some(info) = info else {
        paint.text(x + 20, 140, 16, "Unavailable", paint.p.muted)?;
        return Ok(());
    };
    if info.sectors != 0 {
        let capacity = bytes(info.sectors.saturating_mul(512));
        paint.text(x + 20, 134, 24, capacity.as_str(), paint.p.ink)?;
        paint.text(
            x + 20,
            172,
            12,
            "Device bytes; not filesystem free space",
            paint.p.muted,
        )?;
    } else {
        paint.text(x + 20, 134, 16, "No block device reported", paint.p.muted)?;
    }
    paint.round(x, 222, w, 116, paint.p.card, 12)?;
    paint.text(x + 20, 238, 16, "Filesystem entry occupancy", paint.p.ink)?;
    if info.mounted != 0 && info.total_nodes != 0 {
        let bar = w.saturating_sub(40);
        paint.round(x + 20, 274, bar, 14, paint.p.line, 7)?;
        let used =
            (u64::from(bar) * info.used_nodes.min(info.total_nodes) / info.total_nodes) as u16;
        if used != 0 {
            paint.round(x + 20, 274, used, 14, paint.p.blue, 7)?;
        }
        let mut text = Text::<96>::default();
        write!(
            text,
            "{} used / {} total entries",
            info.used_nodes, info.total_nodes
        )
        .expect("entry counts");
        paint.text(x + 20, 306, 12, text.as_str(), paint.p.muted)?;
    } else {
        paint.text(
            x + 20,
            284,
            12,
            "Unmounted; occupancy unavailable",
            paint.p.muted,
        )?;
    }
    if paint.view.height >= 590 {
        let third = (w - 16) / 3;
        let capacity = bytes(info.file_capacity);
        paint.card(
            x,
            354,
            third,
            "Mount",
            if info.mounted != 0 {
                "/data"
            } else {
                "Unmounted"
            },
            "Native MinikFS",
            paint.p.blue,
        )?;
        paint.card(
            x + third + 8,
            354,
            third,
            "Access",
            if info.readonly != 0 {
                "Read only"
            } else {
                "Writable"
            },
            "This app never writes",
            paint.p.teal,
        )?;
        paint.card(
            x + 2 * (third + 8),
            354,
            third,
            "File limit",
            capacity.as_str(),
            "Per-file capacity",
            paint.p.violet,
        )?;
        let mut detail = Text::<96>::default();
        write!(
            detail,
            "Generation {} / backend error {}",
            info.generation, info.error
        )
        .expect("storage state");
        paint.text(x + 20, 476, 12, detail.as_str(), paint.p.muted)?;
        paint.text(
            x + 20,
            504,
            12,
            "Used/free bytes, partitions and device type: not exposed",
            paint.p.muted,
        )?;
    } else {
        let mut text = Text::<96>::default();
        write!(
            text,
            "{} / {} / file max {} KiB",
            if info.mounted != 0 {
                "/data"
            } else {
                "Unmounted"
            },
            if info.readonly != 0 {
                "read only"
            } else {
                "writable"
            },
            info.file_capacity / 1024
        )
        .expect("storage compact");
        paint.text(x + 8, 358, 12, text.as_str(), paint.p.ink)?;
        paint.text(
            x + 8,
            388,
            12,
            "Entries are not used/free bytes.",
            paint.p.muted,
        )?;
    }
    Ok(())
}
fn editor(paint: &mut Paint<'_>, editor: &mut Editor) -> Result<(), Fault> {
    header(paint, Mode::Editor, 0)?;
    paint.button(paint.view.width - 196, 18, 84, "Open", false)?;
    paint.button(paint.view.width - 104, 18, 84, "Save", editor.editable)?;
    paint.round(12, 70, paint.view.width - 24, 30, paint.p.sidebar, 8)?;
    let mut tab = Text::<160>::default();
    write!(
        tab,
        "{}{}",
        if editor.path.as_str().is_empty() {
            "No file loaded"
        } else {
            editor.path.as_str().rsplit('/').next().expect("file path")
        },
        if editor.document.dirty { " *" } else { "" }
    )
    .expect("file tab");
    paint.text(24, 77, 12, tab.as_str(), paint.p.ink)?;
    if editor.opening {
        paint.round(12, 110, paint.view.width - 24, 74, paint.p.card, 10)?;
        paint.text(24, 120, 12, "Open file", paint.p.muted)?;
        paint.text(24, 150, 16, editor.requested.as_str(), paint.p.ink)?;
        return Ok(());
    }
    let top = 108;
    let bottom = editor_bottom(editor, paint.view);
    paint.round(
        12,
        top,
        paint.view.width - 24,
        bottom.saturating_sub(top),
        paint.p.card,
        10,
    )?;
    paint.round(12, top, 38, bottom.saturating_sub(top), paint.p.sidebar, 0)?;
    let rows = editor_rows(editor, paint.view);
    let (cursor_row, _) = super::line_column(&editor.document);
    if cursor_row < editor.scroll {
        editor.scroll = cursor_row;
    }
    if cursor_row >= editor.scroll + rows {
        editor.scroll = cursor_row + 1 - rows;
    }
    let left = editor_left(editor, paint.view);
    let width = usize::from(paint.view.width.saturating_sub(88) / 10).min(96);
    for row in 0..rows.min(29) {
        let number = editor.scroll + row;
        let Some((start, end)) = line(&editor.document.bytes[..editor.document.len], number) else {
            break;
        };
        let y = top + row as u16 * 22;
        if number == cursor_row && editor.editable {
            paint.round(50, y, paint.view.width - 62, 22, paint.p.main, 0)?;
        }
        let gutter = numeric(number as u64 + 1);
        paint.text(17, y + 3, 12, gutter.as_str(), paint.p.muted)?;
        let text = preview(&editor.document.bytes[start..end], left, width);
        let comment = editor.path.as_str().ends_with(".rs")
            || editor.path.as_str().ends_with(".c")
            || editor.path.as_str().ends_with(".h");
        let color = if comment && text.as_str().trim_start().starts_with("//") {
            paint.p.muted
        } else if comment && text.as_str().trim_start().starts_with("#") {
            paint.p.violet
        } else if comment
            && ["fn ", "pub ", "let ", "struct ", "return ", "int ", "void "]
                .iter()
                .any(|word| text.as_str().trim_start().starts_with(word))
        {
            paint.p.blue
        } else {
            paint.p.ink
        };
        paint.text(60, y + 1, 16, text.as_str(), color)?;
        if number == cursor_row && editor.editable && paint.view.focused {
            let column =
                columns(&editor.document.bytes[start..editor.document.cursor]).saturating_sub(left);
            let x = 60 + column as u16 * 10;
            paint.rule(x, y + 2, x, y + 19, paint.p.blue)?;
        }
    }
    let cursor = &editor.document.bytes[editor.document.line_start()..editor.document.cursor];
    let column = core::str::from_utf8(cursor)
        .map_err(|_| Fault::Text)?
        .chars()
        .count();
    let mut status = Text::<96>::default();
    write!(
        status,
        "Ln {}  Col {}  | UTF-8{} | {} bytes{}",
        cursor_row + 1,
        column + 1,
        if editor.utf8_fallback {
            " read-only preview"
        } else {
            " / ASCII input"
        },
        editor.document.len,
        if editor.document.dirty {
            " / Modified"
        } else {
            ""
        }
    )
    .expect("editor position");
    paint.text(20, bottom + 10, 12, status.as_str(), paint.p.muted)
}
fn monitor(paint: &mut Paint<'_>, monitor: &Monitor) -> Result<(), Fault> {
    let side = sidebar(paint.view);
    let sections = ["Overview", "CPU", "Memory", "Network", "Disk I/O"];
    if side != 0 {
        paint.round(0, 0, side, paint.view.height - 52, paint.p.sidebar, 0)?;
        paint.text(16, 24, 12, "MONITOR", paint.p.muted)?;
        for (index, title) in sections.iter().enumerate() {
            let y = 80 + index as u16 * 40;
            if index == monitor.section {
                paint.round(10, y, side - 20, 34, paint.p.blue, 8)?;
            }
            paint.text(
                22,
                y + 8,
                12,
                title,
                if index == monitor.section {
                    0xffffff
                } else {
                    paint.p.ink
                },
            )?;
        }
    } else {
        for (index, title) in sections.iter().enumerate() {
            let x = 12 + index as u16 * 66;
            paint.round(
                x,
                52,
                62,
                26,
                if index == monitor.section {
                    paint.p.blue
                } else {
                    paint.p.card
                },
                7,
            )?;
            paint.text(
                x + 5,
                59,
                8,
                title,
                if index == monitor.section {
                    0xffffff
                } else {
                    paint.p.ink
                },
            )?;
        }
    }
    header(paint, Mode::Monitor, side)?;
    paint.round(paint.view.width - 168, 20, 148, 32, paint.p.card, 9)?;
    paint.text(
        paint.view.width - 158,
        28,
        12,
        if monitor.query.as_str().is_empty() {
            "Search name/PID"
        } else {
            monitor.query.as_str()
        },
        paint.p.muted,
    )?;
    let x = side + 20;
    let w = paint.view.width - x - 20;
    let mut cpu = Text::<32>::default();
    write!(cpu, "{} CPUs", monitor.cpu_count).expect("CPU count");
    let memory = monitor.memory.map(|m| {
        bytes(
            m.total_frames
                .saturating_sub(m.free_frames)
                .saturating_mul(4096),
        )
    });
    let packets = monitor
        .network
        .map(|n| numeric(n.received.saturating_add(n.transmitted)));
    if side != 0 {
        let third = (w - 16) / 3;
        paint.card(
            x,
            82,
            third,
            "Physical memory used",
            memory.as_ref().map_or("Unavailable", |v| v.as_str()),
            "All system frames",
            paint.p.blue,
        )?;
        paint.card(
            x + third + 8,
            82,
            third,
            "CPU boundary counters",
            if monitor.cpu_count == 0 {
                "Unavailable"
            } else {
                cpu.as_str()
            },
            "Not utilization percent",
            paint.p.violet,
        )?;
        paint.card(
            x + 2 * (third + 8),
            82,
            third,
            "Network packets",
            packets.as_ref().map_or("Unavailable", |v| v.as_str()),
            "Cumulative RX + TX",
            paint.p.teal,
        )?;
    } else {
        let half = (w - 8) / 2;
        paint.card(
            x,
            88,
            half,
            "Memory used",
            memory.as_ref().map_or("Unavailable", |v| v.as_str()),
            "System frames",
            paint.p.blue,
        )?;
        paint.card(
            x + half + 8,
            88,
            half,
            "CPU counters",
            if monitor.cpu_count == 0 {
                "Unavailable"
            } else {
                cpu.as_str()
            },
            "Not CPU percent",
            paint.p.violet,
        )?;
    }
    let graph_y = if side != 0 { 196 } else { 202 };
    paint.round(x, graph_y, w, 122, paint.p.card, 12)?;
    let graph_title = match monitor.section {
        1 => "CPU boundary time / us per sample",
        3 => "Packets since preceding measured sample",
        4 => "Completed I/O requests / cumulative process counters",
        _ => "Physical used memory / frames",
    };
    paint.text(x + 16, graph_y + 12, 12, graph_title, paint.p.muted)?;
    if monitor.section == 4 {
        let total = monitor.processes[..monitor.count]
            .iter()
            .fold(0u64, |sum, p| sum.saturating_add(p.io_completed));
        let value = numeric(total);
        paint.text(x + 16, graph_y + 46, 24, value.as_str(), paint.p.ink)?;
        paint.text(
            x + 16,
            graph_y + 88,
            8,
            "Snapshot of first 16 processes; no byte/rate estimate",
            paint.p.muted,
        )?;
    } else if monitor.samples < 2 {
        paint.text(
            x + 16,
            graph_y + 50,
            12,
            "Waiting for another measured sample",
            paint.p.muted,
        )?;
    } else {
        let start = HISTORY - monitor.samples + 1;
        let value = |index: usize| {
            let sample = monitor.history[index];
            match monitor.section {
                1 => Some(sample.user.saturating_add(sample.kernel)),
                3 => sample.packets,
                _ => Some(sample.used_frames),
            }
        };
        let maximum = (start..HISTORY).filter_map(value).max();
        if let Some(maximum) = maximum {
            let span = w.saturating_sub(32);
            let max = maximum.max(1);
            paint.rule(
                x + 16,
                graph_y + 100,
                x + w - 16,
                graph_y + 100,
                paint.p.line,
            )?;
            for index in start + 1..HISTORY {
                if let (Some(a), Some(b)) = (value(index - 1), value(index)) {
                    let at = |i: usize| {
                        x + 16 + ((i - start) as u16 * span / (HISTORY - start - 1).max(1) as u16)
                    };
                    let height = |v: u64| (v.min(max).saturating_mul(64) / max) as u16;
                    paint.rule(
                        at(index - 1),
                        graph_y + 100 - height(a),
                        at(index),
                        graph_y + 100 - height(b),
                        paint.p.blue,
                    )?;
                }
            }
            let label = numeric(maximum);
            paint.text(x + 16, graph_y + 40, 8, label.as_str(), paint.p.muted)?;
        } else {
            paint.text(
                x + 16,
                graph_y + 50,
                12,
                "Counter unavailable; no synthetic graph",
                paint.p.muted,
            )?;
        }
    }
    let top = table_top(paint.view);
    let bottom = paint.view.height - 56;
    if top + 28 >= bottom {
        return Ok(());
    }
    paint.round(x, top, w, bottom - top, paint.p.card, 10)?;
    let positions = [x + 12, x + w * 42 / 100, x + w * 57 / 100, x + w * 77 / 100];
    let titles = ["Process", "PID", "Owned frames", "CPU us"];
    for index in 0..4 {
        let mut text = Text::<24>::default();
        write!(
            text,
            "{}{}",
            titles[index],
            if monitor.sort == index {
                if monitor.descending {
                    " v"
                } else {
                    " ^"
                }
            } else {
                ""
            }
        )
        .expect("sort title");
        paint.text(positions[index], top + 8, 8, text.as_str(), paint.p.muted)?;
    }
    paint.rule(x, top + 28, x + w - 1, top + 28, paint.p.line)?;
    let (indices, count) = monitor.indices();
    let offset = monitor.offset.min(count.saturating_sub(1));
    let rows = usize::from((bottom - top - 28) / 24).min(16);
    for (row, &index) in indices[offset..count].iter().take(rows).enumerate() {
        let process = &monitor.processes[index];
        let y = top + 30 + row as u16 * 24;
        if row % 2 == 1 {
            paint.round(x + 2, y, w - 4, 24, paint.p.main, 0)?;
        }
        let name = preview(Monitor::name(process), 0, usize::from(w * 39 / 100 / 8));
        let pid = numeric(process.pid);
        let frames = numeric(process.owned_frames);
        let time = numeric(process.user_us.saturating_add(process.kernel_us));
        for (column, text) in [name.as_str(), pid.as_str(), frames.as_str(), time.as_str()]
            .into_iter()
            .enumerate()
        {
            paint.text(positions[column], y + 4, 12, text, paint.p.ink)?;
        }
    }
    if count == 0 {
        paint.text(x + 16, top + 42, 12, "No matching processes", paint.p.muted)?;
    }
    Ok(())
}
pub fn render(state: &mut State, view: View) -> Result<usize, Fault> {
    let State {
        mode,
        editor: model,
        monitor: processes,
        storage,
        status,
        confirmation,
        frame,
        ..
    } = state;
    let p = Palette::new(view.light);
    let mut paint = Paint {
        canvas: Canvas::new(frame, view, p.main)?,
        view,
        p,
    };
    if view.width < 300 || view.height < 320 {
        paint.text(12, 24, 12, "Resize for full controls", p.ink)?;
    } else {
        match mode {
            Mode::Disk => disk(&mut paint, *storage)?,
            Mode::Editor => editor(&mut paint, model)?,
            Mode::Monitor => monitor(&mut paint, processes)?,
        }
        let status = match mode {
            Mode::Disk => status.as_str(),
            Mode::Editor => model.status.as_str(),
            Mode::Monitor => processes.status.as_str(),
        };
        if !status.is_empty() {
            paint.footer(status)?;
        }
    }
    if *confirmation {
        let (left, top, width) = dialog(view);
        paint.round(left, top, width, 148, p.card, 12)?;
        paint.text(left + 16, top + 14, 16, "Unsaved changes", p.ink)?;
        paint.text(
            left + 16,
            top + 44,
            12,
            "S saves / D discards / C cancels",
            p.muted,
        )?;
        paint.text(left + 16, top + 72, 8, model.status.as_str(), p.muted)?;
        let third = width / 3;
        paint.button(left + 8, top + 100, third - 12, "Cancel", false)?;
        paint.button(left + third + 4, top + 100, third - 8, "Discard", false)?;
        paint.button(left + third * 2 + 4, top + 100, third - 12, "Save", true)?;
    }
    Ok(paint.canvas.finish().len())
}
