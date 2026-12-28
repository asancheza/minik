use super::{menu::Action, music_view::Playback, widgets::Widgets, Rect, Row};
use core::fmt::Write;
use minik_apps::desktop::Text;

pub struct State<'a> {
    pub light: bool,
    pub accent: u32,
    pub widgets: bool,
    pub cpu: &'a str,
    pub memory: &'a str,
    pub music: Option<Playback>,
}

pub fn bounds(width: i32) -> Rect {
    Rect {
        x: (width - 364).max(0),
        y: 44,
        w: 344,
        h: 420,
    }
}

pub fn toggle_rect(width: i32) -> Rect {
    Rect {
        x: Widgets::header_bounds(width).x - 12 - 32,
        y: 0,
        w: 32,
        h: 32,
    }
}

fn item(width: i32, index: usize) -> Rect {
    let x = bounds(width).x;
    match index {
        0 | 1 => Rect {
            x: x + 16 + index as i32 * 162,
            y: 88,
            w: 150,
            h: 76,
        },
        2 => Rect {
            x: x + 16,
            y: 176,
            w: 312,
            h: 72,
        },
        3 => Rect {
            x: x + 16,
            y: 260,
            w: 312,
            h: 52,
        },
        4 | 5 => Rect {
            x: x + 28 + (index - 4) as i32 * 150,
            y: 324,
            w: 138,
            h: 34,
        },
        6 | 7 => Rect {
            x: x + 20 + (index - 6) as i32 * 272,
            y: 374,
            w: 28,
            h: 32,
        },
        _ => unreachable!("bounded control index"),
    }
}

pub fn item_at(width: i32, x: i32, y: i32) -> Option<usize> {
    (0..8).find(|index| item(width, *index).contains(x, y))
}

pub fn click(width: i32, x: i32, y: i32, music: bool) -> Option<Action> {
    let slider = Rect {
        x: bounds(width).x + 56,
        y: 374,
        w: 232,
        h: 32,
    };
    if music && slider.contains(x, y) {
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
        5 if music => Some(Action::Music(b"m")),
        6 if music => Some(Action::Music(b"-")),
        7 if music => Some(Action::Music(b"+")),
        _ => None,
    }
}

pub fn draw(row: &mut Row<'_>, width: i32, state: State<'_>, selected: usize) {
    let panel = bounds(width);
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
        240,
    );
    row.text(panel.x + 18, 57, "Control Center", ink);
    row.text(panel.x + 19, 57, "Control Center", ink);
    for index in 0..3 {
        let rect = item(width, index);
        row.icon_round(
            rect,
            13,
            if selected == index {
                state.accent
            } else {
                card
            },
            235,
        );
        if index < 2 {
            row.circle(
                rect.x + 22,
                rect.y + 24,
                11,
                if index == 0 { 0x8f86ee } else { 0x519fde },
            );
            let (x, y) = (rect.x + 22, rect.y + 24);
            if index == 0 && state.light {
                row.circle(x, y, 4, 0xffffff);
                for (dx, dy) in [(0, 1), (1, 0), (1, 1), (1, -1)] {
                    for sign in [-1, 1] {
                        row.line(
                            (x + dx * 7 * sign, y + dy * 7 * sign),
                            (x + dx * 9 * sign, y + dy * 9 * sign),
                            0xffffff,
                        );
                    }
                }
            } else if index == 0 {
                row.circle(x, y, 7, 0xffffff);
                row.circle(x + 4, y - 3, 7, 0x8f86ee);
            } else {
                row.rounded(
                    Rect {
                        x: x - 8,
                        y: y - 7,
                        w: 16,
                        h: 14,
                    },
                    3,
                    0xffffff,
                    255,
                );
                row.rect(
                    Rect {
                        x: x - 6,
                        y: y - 2,
                        w: 12,
                        h: 7,
                    },
                    0x519fde,
                );
                row.rect(
                    Rect {
                        x: x - 6,
                        y: y - 5,
                        w: 3,
                        h: 1,
                    },
                    0x519fde,
                );
            }
            row.text(
                rect.x + 14,
                rect.y + 43,
                if index == 0 {
                    if state.light {
                        "Light appearance"
                    } else {
                        "Dark appearance"
                    }
                } else if state.widgets {
                    "Widgets shown"
                } else {
                    "Widgets hidden"
                },
                if selected == index { 0xffffff } else { ink },
            );
        } else {
            row.text(rect.x + 14, rect.y + 8, "System settings", ink);
            row.sized_text(rect.x + 14, rect.y + 33, state.cpu, muted, 12);
            row.sized_text(rect.x + 14, rect.y + 50, state.memory, muted, 12);
        }
    }
    let music_card = Rect {
        x: panel.x + 16,
        y: 260,
        w: 312,
        h: 186,
    };
    row.icon_round(music_card, 13, card, 235);
    let music = state.music;
    let title = music.map_or("Open Music", |music| music.title);
    let status = music.map_or("No Music window open", |music| music.status);
    row.text(panel.x + 30, 269, title, ink);
    row.sized_text(panel.x + 30, 296, status, muted, 12);
    if selected == 3 {
        row.rounded(
            Rect {
                x: panel.x + 28,
                y: 310,
                w: 288,
                h: 2,
            },
            1,
            0x729bff,
            255,
        );
    }
    for index in 4..8 {
        let rect = item(width, index);
        row.icon_round(
            rect,
            8,
            if selected == index && music.is_some() {
                state.accent
            } else {
                surface
            },
            255,
        );
        let label = match index {
            4 if music.is_some_and(|music| music.playing) => "Pause",
            4 => "Play",
            5 if music.is_some_and(|music| music.muted) => "Unmute",
            5 => "Mute",
            6 => "-",
            _ => "+",
        };
        row.text(
            rect.x + if index < 6 { 14 } else { 9 },
            rect.y + 7,
            label,
            if music.is_none() {
                muted
            } else if selected == index {
                0xffffff
            } else {
                ink
            },
        );
    }
    let slider = Rect {
        x: panel.x + 56,
        y: 387,
        w: 232,
        h: 6,
    };
    row.icon_round(slider, 3, 0x68758c, 255);
    if let Some(music) = music {
        row.icon_round(
            Rect {
                w: slider.w * i32::from(music.volume) / 1000,
                ..slider
            },
            3,
            0x81aeff,
            255,
        );
        row.circle(
            slider.x + (slider.w - 1) * i32::from(music.volume) / 1000,
            slider.y + 3,
            5,
            ink,
        );
        let mut label = Text::<48>::default();
        write!(
            label,
            "Volume {}%{}",
            music.volume / 10,
            if music.muted { " / muted" } else { "" }
        )
        .expect("bounded volume");
        row.sized_text(panel.x + 30, 419, label.as_str(), muted, 12);
    } else {
        row.sized_text(
            panel.x + 30,
            419,
            "Open Music for playback controls",
            muted,
            12,
        );
    }
}
