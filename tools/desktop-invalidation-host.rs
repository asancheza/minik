//! Real pointer/terminal producers; no renderer or replacement painter.
extern crate self as minik_apps;
#[path = "../apps/src/console.rs"]
mod console;
#[path = "../apps/src/ui.rs"]
mod ui;
#[path = "../apps/src/wm.rs"]
pub mod wm;
use console::RgbGrid as Grid;
use wm::{App, Desktop};
#[path = "../apps/src/bin/minikwm/invalidation.rs"]
mod invalidation;
use invalidation::{Frame, Source};

#[test]
fn drag_and_hidden_pty_mutation_merge_without_claiming_geometry_only() {
    let mut desktop = Desktop::new(1280, 800);
    desktop.opened[App::Terminal.window_id()] = true;
    desktop.hidden[App::Terminal.window_id()] = true;
    let mut reference = Desktop::new(1280, 800);
    reference.opened[App::Terminal.window_id()] = true;
    reference.hidden[App::Terminal.window_id()] = true;
    let mut frame = Frame::new();
    frame.begin(4);
    for (dx, dy, buttons) in [(-256, 80, 0), (0, 0, 1), (12, 9, 1)] {
        reference.pointer(dx, dy, buttons);
        frame.pointer(&mut desktop, dx, dy, buttons);
        assert_eq!(desktop.windows, reference.windows);
        assert_eq!(desktop.order, reference.order);
        assert_eq!(desktop.cursor(), reference.cursor());
        assert_eq!(desktop.buttons, reference.buttons);
    }
    assert_ne!(frame.snapshot().placement, 0);
    assert!(!desktop.visible_app(App::Terminal));
    let mut grid = Grid::default();
    let mut baseline = Grid::default();
    let input = b"hidden PTY\x1b[6n";
    let mut replies = Vec::new();
    let mut baseline_replies = Vec::new();
    for &byte in input {
        baseline.feed(byte, |reply| baseline_replies.extend_from_slice(reply));
    }
    frame.terminal(&mut grid, input, |reply| replies.extend_from_slice(reply));
    assert_eq!(replies, baseline_replies);
    assert!(!replies.is_empty());
    for index in 0..console::COLS * console::ROWS {
        assert_eq!(grid.display_cell(index), baseline.display_cell(index));
    }
    assert_eq!((grid.x, grid.y), (baseline.x, baseline.y));
    let state = frame.snapshot();
    assert!(state.unknown);
    assert_ne!(state.windows & (1 << App::Terminal.window_id()), 0);
    assert_ne!(state.sources & (1 << Source::Pointer as u16), 0);
    assert_ne!(state.sources & (1 << Source::Pty as u16), 0);
}

#[test]
fn early_continue_and_intermediate_observation_never_consume_causes() {
    let mut desktop = Desktop::new(1280, 800);
    let mut frame = Frame::new();
    let mut grid = Grid::default();
    for bytes in [b"before".as_slice(), b"".as_slice(), b"after".as_slice()] {
        frame.pointer(&mut desktop, 1, 0, 0);
        if bytes.is_empty() {
            assert!(frame.snapshot().unknown);
            continue;
        }
        frame.terminal(&mut grid, bytes, |_| panic!("unexpected terminal reply"));
        let earlier = frame.snapshot();
        assert!(earlier.unknown);
        frame.completion(7);
        let later = frame.snapshot();
        assert!(later.unknown);
        assert_eq!(later.windows, earlier.windows);
        assert_eq!(later.placement, earlier.placement);
        assert_eq!(later.sources & earlier.sources, earlier.sources);
    }
    assert_eq!(grid.x, 11);
    frame.begin(8);
    let next = frame.snapshot();
    assert!(next.unknown);
    assert_eq!((next.windows, next.placement), (0, 0));
    assert_ne!(next.sources & (1 << Source::Completion as u16), 0);
    println!(
        "Frame metadata={} bytes; RefCell={} bytes; no cache or skip API",
        core::mem::size_of::<Frame>(),
        core::mem::size_of::<core::cell::RefCell<Frame>>()
    );
}
