//! Actual menu and Office models. Drawing and Control Center are explicit host stubs.
#![allow(dead_code)]
extern crate std;
use crate as minik_apps;
use minik_apps::{
    ui,
    wm::{App, Rect},
};
use std::{borrow::ToOwned, boxed::Box, string::String, vec::Vec};

type Label = (i32, i32, String, u32);
struct Row<'a> {
    labels: &'a mut Vec<Label>,
    marks: &'a mut Vec<App>,
}
impl Row<'_> {
    fn text(&mut self, x: i32, y: i32, text: &str, color: u32) {
        self.labels.push((x, y, text.to_owned(), color));
    }
    fn rounded(&mut self, _: Rect, _: i32, _: u32, _: u8) {}
    fn icon_round(&mut self, _: Rect, _: i32, _: u32, _: u8) {}
    fn rounded_border(&mut self, _: Rect, _: i32, _: i32, _: u32, _: u8) {}
    fn circle(&mut self, _: i32, _: i32, _: i32, _: u32) {}
}
mod launcher {
    use super::*;
    pub const APPS: [App; minik_apps::wm::APPS.len()] = minik_apps::wm::APPS;
    pub fn icon_draw(row: &mut Row<'_>, app: App, _: Rect) {
        row.marks.push(app);
    }
}
mod controls {
    use super::*;
    pub struct Focus;
    impl Focus {
        pub fn allows_alerts(&self) -> bool {
            true
        }
    }
    pub struct State<'a> {
        pub focus: &'a Focus,
    }
    pub fn toggle_rect(width: i32) -> Rect {
        Rect {
            x: width - 200,
            y: 0,
            w: 32,
            h: 32,
        }
    }
    pub fn bounds(width: i32) -> Rect {
        Rect {
            x: width - 404,
            y: 44,
            w: 384,
            h: 672,
        }
    }
    pub fn click(_: i32, _: i32, _: i32, _: bool, _: bool) -> Option<menu::Action> {
        None
    }
    pub fn item_at(_: i32, _: i32, _: i32) -> Option<usize> {
        None
    }
    pub fn draw(_: &mut Row<'_>, _: i32, _: State<'_>, _: usize) {}
}
#[path = "bin/minikwm/menu.rs"]
mod menu;
use menu::{Action, Context, Menu};

fn context(app: App) -> Context {
    let external = matches!(app, App::Office | App::TextEditor | App::Preview);
    Context {
        app,
        visible: true,
        music: false,
        audio: false,
        width: 1280,
        external,
        local: !external,
        address: false,
        blocked: false,
    }
}
fn paint(menu: &Menu, context: Context) -> (Vec<Label>, Vec<App>) {
    let (mut labels, mut marks) = (Vec::new(), Vec::new());
    menu.draw(
        &mut Row {
            labels: &mut labels,
            marks: &mut marks,
        },
        context,
        controls::State {
            focus: &controls::Focus,
        },
        0x4488cc,
        false,
    );
    (labels, marks)
}
fn select(menu: &mut Menu, group: usize, index: usize, context: Context) -> Option<Action> {
    menu.open = Some(group);
    menu.key(0x147, context);
    for _ in 0..index {
        menu.key(0x150, context);
    }
    menu.key(28, context)
}

#[test]
fn recorder_meta_f4_reaches_menu_once_and_preserves_search_ownership() {
    use crate::quick_search::{Hotkeys, Shortcut};
    for meta in [0x15b, 0x15c] {
        for app in minik_apps::wm::APPS {
            let mut keys = Hotkeys::default();
            assert_eq!(keys.key(meta), Shortcut::Consume);
            let Shortcut::Command(code) = keys.key(62) else {
                panic!("Meta+F4 must reach the menu instead of Search");
            };
            assert!(matches!(
                menu::shortcut(code, context(app)),
                Some(Action::Recorder)
            ));
            assert_eq!(keys.key(62), Shortcut::Consume);
            assert_eq!(keys.key(meta | 128), Shortcut::Consume);
            assert_eq!(keys.key(62), Shortcut::Consume);
            assert_eq!(keys.key(62 | 128), Shortcut::Consume);
            assert_eq!(keys.key(62), Shortcut::Search);
            assert_eq!(keys.key(62), Shortcut::Consume);
            assert_eq!(keys.key(62 | 128), Shortcut::Consume);
            assert_eq!(keys.key(meta), Shortcut::Consume);
            assert_eq!(keys.key(57), Shortcut::Search);
            assert_eq!(keys.key(57), Shortcut::Consume);
            assert_eq!(keys.key(57 | 128), Shortcut::Consume);
            assert_eq!(keys.key(meta | 128), Shortcut::Consume);
            assert_eq!(keys.key(57), Shortcut::Pass);
        }
    }
}

#[test]
fn recorder_chord_does_not_change_other_f4_modifiers_or_promote_held_keys() {
    use crate::quick_search::{Hotkeys, Shortcut};
    for modifier in [29, 0x11d, 56, 0x138, 42, 54] {
        for meta in [None, Some(0x15b), Some(0x15c)] {
            let mut keys = Hotkeys::default();
            keys.key(modifier);
            if let Some(meta) = meta {
                keys.key(meta);
            }
            assert_eq!(keys.key(62), Shortcut::Search);
            assert_eq!(keys.key(62), Shortcut::Consume);
            assert_eq!(keys.key(modifier | 128), Shortcut::Pass);
            assert_eq!(keys.key(62), Shortcut::Consume);
            assert_eq!(keys.key(62 | 128), Shortcut::Consume);
            if let Some(meta) = meta {
                let Shortcut::Command(code) = keys.key(62) else {
                    panic!("only a fresh unmodified Meta+F4 may reach Recorder");
                };
                assert!(matches!(
                    menu::shortcut(code, context(App::Browser)),
                    Some(Action::Recorder)
                ));
                keys.key(62 | 128);
                keys.key(meta | 128);
            }
        }
    }
    let mut keys = Hotkeys::default();
    assert_eq!(keys.key(62), Shortcut::Search);
    keys.key(0x15b);
    assert_eq!(keys.key(62), Shortcut::Consume);
    keys.key(62 | 128);
    let Shortcut::Command(code) = keys.key(62) else {
        panic!("Recorder requires a fresh F4 press after Meta");
    };
    assert!(matches!(
        menu::shortcut(code, context(App::Browser)),
        Some(Action::Recorder)
    ));
}

#[test]
fn compact_brand_app_headers_have_matching_hitboxes_and_retain_launcher_access() {
    for width in [640, 900, 1280] {
        for app in minik_apps::wm::APPS
            .into_iter()
            .chain(core::iter::once(App::Welcome))
        {
            let context = Context {
                width,
                ..context(app)
            };
            let mut menu = Menu::default();
            let (labels, marks) = paint(&menu, context);
            assert_eq!(marks, [App::Welcome]);
            assert!(!labels
                .iter()
                .any(|(_, y, s, _)| *y == 7 && (s == "Applications" || s == "Minik")));
            assert!(labels
                .iter()
                .any(|(_, y, s, _)| *y == 7 && s == app.title()));
            let mut previous_end = 0;
            for (x, y, text, _) in labels.iter().filter(|(_, _, s, _)| {
                ["File", "Edit", "View", "Window", "Help"].contains(&s.as_str())
            }) {
                assert_eq!(*y, 7);
                assert!(*x >= previous_end);
                previous_end = x + text.bytes().map(ui::ui_advance).sum::<i32>();
                assert!(previous_end <= controls::toggle_rect(width).x - 12);
                assert!(menu.click(*x, 7, context).is_none());
                assert_eq!(
                    menu.open,
                    Some(match text.as_str() {
                        "File" => 2,
                        "Edit" => 3,
                        "View" => 4,
                        "Window" => 5,
                        "Help" => 6,
                        _ => unreachable!(),
                    })
                );
                menu.close();
            }
            assert!(menu.click(84, 7, context).is_none());
            assert_eq!(
                menu.open,
                Some(1),
                "former Applications hitbox must belong to active app"
            );
            menu.close();
            assert!(menu.click(20, 7, context).is_none());
            assert_eq!(menu.open, Some(0));
            assert!(matches!(menu.key(28, context), Some(Action::Applications)));
            assert!(matches!(
                menu::shortcut(30, context),
                Some(Action::Applications)
            ));
            assert!(matches!(
                menu::shortcut(2, context),
                Some(Action::Open(App::Files))
            ));
        }
    }
}

#[test]
fn focused_application_changes_file_actions_and_help() {
    let mut menu = Menu::default();
    assert!(matches!(
        select(&mut menu, 2, 0, context(App::Browser)),
        Some(Action::Key(0, b"r"))
    ));
    assert!(matches!(
        select(&mut menu, 2, 0, context(App::Office)),
        Some(Action::ClientKey(0, b"\x0e"))
    ));
    assert!(matches!(
        select(&mut menu, 2, 0, context(App::TextEditor)),
        Some(Action::ClientKey(0, b"\x0f"))
    ));
    assert!(matches!(
        select(&mut menu, 2, 0, context(App::Notes)),
        Some(Action::Key(0, b"\x0e"))
    ));
    menu.open = Some(6);
    menu.key(15, context(App::Office));
    let (labels, _) = paint(&menu, context(App::Office));
    assert!(labels
        .iter()
        .any(|(_, y, s, _)| *y >= 52 && s.contains("Meta+S") && s.contains("Save")));
    let (labels, _) = paint(&menu, context(App::Browser));
    assert!(!labels
        .iter()
        .any(|(_, y, s, _)| *y >= 52 && s.contains("Save document")));
}

fn office_models() -> (
    Box<minik_apps::office_docs::Document>,
    Box<minik_apps::office_sheets::Sheet>,
) {
    use minik_apps::{office_docs::Document, office_sheets::Sheet};
    use std::alloc::{alloc, Layout};
    unsafe {
        let docs = alloc(Layout::new::<Document>()).cast::<Document>();
        let sheets = alloc(Layout::new::<Sheet>()).cast::<Sheet>();
        assert!(!docs.is_null() && !sheets.is_null());
        Document::init_at(docs);
        Sheet::init_at(sheets);
        (Box::from_raw(docs), Box::from_raw(sheets))
    }
}
fn client_event(action: Action) -> minik_gui::Event {
    let Action::ClientKey(scan, text) = action else {
        panic!("not a GUI command")
    };
    let mut bytes = [0; 8];
    bytes[..text.len()].copy_from_slice(text);
    minik_gui::Event::Key {
        scan: u32::from(scan),
        bytes,
        length: text.len() as u8,
    }
}
fn configure(state: &mut minik_apps::office_client::State<'_>) {
    state
        .event(minik_gui::Event::Configure(minik_gui::View {
            width: 900,
            height: 640,
            scale: 1,
            focused: true,
            light: false,
        }))
        .unwrap();
}

#[test]
fn office_file_menu_payloads_reach_real_docs_and_sheets_commands() {
    use minik_apps::office_client::{Action as OfficeAction, Module, State};
    for module in [Module::Docs, Module::Sheets] {
        for (index, expected) in [
            (0, OfficeAction::New),
            (1, OfficeAction::Open),
            (2, OfficeAction::Save),
        ] {
            let (mut docs, mut sheets) = office_models();
            let mut state = State::new(&mut docs, &mut sheets);
            configure(&mut state);
            state.module = module;
            let action = select(&mut Menu::default(), 2, index, context(App::Office)).unwrap();
            state.event(client_event(action)).unwrap();
            assert_eq!(state.request, Some(expected));
        }
    }
}

#[test]
fn office_menu_does_not_bypass_the_client_unsaved_work_guard() {
    use minik_apps::office_client::{Action as OfficeAction, State};
    let (mut docs, mut sheets) = office_models();
    let mut state = State::new(&mut docs, &mut sheets);
    configure(&mut state);
    state
        .event(client_event(Action::ClientKey(0, b"draft")))
        .unwrap();
    assert!(state.docs.dirty);
    let new = select(&mut Menu::default(), 2, 0, context(App::Office)).unwrap();
    state.event(client_event(new)).unwrap();
    assert!(state.request.is_none());
    assert!(state.docs.dirty);
    state
        .event(client_event(Action::ClientKey(0, b"\x1b")))
        .unwrap();
    let save = menu::shortcut(31, context(App::Office)).unwrap();
    state.event(client_event(save)).unwrap();
    assert_eq!(state.request, Some(OfficeAction::Save));
    assert!(
        state.docs.dirty,
        "menu must not claim persistence before native storage saves"
    );
}

#[test]
fn office_edit_menu_executes_real_clipboard_undo_and_redo_in_both_modules() {
    use minik_apps::office_client::{Module, State};
    for module in [Module::Docs, Module::Sheets] {
        let (mut docs, mut sheets) = office_models();
        let mut state = State::new(&mut docs, &mut sheets);
        configure(&mut state);
        state.module = module;
        state
            .event(client_event(Action::ClientKey(
                0,
                if module == Module::Docs {
                    b"123"
                } else {
                    b"123\r"
                },
            )))
            .unwrap();
        if module == Module::Docs {
            state
                .event(client_event(Action::ClientKey(0, b"\x01")))
                .unwrap();
        }
        let contents = |state: &State<'_>| {
            if module == Module::Docs {
                state.docs.text().to_owned()
            } else {
                state.sheets.cell(0, 0).unwrap().input().to_owned()
            }
        };
        assert_eq!(contents(&state), "123");
        for (index, expected) in [(3, "123"), (2, ""), (4, "123"), (0, ""), (1, "123")] {
            let action = select(&mut Menu::default(), 3, index, context(App::Office)).unwrap();
            state.event(client_event(action)).unwrap();
            assert_eq!(contents(&state), expected);
        }
    }
}

#[test]
fn unsupported_editor_actions_are_grey_and_never_activate() {
    let context = context(App::TextEditor);
    let mut menu = Menu::default();
    assert!(select(&mut menu, 3, 1, context).is_none());
    assert_eq!(menu.open, Some(3));
    assert!(menu.click(240, 90, context).is_none());
    assert_eq!(menu.open, Some(3));
    let (labels, _) = paint(&menu, context);
    assert!(labels
        .iter()
        .any(|(_, _, s, color)| s == "Copy (not supported)" && *color == 0x7d8996));
    assert!(matches!(
        select(&mut menu, 3, 0, context),
        Some(Action::ClientKey(0x153, b""))
    ));
    assert!(matches!(
        menu::shortcut(24, context),
        Some(Action::ClientKey(0, b"\x0f"))
    ));
    assert!(menu::shortcut(46, context).is_none());
}

#[test]
fn browser_address_editing_disables_reload_and_page_navigation_not_address_focus() {
    let context = Context {
        address: true,
        ..context(App::Browser)
    };
    let mut menu = Menu::default();
    assert!(select(&mut menu, 2, 0, context).is_none());
    assert!(menu.click(180, 55, context).is_none());
    let (labels, _) = paint(&menu, context);
    assert!(labels
        .iter()
        .any(|(_, _, s, color)| s == "Reload current page" && *color == 0x7d8996));
    assert!(select(&mut menu, 4, 0, context).is_none());
    assert!(menu::shortcut(19, context).is_none());
    assert!(matches!(
        select(&mut menu, 3, 0, context),
        Some(Action::Key(0, b"\x0c"))
    ));
    assert!(matches!(
        menu::shortcut(
            19,
            Context {
                address: false,
                ..context
            }
        ),
        Some(Action::Key(0, b"r"))
    ));
}

#[test]
fn terminal_menu_uses_real_control_bytes_not_clipboard_or_fake_shell_text() {
    let context = context(App::Terminal);
    let mut menu = Menu::default();
    assert!(matches!(
        select(&mut menu, 3, 0, context),
        Some(Action::TerminalInput(b"\x03"))
    ));
    assert!(matches!(
        select(&mut menu, 3, 1, context),
        Some(Action::TerminalInput(b"\x04"))
    ));
    assert!(select(&mut menu, 3, 2, context).is_none());
    assert!(!menu::available(
        Action::TerminalInput(b"\x03"),
        Context {
            visible: false,
            ..context
        }
    ));
    assert!(!menu::available(
        Action::TerminalInput(b"\x03"),
        self::context(App::Office)
    ));
}

#[test]
fn modal_guards_block_app_input_but_leave_independent_master_and_focus_controls() {
    for app in [
        App::Files,
        App::Notes,
        App::Office,
        App::TextEditor,
        App::Terminal,
    ] {
        let context = Context {
            blocked: true,
            audio: true,
            music: true,
            ..context(app)
        };
        assert!(select(&mut Menu::default(), 2, 0, context).is_none());
        assert!(!menu::available(Action::Hide, context));
        assert!(menu::shortcut(2, context).is_none());
        assert!(menu::available(Action::MasterMute, context));
        assert!(menu::available(Action::Focus(1), context));
        assert!(menu::available(Action::Music(b" "), context));
    }
    let office = context(App::Office);
    assert!(matches!(
        menu::shortcut(44, office),
        Some(Action::ClientKey(0, b"\x1a"))
    ));
    assert!(menu::available(Action::Hide, office));
    assert!(!menu::available(Action::Zoom, office));
    assert!(!menu::available(
        Action::ClientKey(0, b"\x13"),
        Context {
            visible: false,
            ..office
        }
    ));
}
