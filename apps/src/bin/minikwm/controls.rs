use super::{menu::Action, music_view::Playback, ui, widgets::Widgets, Rect, Row};
use core::fmt::Write;
use minik_apps::desktop::{Focus, Text};

pub struct State<'a> {
    pub light: bool,
    pub accent: u32,
    pub widgets: bool,
    pub cpu: &'a str,
    pub memory: &'a str,
    pub network: &'a str,
    pub network_detail: &'a str,
    pub audio: Option<(u16, bool)>,
    pub audio_status: &'a str,
    pub focus: Focus,
    pub quiet: u64,
    pub music: Option<Playback>,
}

pub fn bounds(width: i32) -> Rect {
    Rect {
        x: (width - 404).max(0),
        y: 44,
        w: 384,
        h: 672,
    }
}

pub fn toggle_rect(width: i32) -> Rect {
    Rect {
        x: Widgets::header_bounds(width).x - 44,
        y: 0,
        w: 32,
        h: 32,
    }
}

fn item(width: i32, index: usize) -> Rect {
    let x = bounds(width).x;
    match index {
        0 | 1 => Rect {
            x: x + 16 + index as i32 * 184,
            y: 88,
            w: 168,
            h: 56,
        },
        2 => Rect {
            x: x + 16,
            y: 668,
            w: 352,
            h: 32,
        },
        3 | 4 => Rect {
            x: x + 16 + (index - 3) as i32 * 184,
            y: 386,
            w: 168,
            h: 30,
        },
        5 => Rect {
            x: x + 16,
            y: 340,
            w: 72,
            h: 32,
        },
        6 => Rect {
            x: x + 100,
            y: 340,
            w: 32,
            h: 32,
        },
        7 => Rect {
            x: x + 320,
            y: 340,
            w: 32,
            h: 32,
        },
        8..=10 => Rect {
            x: x + 24 + (index - 8) as i32 * 108,
            y: 214,
            w: 100,
            h: 32,
        },
        _ => unreachable!("bounded control index"),
    }
}

pub fn item_at(width: i32, x: i32, y: i32) -> Option<usize> {
    (0..11).find(|index| item(width, *index).contains(x, y))
}

pub fn click(width: i32, x: i32, y: i32, music: bool, audio: bool) -> Option<Action> {
    let slider = Rect {
        x: bounds(width).x + 144,
        y: 340,
        w: 164,
        h: 32,
    };
    if audio && slider.contains(x, y) {
        return Some(Action::Volume(
            ((x - slider.x) * 1000 / (slider.w - 1)) as u16,
        ));
    }
    match item_at(width, x, y)? {
        0 => Some(Action::Theme),
        1 => Some(Action::Widgets),
        2 => Some(Action::Settings),
        3 => Some(Action::OpenMusic),
        4 if music => Some(Action::Music(b" ")),
        5 if audio => Some(Action::MasterMute),
        6 if audio => Some(Action::MasterStep(false)),
        7 if audio => Some(Action::MasterStep(true)),
        8 => Some(Action::Focus(1)),
        9 => Some(Action::Focus(2)),
        10 => Some(Action::Focus(0)),
        _ => None,
    }
}

fn text(row: &mut Row<'_>, x: i32, y: i32, value: &str, color: u32, width: i32) {
    let mut advance = 0;
    let mut len = value
        .bytes()
        .take_while(|&b| {
            advance += ui::ui_advance(b);
            advance <= width
        })
        .count();
    while !value.is_char_boundary(len) {
        len -= 1;
    }
    row.ui_text(x, y, &value[..len], color);
}

pub fn draw(row: &mut Row<'_>, width: i32, state: State<'_>, selected: usize) {
    let panel = bounds(width);
    if row.y < panel.y || row.y >= panel.y + panel.h + 8 {
        return;
    }
    let ink = if state.light { 0x263044 } else { 0xf0f4fc };
    let muted = if state.light { 0x637087 } else { 0xa9b5c9 };
    let surface = if state.light { 0xf1f4f9 } else { 0x222c3b };
    let card = if state.light { 0xffffff } else { 0x344155 };
    row.icon_round(
        Rect {
            x: panel.x + 4,
            y: panel.y + 6,
            ..panel
        },
        20,
        0,
        80,
    );
    row.icon_round(panel, 20, 0x8494af, 185);
    row.icon_round(
        Rect {
            x: panel.x + 1,
            y: panel.y + 1,
            w: panel.w - 2,
            h: panel.h - 2,
        },
        19,
        surface,
        245,
    );
    row.text(panel.x + 18, 57, "Control Center", ink);
    for (y, h) in [(156, 106), (274, 166), (452, 64), (526, 64), (602, 54)] {
        row.icon_round(
            Rect {
                x: panel.x + 16,
                y,
                w: 352,
                h,
            },
            13,
            card,
            255,
        );
    }
    for index in 0..11 {
        let r = item(width, index);
        let enabled = (index != 4 || state.music.is_some())
            && (!(5..=7).contains(&index) || state.audio.is_some());
        let active = match index {
            8 => state.focus == Focus::Manual,
            9 => matches!(state.focus, Focus::Until(_)),
            10 => state.focus == Focus::Off,
            _ => false,
        };
        row.icon_round(
            r,
            8,
            if enabled && selected == index {
                state.accent
            } else if active {
                0x506c99
            } else {
                surface
            },
            255,
        );
        let label = match index {
            0 if state.light => "Light appearance",
            0 => "Dark appearance",
            1 if state.widgets => "Widgets shown",
            1 => "Widgets hidden",
            2 => "System settings",
            3 => "Open Music",
            4 if state.music.is_some_and(|m| m.playing) => "Pause Music",
            4 => "Play Music",
            5 if state.audio.is_some_and(|a| a.1) => "Unmute",
            5 => "Mute",
            6 => "-",
            7 => "+",
            8 => "Manual",
            9 => "1 hour",
            _ => "Off",
        };
        row.ui_text(
            r.x + 12,
            r.y + if index < 2 { 18 } else { 6 },
            label,
            if !enabled {
                muted
            } else if selected == index || active {
                0xffffff
            } else {
                ink
            },
        );
    }
    row.ui_text(panel.x + 50, 165, "Focus", ink);
    let cy = row.y - 175;
    for dx in -7..=7 {
        if dx * dx + cy * cy <= 49 && (dx - 3) * (dx - 3) + (cy + 2) * (cy + 2) > 36 {
            row.rect(
                Rect {
                    x: panel.x + 32 + dx,
                    y: row.y,
                    w: 1,
                    h: 1,
                },
                ink,
            );
        }
    }
    let mut focus = Text::<64>::default();
    let mode = match state.focus {
        Focus::Off => "Off",
        Focus::Manual => "Manual",
        Focus::Until(_) => "1 hour",
    };
    if state.quiet > 999_999 {
        write!(focus, "{} / >999999 quiet", mode)
    } else {
        write!(focus, "{} / {} quiet", mode, state.quiet)
    }
    .expect("bounded");
    text(row, panel.x + 150, 165, focus.as_str(), muted, 202);
    row.sized_text(
        panel.x + 30,
        190,
        "Terminal alerts only; media continues",
        muted,
        12,
    );
    row.ui_text(panel.x + 30, 283, "Sound", ink);
    if let Some(music) = state.music {
        text(row, panel.x + 110, 283, music.title, ink, 242);
        let mut status = Text::<96>::default();
        write!(
            status,
            "{} / track {}%{}",
            music.status,
            music.volume / 10,
            if music.muted { " muted" } else { "" }
        )
        .expect("bounded");
        text(row, panel.x + 30, 419, status.as_str(), muted, 320);
    }
    text(row, panel.x + 30, 310, state.audio_status, muted, 320);
    let slider = Rect {
        x: panel.x + 144,
        y: 353,
        w: 164,
        h: 6,
    };
    row.icon_round(slider, 3, 0x68758c, 255);
    if let Some((volume, _)) = state.audio {
        row.icon_round(
            Rect {
                w: slider.w * i32::from(volume) / 1000,
                ..slider
            },
            3,
            0x81aeff,
            255,
        );
        row.circle(
            slider.x + (slider.w - 1) * i32::from(volume) / 1000,
            slider.y + 3,
            5,
            ink,
        );
    }
    text(row, panel.x + 30, 458, state.network, ink, 320);
    text(row, panel.x + 30, 487, state.network_detail, muted, 320);
    text(row, panel.x + 30, 531, state.cpu, ink, 320);
    text(row, panel.x + 30, 560, state.memory, muted, 320);
    row.rounded_border(
        Rect {
            x: panel.x + 30,
            y: 609,
            w: 23,
            h: 12,
        },
        3,
        1,
        muted,
        255,
    );
    row.rect(
        Rect {
            x: panel.x + 54,
            y: 613,
            w: 2,
            h: 4,
        },
        muted,
    );
    row.line((panel.x + 36, 612), (panel.x + 46, 618), muted);
    row.line((panel.x + 36, 618), (panel.x + 46, 612), muted);
    row.ui_text(panel.x + 66, 605, "Battery: unavailable", ink);
    row.sized_text(panel.x + 66, 629, "No guest battery telemetry", muted, 12);
}
