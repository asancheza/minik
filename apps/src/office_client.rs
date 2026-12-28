//! Office-owned editing/navigation. The desktop retains all display/input ownership.
use crate::{
    office_docs::{Document, Style},
    office_sheets::{CellKind, CellRange, Sheet, COLS, ROWS},
    office_ui::{self as paint, Input},
};
use minik_gui::{Canvas, CloseDecision, Event, Fault, View};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Module {
    Docs,
    Sheets,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    New,
    Open,
    Save,
    Import,
    Export,
    Exit,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Body,
    Path,
    Find,
    Cell,
    Address,
    ReplaceQuery,
    ReplaceValue,
}
#[derive(Clone, Copy)]
enum Pending {
    Switch,
    Action(Action),
    HostClose,
}

pub struct State<'a> {
    pub docs: &'a mut Document,
    pub sheets: &'a mut Sheet,
    pub module: Module,
    view: Option<View>,
    buttons: u8,
    shift: bool,
    field: Field,
    replace_input: bool,
    pending: Option<Pending>,
    pub request: Option<Action>,
    pub path: Input<127>,
    module_paths: [Input<127>; 2],
    pub find: Input<96>,
    pub edit: Input<96>,
    pub status: Input<96>,
    pub row: usize,
    pub col: usize,
    first_row: usize,
    first_col: usize,
    doc_top: usize,
    doc_left: usize,
    range_row: usize,
    range_col: usize,
    pub exit: bool,
    pub close_decision: Option<CloseDecision>,
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use minik_gui::{Frame, Op, MAX_FRAME};
    use std::borrow::ToOwned;
    use std::boxed::Box;

    fn models() -> (Box<Document>, Box<Sheet>) {
        unsafe {
            let docs = std::alloc::alloc(std::alloc::Layout::new::<Document>()).cast::<Document>();
            let sheets = std::alloc::alloc(std::alloc::Layout::new::<Sheet>()).cast::<Sheet>();
            assert!(!docs.is_null() && !sheets.is_null());
            Document::init_at(docs);
            Sheet::init_at(sheets);
            (Box::from_raw(docs), Box::from_raw(sheets))
        }
    }
    fn key(state: &mut State<'_>, text: &[u8]) {
        for part in text.chunks(8) {
            let mut bytes = [0; 8];
            bytes[..part.len()].copy_from_slice(part);
            state
                .event(Event::Key {
                    scan: 0,
                    bytes,
                    length: part.len() as u8,
                })
                .unwrap();
        }
    }
    fn click(state: &mut State<'_>, x: u16, y: u16) {
        state.event(Event::Pointer { x, y, buttons: 1 }).unwrap();
        state.event(Event::Pointer { x, y, buttons: 0 }).unwrap();
    }
    fn configure(state: &mut State<'_>, width: u16, height: u16, scale: u8) {
        state
            .event(Event::Configure(View {
                width,
                height,
                scale,
                focused: true,
                light: false,
            }))
            .unwrap();
    }
    #[test]
    fn light_icon_toolbar_keeps_actions_and_dense_selected_grids_valid() {
        let (mut docs, mut sheets) = models();
        let mut state = State::new(&mut docs, &mut sheets);
        configure(&mut state, 980, 640, 1);
        key(&mut state, b"retained");
        click(&mut state, 298, 85);
        assert!(state.docs.style_at(state.docs.cursor).bold);
        let mut bytes = [0; MAX_FRAME];
        let frame =
            Frame::validate(state.frame(&mut bytes).unwrap(), state.view().unwrap()).unwrap();
        assert!(
            frame
                .ops()
                .filter(|op| matches!(op, Ok(Op::Line { .. })))
                .count()
                >= 10
        );
        assert!(frame
            .ops()
            .any(|op| matches!(op, Ok(Op::Rounded(_, 0xffffff, _)))));
        for width in [800, 834, 980] {
            configure(&mut state, width, 640, 1);
            Frame::validate(state.frame(&mut bytes).unwrap(), state.view().unwrap()).unwrap();
        }
        click(&mut state, 135, 40);
        assert_eq!(state.request, Some(Action::Save));
        state.request = None;
        state.docs.mark_saved();
        click(&mut state, 20, 12);
        assert_eq!(state.module, Module::Sheets);
        for row in 0..18 {
            for col in 0..8 {
                state.sheets.set(row, col, "visible cell").unwrap();
            }
        }
        key(&mut state, &[1]);
        for (w, h) in [
            (340, 480),
            (360, 480),
            (800, 640),
            (834, 640),
            (980, 640),
            (1280, 800),
        ] {
            configure(&mut state, w, h, 1);
            let frame = Frame::validate(
                state
                    .frame(&mut bytes)
                    .unwrap_or_else(|error| panic!("{w}x{h}: {error:?}")),
                state.view().unwrap(),
            )
            .unwrap();
            assert!(frame
                .ops()
                .any(|op| matches!(op, Ok(Op::Rect(_, 0xffffff)))));
            assert!(frame
                .ops()
                .any(|op| matches!(op, Ok(Op::Rect(_, 0x137333)))));
            state.pending = Some(Pending::HostClose);
            Frame::validate(
                state
                    .frame(&mut bytes)
                    .unwrap_or_else(|error| panic!("{w}x{h} confirmation: {error:?}")),
                state.view().unwrap(),
            )
            .unwrap();
            state.pending = None;
        }
        assert_eq!(state.docs.text(), "retained");
    }
    #[test]
    fn mac_segmented_modules_and_confirmation_buttons_preserve_drafts() {
        let (mut docs, mut sheets) = models();
        let mut state = State::new(&mut docs, &mut sheets);
        configure(&mut state, 980, 640, 1);
        key(&mut state, b"retained");
        click(&mut state, 830, 12);
        assert_eq!(state.module, Module::Docs);
        assert!(state.pending.is_none());
        click(&mut state, 858, 12);
        assert!(matches!(state.pending, Some(Pending::Switch)));
        let (left, top) = state.confirmation_origin();
        click(&mut state, left + 270, top + 126);
        assert!(state.pending.is_none());
        assert_eq!(state.docs.text(), "retained");
        state.close_request();
        assert_eq!(state.close_decision.take(), Some(CloseDecision::Wait));
        click(&mut state, left + 390, top + 126);
        assert_eq!(state.request.take(), Some(Action::Save));
        assert_eq!(state.docs.text(), "retained");
        click(&mut state, left + 270, top + 126);
        assert_eq!(state.close_decision.take(), Some(CloseDecision::Cancel));
        click(&mut state, 858, 12);
        click(&mut state, left + 70, top + 126);
        assert_eq!(state.module, Module::Sheets);
        assert_eq!(state.docs.text(), "retained");
        click(&mut state, 858, 12);
        assert!(state.pending.is_none());
    }
    #[test]
    fn workspace_title_tools_and_sheet_alignment_match_their_hit_targets() {
        let (mut docs, mut sheets) = models();
        let mut state = State::new(&mut docs, &mut sheets);
        configure(&mut state, 980, 640, 1);
        key(&mut state, b"Document");
        click(&mut state, 60, 12);
        assert!(state.field == Field::Path);
        key(&mut state, b"/data/design.mdoc\r");
        assert_eq!(state.docs.text(), "Document");
        assert_eq!(state.path.text(), "/data/design.mdoc");
        click(&mut state, 298, 85);
        click(&mut state, 238, 85);
        click(&mut state, 338, 85);
        let style = state.docs.style_at(state.docs.cursor);
        assert!(style.bold && style.underline && style.heading == 2);
        click(&mut state, 20, 85);
        assert!(!state.docs.style_at(state.docs.cursor).underline);
        let mut bytes = [0; MAX_FRAME];
        let frame =
            Frame::validate(state.frame(&mut bytes).unwrap(), state.view().unwrap()).unwrap();
        assert!(frame.ops().any(|op| matches!(
            op,
            Ok(Op::Text {
                text: "design.mdoc",
                y: 5,
                ..
            })
        )));
        assert!(frame.ops().any(
            |op| matches!(op, Ok(Op::Rect(b, 0xffffff)) if b.x == 82 && b.y == 144 && b.w == 816)
        ));
        state.docs.mark_saved();
        click(&mut state, 858, 12);
        assert_eq!(state.module, Module::Sheets);
        state.sheets.set(0, 0, "label").unwrap();
        state.sheets.set(0, 1, "12").unwrap();
        let frame =
            Frame::validate(state.frame(&mut bytes).unwrap(), state.view().unwrap()).unwrap();
        assert!(frame.ops().any(|op| matches!(
            op,
            Ok(Op::Text {
                text: "label",
                x: 31,
                y: 141,
                ..
            })
        )));
        assert!(frame.ops().any(|op| matches!(
            op,
            Ok(Op::Text {
                text: "12",
                x: 247,
                y: 141,
                ..
            })
        )));
        click(&mut state, 20, 95);
        assert!(state.field == Field::Address);
        key(&mut state, b"C3\r");
        assert_eq!((state.row, state.col), (2, 2));
    }
    #[test]
    fn rich_docs_clipboard_replace_and_paper_rendering_use_the_real_model() {
        let (mut docs, mut sheets) = models();
        let mut state = State::new(&mut docs, &mut sheets);
        configure(&mut state, 980, 640, 1);
        key(&mut state, b"One\nTwo");
        key(&mut state, &[1]);
        key(&mut state, &[21]);
        click(&mut state, 610, 85);
        click(&mut state, 432, 85);
        key(&mut state, &[3]);
        key(&mut state, &[24]);
        assert!(state.docs.is_empty());
        key(&mut state, &[22]);
        assert_eq!(state.docs.text(), "One\nTwo");
        assert!(state
            .docs
            .characters()
            .all(|(_, _, style)| style.underline && style.numbered && style.color == 1));
        key(&mut state, &[18]);
        key(&mut state, b"One\r");
        assert!(state.field == Field::ReplaceValue);
        key(&mut state, b"First\r");
        assert_eq!(state.docs.text(), "First\nTwo");
        key(&mut state, &[26]);
        assert_eq!(state.docs.text(), "One\nTwo");
        let mut bytes = [0; MAX_FRAME];
        let frame =
            Frame::validate(state.frame(&mut bytes).unwrap(), state.view().unwrap()).unwrap();
        assert!(frame
            .ops()
            .any(|op| matches!(op, Ok(Op::Rect(_, 0xffffff)))));
        assert!(frame
            .ops()
            .any(|op| matches!(op, Ok(Op::Text { text: "1.", .. }))));
        assert!(frame
            .ops()
            .any(|op| matches!(op, Ok(Op::Text { text: "2.", .. }))));
        assert!(frame
            .ops()
            .any(|op| matches!(op, Ok(Op::Rect(b, 0x145dbe)) if b.h == 1)));
        state
            .event(Event::Pointer {
                x: 153,
                y: 180,
                buttons: 1,
            })
            .unwrap();
        state
            .event(Event::Pointer {
                x: 183,
                y: 180,
                buttons: 1,
            })
            .unwrap();
        state
            .event(Event::Pointer {
                x: 183,
                y: 180,
                buttons: 0,
            })
            .unwrap();
        assert_eq!(state.docs.selection().len(), 3);
    }
    #[test]
    fn heading_line_height_keeps_underlines_clear_and_pointer_rows_consistent() {
        let (mut docs, mut sheets) = models();
        let mut state = State::new(&mut docs, &mut sheets);
        configure(&mut state, 980, 640, 1);
        key(&mut state, b"H\nBody");
        state.docs.anchor = 0;
        state.docs.cursor = 1;
        state
            .docs
            .set_heading(crate::office_docs::Heading::H1)
            .unwrap();
        state.docs.toggle_underline().unwrap();
        let mut bytes = [0; MAX_FRAME];
        let frame =
            Frame::validate(state.frame(&mut bytes).unwrap(), state.view().unwrap()).unwrap();
        let underline = frame
            .ops()
            .find_map(|op| match op {
                Ok(Op::Rect(b, _))
                    if b.h == 1
                        && b.x == state.doc_origin().0
                        && b.w == minik_gui::text_width("H", 24) =>
                {
                    Some(b.y + b.h)
                }
                _ => None,
            })
            .unwrap();
        let body = frame
            .ops()
            .find_map(|op| match op {
                Ok(Op::Text {
                    y, text: "Body", ..
                }) if y >= 132 => Some(y),
                _ => None,
            })
            .unwrap();
        assert!(
            underline < body,
            "underline bottom {underline}, body top {body}"
        );
        click(&mut state, 122, body + 4);
        assert_eq!(state.docs.cursor, 2);
    }
    #[test]
    fn ordinary_navigation_collapses_ranges_before_copying_a_formula() {
        let (mut docs, mut sheets) = models();
        let mut state = State::new(&mut docs, &mut sheets);
        configure(&mut state, 980, 640, 1);
        click(&mut state, 20, 12);
        key(&mut state, b"10\r");
        key(&mut state, b"\x1b[C");
        key(&mut state, b"=A1+2\r");
        key(&mut state, b"\x1b[C");
        key(&mut state, b"=SUM(A1:B1)\r");
        key(&mut state, b"\x1b[D");
        key(&mut state, b"\x1b[D");
        key(&mut state, b"20\r");
        key(&mut state, b"\x1b[C");
        key(&mut state, b"\x1b[C");
        assert_eq!(state.sheet_range().count(), 1);
        key(&mut state, &[3]);
        key(&mut state, b"\x1b[B");
        key(&mut state, &[22]);
        assert_eq!(state.sheets.cell(1, 2).unwrap().input(), "=SUM(A1:B1)");
        let mut value = [0; 96];
        assert_eq!(state.sheets.display_into(1, 2, &mut value).unwrap(), "42");
        key(&mut state, &[26]);
        assert_eq!(state.status.text(), "Undo applied");
        assert_eq!(state.sheets.cell(1, 2).unwrap().input(), "");
        key(&mut state, &[25]);
        assert_eq!(state.status.text(), "Redo applied");
        assert_eq!(state.sheets.cell(1, 2).unwrap().input(), "=SUM(A1:B1)");
    }
    #[test]
    fn shift_and_drag_ranges_copy_paste_cut_and_undo_as_one_operation() {
        let (mut docs, mut sheets) = models();
        let mut state = State::new(&mut docs, &mut sheets);
        configure(&mut state, 980, 640, 1);
        click(&mut state, 20, 12);
        for (row, col, value) in [(0, 0, "1"), (0, 1, "2"), (1, 0, "3"), (1, 1, "4")] {
            state.sheets.set(row, col, value).unwrap();
        }
        state.sheets.mark_saved();
        state
            .event(Event::Key {
                scan: 42,
                bytes: [0; 8],
                length: 0,
            })
            .unwrap();
        key(&mut state, b"\x1b[C");
        key(&mut state, b"\x1b[B");
        state
            .event(Event::Key {
                scan: 170,
                bytes: [0; 8],
                length: 0,
            })
            .unwrap();
        assert_eq!(state.sheet_range().count(), 4);
        key(&mut state, &[3]);
        key(&mut state, &[7]);
        key(&mut state, b"D4\r");
        key(&mut state, &[22]);
        assert_eq!(state.sheets.cell(4, 4).unwrap().input(), "4");
        assert_eq!(state.sheet_range().count(), 4);
        key(&mut state, &[26]);
        assert_eq!(state.sheets.cell(3, 3).unwrap().input(), "");
        assert_eq!(state.sheets.cell(4, 4).unwrap().input(), "");
        assert!(!state.sheets.dirty);
        state
            .event(Event::Pointer {
                x: 33,
                y: 141,
                buttons: 1,
            })
            .unwrap();
        state
            .event(Event::Pointer {
                x: 153,
                y: 165,
                buttons: 1,
            })
            .unwrap();
        state
            .event(Event::Pointer {
                x: 153,
                y: 165,
                buttons: 0,
            })
            .unwrap();
        assert_eq!(state.sheet_range().count(), 4);
        key(&mut state, &[24]);
        assert_eq!(state.sheets.cell(0, 0).unwrap().input(), "");
        assert_eq!(state.sheets.cell(1, 1).unwrap().input(), "");
        key(&mut state, &[26]);
        assert_eq!(state.sheets.cell(1, 1).unwrap().input(), "4");
        click(&mut state, 408, 40);
        assert_eq!((state.row, state.col), (2, 0));
        assert_eq!(state.edit.text(), "=SUM(A1:B2)");
        key(&mut state, b"\r");
        let mut output = [0; 96];
        assert_eq!(state.sheets.display_into(2, 0, &mut output).unwrap(), "10");
    }
    #[test]
    fn docs_shortcuts_navigation_delete_and_unicode_counts_are_real() {
        let (mut docs, mut sheets) = models();
        let mut state = State::new(&mut docs, &mut sheets);
        configure(&mut state, 980, 640, 1);
        key(&mut state, "café\n".as_bytes());
        key(&mut state, "東京".as_bytes());
        key(&mut state, &[1]);
        key(&mut state, &[2]);
        assert!(state.docs.style_at(0).bold);
        key(&mut state, &[12]);
        assert!(state.docs.style_at(0).list);
        let mut bytes = [0; MAX_FRAME];
        let frame =
            Frame::validate(state.frame(&mut bytes).unwrap(), state.view().unwrap()).unwrap();
        assert!(frame.ops().any(|op| matches!(op,
            Ok(Op::Text { text, .. }) if text.starts_with("2 words | 7 chars | 2 paragraphs")
        )));
        key(&mut state, b"\x1b[H");
        assert_eq!(state.docs.cursor, "café\n".len());
        key(&mut state, b"\x1b[3~");
        assert_eq!(state.docs.text(), "café\n京");
        key(&mut state, b"\x1b[F");
        assert_eq!(state.docs.cursor, state.docs.text().len());
        key(&mut state, &[26]);
        assert_eq!(state.docs.text(), "café\n東京");
    }
    #[test]
    fn sheets_address_tab_and_page_navigation_preserve_invalid_edits() {
        let (mut docs, mut sheets) = models();
        let mut state = State::new(&mut docs, &mut sheets);
        configure(&mut state, 980, 640, 1);
        click(&mut state, 20, 12);
        key(&mut state, &[7]);
        key(&mut state, b"p32\r");
        assert_eq!((state.row, state.col), (31, 15));
        assert!(!state.sheets.dirty);
        for invalid in ["Q1", "P33", "A0", "A1junk", "東京1", ""] {
            key(&mut state, &[7]);
            key(&mut state, &[1]);
            key(&mut state, &[8]);
            key(&mut state, invalid.as_bytes());
            key(&mut state, b"\r");
            assert_eq!((state.row, state.col), (31, 15));
            assert!(state.field == Field::Address);
            assert!(state.status.text().starts_with("Invalid cell address"));
        }
        key(&mut state, &[27]);
        key(&mut state, b"\t");
        assert_eq!((state.row, state.col), (31, 15));
        key(&mut state, b"\x1b[Z");
        assert_eq!((state.row, state.col), (31, 14));
        key(&mut state, b"\x1b[H");
        key(&mut state, b"\x1b[5~");
        assert_eq!((state.row, state.col), (13, 0));
        key(&mut state, b"\x1b[6~");
        key(&mut state, b"\x1b[F");
        assert_eq!((state.row, state.col), (31, 15));
        key(&mut state, &[7]);
        key(&mut state, b"A1\r");
        key(&mut state, b"5\t");
        assert_eq!(state.sheets.cell(0, 0).unwrap().input(), "5");
        assert_eq!((state.row, state.col), (0, 1));
        key(&mut state, b"9999999999\t");
        assert_eq!((state.row, state.col), (0, 1));
        assert!(state.field == Field::Cell);
        assert_eq!(state.edit.text(), "9999999999");
        assert_eq!(state.sheets.cell(0, 1).unwrap().input(), "");
        let mut bytes = [0; MAX_FRAME];
        Frame::validate(state.frame(&mut bytes).unwrap(), state.view().unwrap()).unwrap();
    }
    #[test]
    fn range_buttons_prepare_checked_formulas_without_discarding_edits() {
        let (mut docs, mut sheets) = models();
        let mut state = State::new(&mut docs, &mut sheets);
        configure(&mut state, 980, 640, 1);
        click(&mut state, 20, 12);
        click(&mut state, 408, 40);
        assert!(state.field == Field::Body);
        assert!(state.status.text().starts_with("Select a cell below"));
        state.sheets.set(0, 0, "2").unwrap();
        state.sheets.set(1, 0, "4").unwrap();
        state.row = 2;
        state.range_row = 2;
        let mut value = [0; 96];
        for (x, function, expected) in [
            (408, "SUM", "6"),
            (488, "AVERAGE", "3"),
            (598, "MIN", "2"),
            (668, "MAX", "4"),
        ] {
            click(&mut state, x, 40);
            assert_eq!(state.edit.text(), std::format!("={function}(A1:A2)"));
            key(&mut state, b"\r");
            assert_eq!(
                state.sheets.display_into(2, 0, &mut value).unwrap(),
                expected
            );
        }
        key(&mut state, b"draft");
        click(&mut state, 408, 40);
        assert_eq!(state.edit.text(), "draft");
        assert!(state.field == Field::Cell);
        assert!(state
            .status
            .text()
            .starts_with("Finish or cancel current cell"));
        key(&mut state, &[27]);
        key(&mut state, &[26]);
        assert_eq!(state.sheets.display_into(2, 0, &mut value).unwrap(), "2");
    }
    #[test]
    fn spacious_docs_and_full_grid_keep_larger_text_and_matching_hit_targets() {
        let (mut docs, mut sheets) = models();
        let mut state = State::new(&mut docs, &mut sheets);
        configure(&mut state, 980, 640, 1);
        key(&mut state, b"hello");
        click(&mut state, 143, 180);
        assert_eq!(state.docs.cursor, 2);
        let mut bytes = [0; MAX_FRAME];
        let frame =
            Frame::validate(state.frame(&mut bytes).unwrap(), state.view().unwrap()).unwrap();
        assert!(frame.ops().any(|op| matches!(
            op,
            Ok(Op::Text {
                text: "hello",
                size: 16,
                ..
            })
        )));
        state.docs.mark_saved();
        click(&mut state, 20, 12);
        for row in 0..12 {
            for col in 0..8 {
                state.sheets.set(row, col, "ABCDEFGHIJKL").unwrap();
            }
        }
        let last_column = 28 + 7 * state.cell_width() + 5;
        click(&mut state, last_column, 136 + 11 * 24 + 5);
        assert_eq!((state.row, state.col), (11, 7));
        state.scroll_cell();
        assert_eq!((state.first_row, state.first_col), (0, 0));
        let frame =
            Frame::validate(state.frame(&mut bytes).unwrap(), state.view().unwrap()).unwrap();
        assert_eq!(
            frame
                .ops()
                .filter(|op| matches!(
                    op,
                    Ok(Op::Text {
                        text: "ABCDEFGHIJKL",
                        size: 12,
                        y,
                        ..
                    }) if *y >= 136
                ))
                .count(),
            96
        );
    }
    #[test]
    fn actual_docs_events_style_search_history_and_guarded_navigation() {
        let (mut docs, mut sheets) = models();
        let mut state = State::new(&mut docs, &mut sheets);
        configure(&mut state, 360, 480, 1);
        key(&mut state, b"Hello");
        key(&mut state, &[1]);
        click(&mut state, 20, 95);
        assert!(state.docs.style_at(0).bold);
        key(&mut state, &[6]);
        key(&mut state, b"ell\r");
        assert_eq!(
            &state.docs.text()[state.docs.cursor.min(state.docs.anchor)
                ..state.docs.cursor.max(state.docs.anchor)],
            "ell"
        );
        let mut bytes = [0; MAX_FRAME];
        let frame =
            Frame::validate(state.frame(&mut bytes).unwrap(), state.view().unwrap()).unwrap();
        assert!(frame
            .ops()
            .any(|op| matches!(op, Ok(Op::Text { text: "ell", .. }))));
        click(&mut state, 5, 40);
        assert!(state.request.is_none());
        key(&mut state, b"n");
        assert_eq!(state.docs.text(), "Hello");
        click(&mut state, 5, 40);
        key(&mut state, b"y");
        assert_eq!(state.request, Some(Action::New));
        state.request = None;
        key(&mut state, &[26]);
        assert!(!state.docs.style_at(0).bold);
        key(&mut state, &[25]);
        assert!(state.docs.style_at(0).bold);
    }
    #[test]
    fn sheets_keyboard_commit_reference_updates_and_visible_errors() {
        let (mut docs, mut sheets) = models();
        let mut state = State::new(&mut docs, &mut sheets);
        configure(&mut state, 360, 480, 1);
        click(&mut state, 20, 12);
        assert_eq!(state.module, Module::Sheets);
        key(&mut state, b"0.1\r");
        key(&mut state, b"\x1b[C");
        key(&mut state, b"=A1+0.2\r");
        let mut value = [0; 96];
        assert_eq!(state.sheets.display_into(0, 1, &mut value).unwrap(), "0.3");
        state.sheets.set(0, 0, "0.4").unwrap();
        assert_eq!(state.sheets.display_into(0, 1, &mut value).unwrap(), "0.6");
        state.sheets.set(0, 1, "=1/0").unwrap();
        let error = state
            .sheets
            .display_into(0, 1, &mut value)
            .unwrap()
            .to_owned();
        let mut bytes = [0; MAX_FRAME];
        let frame =
            Frame::validate(state.frame(&mut bytes).unwrap(), state.view().unwrap()).unwrap();
        assert!(frame
            .ops()
            .any(|op| matches!(op, Ok(Op::Text { text, .. }) if text == error)));
        key(&mut state, &[3]);
        key(&mut state, b"\x1b[C");
        key(&mut state, &[22]);
        assert_eq!(state.sheets.cell(0, 2).unwrap().input(), "=1/0");
    }
    #[test]
    fn accepting_unchanged_imported_text_does_not_coerce_or_execute_it() {
        let (mut docs, mut sheets) = models();
        let mut state = State::new(&mut docs, &mut sheets);
        configure(&mut state, 360, 480, 1);
        state.sheets.import_csv(b"001,=1+1\r\n").unwrap();
        state.sheets.mark_saved();
        click(&mut state, 20, 12);
        let mut value = [0; 96];
        for (col, expected) in [(0, "001"), (1, "=1+1")] {
            state.col = col;
            key(&mut state, b"\r");
            key(&mut state, b"\r");
            assert_eq!(
                state.sheets.display_into(0, col, &mut value).unwrap(),
                expected
            );
            assert!(!state.sheets.dirty);
        }
    }
    #[test]
    fn small_configures_keep_drafts_and_close_confirmation_alive() {
        let (mut docs, mut sheets) = models();
        let mut state = State::new(&mut docs, &mut sheets);
        configure(&mut state, 360, 480, 1);
        key(&mut state, b"retained");
        configure(&mut state, 320, 240, 1);
        key(&mut state, b"x");
        assert_eq!(state.docs.text(), "retained");
        state.close_request();
        assert_eq!(state.close_decision.take(), Some(CloseDecision::Wait));
        let mut bytes = [0; MAX_FRAME];
        let frame =
            Frame::validate(state.frame(&mut bytes).unwrap(), state.view().unwrap()).unwrap();
        assert!(frame.ops().any(|op| matches!(
            op,
            Ok(Op::Text {
                text: "Unsaved: Y discard, N keep",
                ..
            })
        )));
        key(&mut state, b"n");
        assert_eq!(state.close_decision.take(), Some(CloseDecision::Cancel));
        configure(&mut state, 360, 480, 1);
        key(&mut state, b"x");
        assert_eq!(state.docs.text(), "retainedx");
    }
    #[test]
    fn complex_styles_keep_text_and_caret_visible_with_an_explicit_warning() {
        use core::fmt::Write;
        let (mut docs, mut sheets) = models();
        let mut state = State::new(&mut docs, &mut sheets);
        configure(&mut state, 1280, 800, 1);
        let mut text = Input::<512>::default();
        for _ in 0..40 {
            text.append("ab").unwrap();
        }
        for row in 1..14 {
            write!(text, "\nrow{}", row).unwrap();
        }
        state.docs.import_txt(text.text().as_bytes()).unwrap();
        for at in (0..80).step_by(2) {
            state.docs.move_cursor(at, false).unwrap();
            state.docs.move_cursor(at + 1, true).unwrap();
            state.docs.toggle_bold().unwrap();
        }
        state.docs.move_cursor(text.text().len(), false).unwrap();
        state.reset_navigation();
        let mut bytes = [0; MAX_FRAME];
        let frame =
            Frame::validate(state.frame(&mut bytes).unwrap(), state.view().unwrap()).unwrap();
        assert!(frame.ops().any(|op| matches!(
            op,
            Ok(Op::Text {
                text: "row13",
                y: 696,
                ..
            })
        )));
        assert!(frame.ops().any(|op| matches!(
            op,
            Ok(Op::Rect(
                minik_gui::Box2 {
                    y: 696,
                    w: 1,
                    h: 28,
                    ..
                },
                _
            ))
        )));
        assert!(frame.ops().any(
            |op| matches!(op, Ok(Op::Text { text, .. }) if text.contains("styles simplified"))
        ));
        assert_eq!(state.docs.text(), text.text());
        state.close_request();
        Frame::validate(state.frame(&mut bytes).unwrap(), state.view().unwrap()).unwrap();
    }
    #[test]
    fn paths_focus_unicode_and_all_supported_window_frames() {
        let (mut docs, mut sheets) = models();
        let mut state = State::new(&mut docs, &mut sheets);
        for (w, h, scale) in [(320, 400, 1), (360, 480, 2), (1280, 800, 2)] {
            configure(&mut state, w, h, scale);
            key(&mut state, "é".as_bytes());
            state.event(Event::Focus(false)).unwrap();
            key(&mut state, b"x");
            state.event(Event::Focus(true)).unwrap();
            if w >= 800 {
                click(&mut state, 60, 12);
            } else {
                click(&mut state, 20, 70);
            }
            key(&mut state, b"/data/custom.mdoc\r");
            assert_eq!(state.path.text(), "/data/custom.mdoc");
            let mut bytes = [0; MAX_FRAME];
            Frame::validate(state.frame(&mut bytes).unwrap(), state.view().unwrap()).unwrap();
            state.docs.mark_saved();
            click(&mut state, 20, 12);
            Frame::validate(state.frame(&mut bytes).unwrap(), state.view().unwrap()).unwrap();
            click(&mut state, 20, 12);
            assert_eq!(state.path.text(), "/data/custom.mdoc");
        }
        assert_eq!(state.docs.text(), "ééé");
    }
    #[test]
    fn negotiated_close_keeps_both_drafts_until_explicit_decision() {
        let (mut docs, mut sheets) = models();
        let mut state = State::new(&mut docs, &mut sheets);
        configure(&mut state, 360, 480, 1);
        key(&mut state, b"retained");
        state.close_request();
        assert_eq!(state.close_decision.take(), Some(CloseDecision::Wait));
        key(&mut state, b"n");
        assert_eq!(state.close_decision.take(), Some(CloseDecision::Cancel));
        assert_eq!(state.docs.text(), "retained");
        state.close_request();
        state.close_decision.take();
        key(&mut state, b"s");
        assert_eq!(state.request.take(), Some(Action::Save));
        assert_eq!(state.docs.text(), "retained");
        key(&mut state, b"y");
        assert_eq!(state.close_decision.take(), Some(CloseDecision::Accept));
    }
    #[test]
    fn switching_modules_retains_a_pending_cell_edit() {
        let (mut docs, mut sheets) = models();
        let mut state = State::new(&mut docs, &mut sheets);
        configure(&mut state, 360, 480, 1);
        click(&mut state, 20, 12);
        key(&mut state, b"123");
        click(&mut state, 20, 12);
        assert_eq!(state.module, Module::Sheets);
        key(&mut state, b"y");
        assert_eq!(state.module, Module::Docs);
        assert_eq!(state.sheets.cell(0, 0).unwrap().input(), "123");
        assert!(state.sheets.dirty);
    }
    #[test]
    fn selection_arrows_collapse_to_character_boundaries() {
        let (mut docs, mut sheets) = models();
        let mut state = State::new(&mut docs, &mut sheets);
        configure(&mut state, 360, 480, 1);
        key(&mut state, "abéz".as_bytes());
        state.docs.move_cursor(1, false).unwrap();
        state.docs.move_cursor(4, true).unwrap();
        key(&mut state, b"\x1b[C");
        assert_eq!((state.docs.cursor, state.docs.anchor), (4, 4));
        state.docs.move_cursor(1, false).unwrap();
        state.docs.move_cursor(4, true).unwrap();
        key(&mut state, b"\x1b[D");
        assert_eq!((state.docs.cursor, state.docs.anchor), (1, 1));
        state.docs.toggle_list().unwrap();
        click(&mut state, 36, 140);
        assert_eq!(state.docs.cursor, 0);
    }
    #[test]
    fn loading_and_undo_keep_the_caret_visible_and_paths_clear_old_success() {
        use core::fmt::Write;
        let (mut docs, mut sheets) = models();
        let mut state = State::new(&mut docs, &mut sheets);
        configure(&mut state, 360, 480, 1);
        let mut text = Input::<512>::default();
        for row in 0..40 {
            writeln!(text, "row{}", row).unwrap();
        }
        state.docs.import_txt(text.text().as_bytes()).unwrap();
        state.docs.move_cursor(text.text().len(), false).unwrap();
        state.reset_navigation();
        assert!(state.doc_top > 0);
        state.docs.move_cursor(0, false).unwrap();
        key(&mut state, b"x");
        key(&mut state, &[1]);
        assert!(state.doc_top > 0);
        key(&mut state, &[26]);
        assert_eq!((state.docs.cursor, state.doc_top), (0, 0));
        let mut bytes = [0; MAX_FRAME];
        let frame =
            Frame::validate(state.frame(&mut bytes).unwrap(), state.view().unwrap()).unwrap();
        assert!(frame
            .ops()
            .any(|op| matches!(op, Ok(Op::Text { text: "row0", .. }))));
        state.message("Opened native file");
        click(&mut state, 20, 70);
        assert_eq!(state.status.text(), "Editing file path; Enter accepts");
        key(&mut state, b"/data/test.mdoc");
        key(&mut state, b"\r");
        assert_eq!(state.status.text(), "Path ready; use Open, Save or Import");
    }
}
impl<'a> State<'a> {
    pub fn new(docs: &'a mut Document, sheets: &'a mut Sheet) -> Self {
        let mut state = Self {
            docs,
            sheets,
            module: Module::Docs,
            view: None,
            buttons: 0,
            shift: false,
            field: Field::Body,
            replace_input: false,
            pending: None,
            request: None,
            path: Input::default(),
            module_paths: [Input::default(), Input::default()],
            find: Input::default(),
            edit: Input::default(),
            status: Input::default(),
            row: 0,
            col: 0,
            first_row: 0,
            first_col: 0,
            doc_top: 0,
            doc_left: 0,
            range_row: 0,
            range_col: 0,
            exit: false,
            close_decision: None,
        };
        state.path.set("/data/document.mdoc").expect("bounded");
        state.module_paths[0]
            .set("/data/document.mdoc")
            .expect("bounded");
        state.module_paths[1]
            .set("/data/workbook.msheet")
            .expect("bounded");
        state.message("Native Docs / UTF8 retained; unsupported glyphs shown as ?");
        state
    }
    pub fn message(&mut self, message: &str) {
        self.status.set(message).expect("bounded status message");
    }
    pub fn dirty(&self) -> bool {
        (match self.module {
            Module::Docs => self.docs.dirty,
            Module::Sheets => self.sheets.dirty,
        }) || self.field == Field::Cell
    }
    pub fn view(&self) -> Result<View, Fault> {
        self.view.ok_or(Fault::Ownership)
    }
    pub fn guarded(&mut self, action: Action) {
        if self.field == Field::Cell && matches!(action, Action::Save | Action::Export) {
            self.commit_cell();
            if self.field == Field::Cell {
                return;
            }
        }
        let dirty = if action == Action::Exit {
            self.docs.dirty || self.sheets.dirty || self.field == Field::Cell
        } else {
            self.dirty()
        };
        if dirty
            && matches!(
                action,
                Action::New | Action::Open | Action::Import | Action::Exit
            )
        {
            self.pending = Some(Pending::Action(action));
        } else {
            self.request = Some(action);
        }
    }
    pub fn close_request(&mut self) {
        if self.docs.dirty || self.sheets.dirty || self.field == Field::Cell {
            self.pending = Some(Pending::HostClose);
            self.close_decision = Some(CloseDecision::Wait);
        } else {
            self.close_decision = Some(CloseDecision::Accept);
        }
    }
    pub fn reset_navigation(&mut self) {
        self.row = 0;
        self.col = 0;
        self.first_row = 0;
        self.first_col = 0;
        self.doc_top = 0;
        self.doc_left = 0;
        self.range_row = 0;
        self.range_col = 0;
        self.field = Field::Body;
        self.replace_input = false;
        if self.module == Module::Docs {
            self.scroll_doc();
        }
    }
    fn cancel(&mut self) {
        if matches!(self.pending, Some(Pending::HostClose)) {
            self.close_decision = Some(CloseDecision::Cancel);
        }
        self.pending = None;
    }
    fn switch(&mut self) {
        if self.field == Field::Cell {
            self.commit_cell();
            if self.field == Field::Cell {
                return;
            }
        }
        self.module_paths[usize::from(self.module == Module::Sheets)] = self.path.clone();
        self.module = match self.module {
            Module::Docs => Module::Sheets,
            Module::Sheets => Module::Docs,
        };
        self.path = self.module_paths[usize::from(self.module == Module::Sheets)].clone();
        self.field = Field::Body;
        self.message("Module switched; the other draft remains in memory");
    }
    pub fn event(&mut self, event: Event) -> Result<(), Fault> {
        match event {
            Event::Configure(view) => {
                view.validate()?;
                self.view = Some(view);
                if self.module == Module::Docs {
                    self.scroll_doc();
                } else {
                    self.scroll_cell();
                }
            }
            Event::Focus(focused) => {
                self.view.as_mut().ok_or(Fault::Ownership)?.focused = focused;
                self.buttons = 0;
                self.shift = false;
            }
            Event::Key {
                scan,
                bytes,
                length,
            } => {
                if length > 8 {
                    return Err(Fault::Length);
                }
                if self.view()?.focused {
                    self.key(scan, &bytes[..usize::from(length)]);
                }
            }
            Event::Pointer { x, y, buttons } => {
                let view = self.view()?;
                if x >= view.width || y >= view.height || buttons > 7 {
                    return Err(Fault::Geometry);
                }
                if view.focused
                    && view.width >= 320
                    && view.height >= 400
                    && buttons & 1 != 0
                    && self.buttons & 1 == 0
                {
                    self.click(x, y);
                } else if view.focused
                    && buttons & 1 != 0
                    && self.buttons & 1 != 0
                    && self.module == Module::Sheets
                    && self.field == Field::Body
                    && self.pending.is_none()
                    && view.height >= 400
                {
                    if let Some((row, col)) = self.sheet_hit(x, y) {
                        self.row = row;
                        self.col = col;
                    }
                } else if view.focused
                    && buttons & 1 != 0
                    && self.buttons & 1 != 0
                    && self.module == Module::Docs
                    && self.field == Field::Body
                    && self.pending.is_none()
                    && view.height >= 400
                    && y >= self.doc_origin().1
                    && y < view.height - 54
                {
                    let shift = self.shift;
                    self.shift = true;
                    self.click(x, y);
                    self.shift = shift;
                }
                self.buttons = buttons;
            }
            Event::Close => (),
        }
        Ok(())
    }
    fn key(&mut self, scan: u32, bytes: &[u8]) {
        if matches!(scan, 42 | 54) {
            self.shift = true;
            return;
        }
        if matches!(scan, 170 | 182) {
            self.shift = false;
            return;
        }
        if scan < 256 && scan & 128 != 0 {
            return;
        }
        if bytes.len() > 1 && !bytes.starts_with(b"\x1b[") && bytes.iter().any(u8::is_ascii_control)
        {
            match core::str::from_utf8(bytes) {
                Ok(text) => {
                    for ch in text.chars() {
                        let mut encoded = [0; 4];
                        self.key(scan, ch.encode_utf8(&mut encoded).as_bytes());
                    }
                }
                Err(_) => self.message("Invalid UTF8 input"),
            }
            return;
        }
        if self.pending.is_some() {
            if bytes == b"y" || bytes == b"Y" {
                self.confirm();
            } else if bytes == b"n" || bytes == b"N" || bytes == [27] {
                self.cancel();
            } else if bytes == b"s" || bytes == b"S" {
                if self.field == Field::Cell {
                    self.commit_cell();
                    if self.field == Field::Cell {
                        return;
                    }
                }
                self.request = Some(Action::Save);
            }
            return;
        }
        if self
            .view
            .is_some_and(|view| view.width < 320 || view.height < 400)
        {
            if bytes == [19] && matches!(self.field, Field::Body | Field::Cell) {
                self.guarded(Action::Save);
            } else {
                self.message("Resize the window to edit");
            }
            return;
        }
        if matches!(
            self.field,
            Field::Path
                | Field::Find
                | Field::Cell
                | Field::Address
                | Field::ReplaceQuery
                | Field::ReplaceValue
        ) {
            if self.field == Field::Cell && matches!(bytes, b"\t" | b"\x1b[Z") {
                self.commit_cell();
                if self.field != Field::Cell {
                    self.tab_cell(self.shift || bytes == b"\x1b[Z");
                }
                return;
            }
            if bytes == [1] {
                self.replace_input = true;
                return;
            }
            if bytes == [27] {
                self.field = Field::Body;
                return;
            }
            if bytes == b"\r" || bytes == b"\n" {
                match self.field {
                    Field::Cell => self.commit_cell(),
                    Field::Find => {
                        match self.docs.find(self.find.text()) {
                            Ok(()) => self.message("Match selected"),
                            Err(_) => self.message("Text not found"),
                        }
                        self.field = Field::Body;
                        self.scroll_doc();
                    }
                    Field::Address => match crate::office_sheets::address(self.find.text()) {
                        Ok((row, col)) => {
                            self.row = row;
                            self.col = col;
                            self.range_row = row;
                            self.range_col = col;
                            self.field = Field::Body;
                            self.scroll_cell();
                            self.message("Cell selected");
                        }
                        Err(_) => self.message("Invalid cell address; use A1 through P32"),
                    },
                    Field::ReplaceQuery => {
                        if self.find.text().is_empty() {
                            self.message("Enter nonempty search text");
                        } else {
                            self.field = Field::ReplaceValue;
                            self.edit.set("").expect("bounded");
                            self.replace_input = true;
                            self.message("Replace: enter replacement; Enter replaces all");
                        }
                    }
                    Field::ReplaceValue => {
                        match self.docs.replace_all(self.find.text(), self.edit.text()) {
                            Ok(_) => {
                                self.field = Field::Body;
                                self.scroll_doc();
                                self.message(
                                    "Replaced all matches; Ctrl-Z undoes the entire change",
                                );
                            }
                            Err(_) => self.message(
                                "Replace rejected: no match, empty query or document limit",
                            ),
                        }
                    }
                    _ => {
                        self.field = Field::Body;
                        self.message("Path ready; use Open, Save or Import");
                    }
                }
                return;
            }
            if bytes == [8] || bytes == [127] {
                if self.replace_input {
                    match self.field {
                        Field::Path => self.path.set("").expect("bounded"),
                        Field::Find | Field::Address | Field::ReplaceQuery => {
                            self.find.set("").expect("bounded")
                        }
                        _ => self.edit.set("").expect("bounded"),
                    }
                    self.replace_input = false;
                    return;
                }
                match self.field {
                    Field::Path => self.path.backspace(),
                    Field::Find | Field::Address | Field::ReplaceQuery => self.find.backspace(),
                    _ => self.edit.backspace(),
                }
            } else if !bytes.is_empty() {
                let result = core::str::from_utf8(bytes)
                    .map_err(|_| "Invalid UTF8 input")
                    .and_then(|text| {
                        if text.chars().any(|c| c.is_control()) {
                            Err("Control character rejected")
                        } else {
                            if self.replace_input {
                                match self.field {
                                    Field::Path => self.path.set("").expect("bounded"),
                                    Field::Find | Field::Address | Field::ReplaceQuery => {
                                        self.find.set("").expect("bounded")
                                    }
                                    _ => self.edit.set("").expect("bounded"),
                                }
                                self.replace_input = false;
                            }
                            match self.field {
                                Field::Path => self.path.append(text),
                                Field::Find | Field::Address | Field::ReplaceQuery => {
                                    self.find.append(text)
                                }
                                _ => self.edit.append(text),
                            }
                        }
                    });
                if let Err(error) = result {
                    self.message(error);
                }
            }
            return;
        }
        match bytes {
            [1] if self.module == Module::Sheets => {
                self.row = 0;
                self.col = 0;
                self.range_row = ROWS - 1;
                self.range_col = COLS - 1;
                self.message("Whole sheet selected; clipboard operations are limited to 64 cells");
                return;
            }
            [21] if self.module == Module::Docs => {
                if self.docs.toggle_underline().is_err() {
                    self.message("Formatting failed");
                } else {
                    self.message("Underline toggled");
                }
                return;
            }
            [18] if self.module == Module::Docs => {
                self.field = Field::ReplaceQuery;
                self.replace_input = true;
                self.message("Replace: enter search text");
                return;
            }
            [3] if self.module == Module::Docs => {
                if self.docs.copy_selection().is_err() {
                    self.message("Select text to copy");
                } else {
                    self.message("Text and styles copied internally");
                }
                return;
            }
            [24] if self.module == Module::Docs => {
                if self.docs.cut_selection().is_err() {
                    self.message("Select text to cut");
                } else {
                    self.scroll_doc();
                    self.message("Text cut internally");
                }
                return;
            }
            [22] if self.module == Module::Docs => {
                if self.docs.paste().is_err() {
                    self.message("Paste rejected: clipboard empty or document limit");
                } else {
                    self.scroll_doc();
                    self.message("Styled text pasted");
                }
                return;
            }
            [2] if self.module == Module::Docs => {
                if self.docs.toggle_bold().is_err() {
                    self.message("Formatting failed");
                } else {
                    self.message("Bold toggled");
                }
                return;
            }
            [12] if self.module == Module::Docs => {
                if self.docs.toggle_list().is_err() {
                    self.message("Formatting failed");
                } else {
                    self.message("List toggled");
                }
                return;
            }
            [7] if self.module == Module::Sheets => {
                self.field = Field::Address;
                self.replace_input = true;
                self.message("Go to cell; enter A1 through P32");
                return;
            }
            [19] => {
                self.guarded(Action::Save);
                return;
            }
            [15] => {
                self.guarded(Action::Open);
                return;
            }
            [14] => {
                self.guarded(Action::New);
                return;
            }
            [6] if self.module == Module::Docs => {
                self.field = Field::Find;
                self.replace_input = true;
                return;
            }
            [26] => {
                self.undo(false);
                return;
            }
            [25] => {
                self.undo(true);
                return;
            }
            [3] if self.module == Module::Sheets => {
                match self.sheets.copy_range(self.sheet_range()) {
                    Err(error) => self.message(error.message()),
                    Ok(()) => self.message("Range copied internally; formulas preserved verbatim"),
                }
                return;
            }
            [24] if self.module == Module::Sheets => {
                let range = self.sheet_range();
                match self
                    .sheets
                    .copy_range(range)
                    .and_then(|_| self.sheets.clear_range(range))
                {
                    Err(error) => self.message(error.message()),
                    Ok(()) => self.message("Range cut; Ctrl-Z restores the entire range"),
                }
                return;
            }
            [22] if self.module == Module::Sheets => {
                match self.sheets.paste_range(self.row, self.col) {
                    Err(error) => self.message(error.message()),
                    Ok(()) => {
                        if let Some((rows, cols)) = self.sheets.clipboard_shape() {
                            self.range_row = self.row + rows - 1;
                            self.range_col = self.col + cols - 1;
                        }
                        self.message("Range pasted; Ctrl-Z undoes the entire range");
                    }
                }
                return;
            }
            _ => (),
        }
        if self.module == Module::Sheets {
            let moving = matches!(
                bytes,
                b"\x1b[A"
                    | b"\x1b[B"
                    | b"\x1b[C"
                    | b"\x1b[D"
                    | b"\x1b[H"
                    | b"\x1b[F"
                    | b"\x1b[5~"
                    | b"\x1b[6~"
            );
            match bytes {
                b"\x1b[A" => self.row = self.row.saturating_sub(1),
                b"\x1b[B" => self.row = (self.row + 1).min(ROWS - 1),
                b"\x1b[D" => self.col = self.col.saturating_sub(1),
                b"\x1b[C" => self.col = (self.col + 1).min(COLS - 1),
                b"\t" | b"\x1b[Z" => {
                    self.tab_cell(self.shift || bytes == b"\x1b[Z");
                    return;
                }
                b"\x1b[H" => self.col = 0,
                b"\x1b[F" => self.col = COLS - 1,
                b"\x1b[5~" => self.row = self.row.saturating_sub(self.sheet_rows()),
                b"\x1b[6~" => self.row = (self.row + self.sheet_rows()).min(ROWS - 1),
                b"\r" | b"\n" => self.start_cell(false),
                [8] | [127] | b"\x1b[3~" => self.clear_cells(),
                _ if !bytes.is_empty() => {
                    self.start_cell(true);
                    match core::str::from_utf8(bytes) {
                        Ok(text) => {
                            if self.edit.append(text).is_err() {
                                self.message("Cell input limit: 96 bytes");
                            }
                        }
                        Err(_) => self.message("Invalid UTF8 input"),
                    }
                }
                _ => (),
            }
            if moving && !self.shift {
                self.range_row = self.row;
                self.range_col = self.col;
            }
            self.scroll_cell();
            return;
        }
        let result = match bytes {
            b"\x1b[H" => {
                let at = self.docs.text()[..self.docs.cursor]
                    .rfind('\n')
                    .map_or(0, |at| at + 1);
                self.docs.move_cursor(at, self.shift)
            }
            b"\x1b[F" => {
                let at = self.docs.text()[self.docs.cursor..]
                    .find('\n')
                    .map_or(self.docs.text().len(), |at| self.docs.cursor + at);
                self.docs.move_cursor(at, self.shift)
            }
            b"\x1b[3~" => self.docs.delete(),
            b"\x1b[D" => {
                let at = if !self.shift && self.docs.cursor != self.docs.anchor {
                    self.docs.cursor.min(self.docs.anchor)
                } else {
                    self.docs.text()[..self.docs.cursor]
                        .char_indices()
                        .next_back()
                        .map_or(0, |(at, _)| at)
                };
                self.docs.move_cursor(at, self.shift)
            }
            b"\x1b[C" => {
                let at = if !self.shift && self.docs.cursor != self.docs.anchor {
                    self.docs.cursor.max(self.docs.anchor)
                } else {
                    self.docs.text()[self.docs.cursor..]
                        .chars()
                        .next()
                        .map_or(self.docs.cursor, |c| self.docs.cursor + c.len_utf8())
                };
                self.docs.move_cursor(at, self.shift)
            }
            b"\x1b[A" => self.docs.vertical(false, self.shift),
            b"\x1b[B" => self.docs.vertical(true, self.shift),
            [8] | [127] => self.docs.backspace(),
            b"\r" | b"\n" => self.docs.insert("\n"),
            b"\t" => self.docs.insert("\t"),
            [1] => self
                .docs
                .move_cursor(0, false)
                .and_then(|_| self.docs.move_cursor(self.docs.text().len(), true)),
            _ if !bytes.is_empty() => match core::str::from_utf8(bytes) {
                Ok(text) => self.docs.insert(text),
                Err(_) => {
                    self.message("Invalid UTF8 input");
                    return;
                }
            },
            _ => return,
        };
        if result.is_err() {
            self.message("Document edit rejected: limit or invalid input");
        }
        self.scroll_doc();
    }
    fn confirm(&mut self) {
        if let Some(pending) = self.pending.take() {
            match pending {
                Pending::Switch => self.switch(),
                Pending::Action(action) => self.request = Some(action),
                Pending::HostClose => self.close_decision = Some(CloseDecision::Accept),
            }
        }
    }
    fn start_cell(&mut self, blank: bool) {
        self.range_row = self.row;
        self.range_col = self.col;
        let value = if blank {
            ""
        } else {
            self.sheets
                .cell(self.row, self.col)
                .expect("bounded selection")
                .input()
        };
        if self.edit.set(value).is_err() {
            self.message("Cell exceeds edit capacity");
            return;
        }
        self.field = Field::Cell;
        self.replace_input = false;
    }
    fn commit_cell(&mut self) {
        if self.edit.text()
            == self
                .sheets
                .cell(self.row, self.col)
                .expect("bounded selection")
                .input()
        {
            self.field = Field::Body;
            self.message("Cell unchanged");
            return;
        }
        match self.sheets.set(self.row, self.col, self.edit.text()) {
            Ok(()) => {
                self.field = Field::Body;
                self.message("Cell updated; formulas recalculated");
            }
            Err(_) => self.message("Cell rejected: limit or invalid input"),
        }
    }
    fn tab_cell(&mut self, backwards: bool) {
        let index = self.row * COLS + self.col;
        let next = if backwards {
            index.saturating_sub(1)
        } else {
            (index + 1).min(ROWS * COLS - 1)
        };
        self.row = next / COLS;
        self.col = next % COLS;
        self.range_row = self.row;
        self.range_col = self.col;
        self.scroll_cell();
    }
    fn range_function(&mut self, name: &str) {
        use core::fmt::Write;
        if self.field == Field::Cell {
            self.message("Finish or cancel current cell before inserting a function");
            return;
        }
        let range = self.sheet_range();
        if range.count() > 1 {
            if range.bottom + 1 == ROWS {
                self.message("No row below the selected range for the result");
                return;
            }
            let mut formula = Input::<96>::default();
            if write!(
                formula,
                "={name}({}{}:{}{})",
                char::from(b'A' + range.left as u8),
                range.top + 1,
                char::from(b'A' + range.right as u8),
                range.bottom + 1
            )
            .is_err()
            {
                self.message("Formula exceeds input capacity");
                return;
            }
            self.row = range.bottom + 1;
            self.col = range.left;
            self.range_row = self.row;
            self.range_col = self.col;
            self.edit = formula;
            self.field = Field::Cell;
            self.replace_input = false;
            self.scroll_cell();
            self.message("Selected range prepared; Enter applies below it");
            return;
        }
        if self.row == 0 {
            self.message("Select a cell below the data for a column function");
            return;
        }
        let mut formula = Input::<96>::default();
        let col = char::from(b'A' + self.col as u8);
        if write!(formula, "={name}({col}1:{col}{})", self.row).is_err() {
            self.message("Formula exceeds input capacity");
            return;
        }
        self.edit = formula;
        self.field = Field::Cell;
        self.replace_input = false;
        self.message("Column range prepared; Enter applies, Escape cancels");
    }
    fn undo(&mut self, redo: bool) {
        let success = match self.module {
            Module::Docs => if redo {
                self.docs.redo()
            } else {
                self.docs.undo()
            }
            .is_ok(),
            Module::Sheets => if redo {
                self.sheets.redo()
            } else {
                self.sheets.undo()
            }
            .is_ok(),
        };
        if !success {
            self.message("No more history");
        } else {
            if self.module == Module::Docs {
                self.scroll_doc();
            }
            self.message(if redo { "Redo applied" } else { "Undo applied" });
        }
    }
    fn sheet_range(&self) -> CellRange {
        CellRange::new(self.row, self.col, self.range_row, self.range_col)
            .expect("bounded selection")
    }
    fn clear_cells(&mut self) {
        let range = self.sheet_range();
        match self.sheets.clear_range(range) {
            Ok(()) => self.message("Range cleared; Ctrl-Z restores every cell"),
            Err(error) => self.message(error.message()),
        }
    }
    fn sheet_hit(&self, x: u16, y: u16) -> Option<(usize, usize)> {
        let view = self.view?;
        let cols = usize::from(view.width.saturating_sub(28) / self.cell_width())
            .min(8)
            .min(COLS - self.first_col);
        let rows = usize::from(view.height.saturating_sub(188) / 24)
            .min(self.sheet_rows())
            .min(ROWS - self.first_row);
        if x < 28
            || y < 136
            || usize::from(x - 28) >= cols * usize::from(self.cell_width())
            || usize::from(y - 136) >= rows * 24
        {
            return None;
        }
        Some((
            self.first_row + usize::from((y - 136) / 24),
            self.first_col + usize::from((x - 28) / self.cell_width()),
        ))
    }
    fn doc_size(&self, style: Style) -> u8 {
        match style.heading {
            1 => {
                if self.spacious() {
                    24
                } else {
                    16
                }
            }
            2 => {
                if self.spacious() {
                    16
                } else {
                    12
                }
            }
            _ => self.body_size(),
        }
    }
    fn doc_prefix(&self, target: usize, style: Style) -> Result<Input<16>, Fault> {
        use core::fmt::Write;
        let mut prefix = Input::<16>::default();
        if !style.list {
            return Ok(prefix);
        }
        if style.numbered {
            let mut at = 0;
            let mut number = 0;
            for (index, line) in self.docs.text().split('\n').enumerate().take(target + 1) {
                if self.docs.style_at(at).numbered {
                    number += 1;
                } else {
                    number = 0;
                }
                if index == target {
                    break;
                }
                at += line.len() + 1;
            }
            write!(prefix, "{number}.").map_err(|_| Fault::Text)?;
        } else {
            prefix.set("-").map_err(|_| Fault::Text)?;
        }
        Ok(prefix)
    }
    fn spacious(&self) -> bool {
        self.view.is_some_and(|v| v.width >= 800)
    }
    fn doc_page(&self) -> (u16, u16) {
        let width = self.view.map_or(360, |v| v.width);
        if self.spacious() {
            let paper = width.saturating_sub(96).min(816);
            ((width - paper) / 2, paper)
        } else {
            (8, width.saturating_sub(16))
        }
    }
    fn doc_origin(&self) -> (u16, u16) {
        let (left, _) = self.doc_page();
        if self.spacious() {
            (left + 40, 176)
        } else {
            (16, 132)
        }
    }
    fn body_size(&self) -> u8 {
        if self.spacious() {
            16
        } else {
            12
        }
    }
    fn cell_width(&self) -> u16 {
        if self.spacious() {
            (self.view.expect("configured").width - 28) / 8
        } else {
            78
        }
    }
    fn sheet_rows(&self) -> usize {
        if self.spacious() {
            18
        } else {
            10
        }
    }
    fn scroll_cell(&mut self) {
        let view = match self.view {
            Some(v) => v,
            None => return,
        };
        let columns = usize::from(view.width.saturating_sub(28) / self.cell_width()).clamp(1, 8);
        let rows = usize::from(view.height.saturating_sub(188) / 24).clamp(1, self.sheet_rows());
        if self.row < self.first_row {
            self.first_row = self.row;
        }
        if self.row >= self.first_row + rows {
            self.first_row = self.row + 1 - rows;
        }
        if self.col < self.first_col {
            self.first_col = self.col;
        }
        if self.col >= self.first_col + columns {
            self.first_col = self.col + 1 - columns;
        }
    }
    fn scroll_doc(&mut self) {
        let line = self.docs.text()[..self.docs.cursor]
            .bytes()
            .filter(|&b| b == b'\n')
            .count();
        if line < self.doc_top {
            self.doc_top = line;
        }
        let rows = self
            .view
            .map_or(6, |v| {
                usize::from(
                    v.height.saturating_sub(self.doc_origin().1 + 58) / self.doc_line_step(),
                )
            })
            .clamp(1, 20);
        if line >= self.doc_top + rows {
            self.doc_top = line + 1 - rows;
        }
        let before = &self.docs.text()[..self.docs.cursor];
        let column = before
            .rsplit('\n')
            .next()
            .map_or(0, |text| text.chars().count());
        let width = self
            .view
            .map_or(24, |_| {
                usize::from(self.doc_page().1.saturating_sub(80) / 17)
            })
            .clamp(1, 80);
        if column < self.doc_left {
            self.doc_left = column;
        }
        if column >= self.doc_left + width {
            self.doc_left = column + 1 - width;
        }
    }
    fn doc_line_step(&self) -> u16 {
        if self.spacious() {
            40
        } else {
            32
        }
    }
    fn confirmation_origin(&self) -> (u16, u16) {
        let view = self.view.expect("configured");
        ((view.width - 480) / 2, (view.height - 160) / 2)
    }
    fn click(&mut self, x: u16, y: u16) {
        if self.pending.is_some() {
            let (x, y) = if self.spacious() {
                let (left, top) = self.confirmation_origin();
                if !(top + 116..top + 144).contains(&y) {
                    return;
                }
                if (left + 24..left + 136).contains(&x) {
                    (20, 230)
                } else if (left + 240..left + 332).contains(&x) {
                    (120, 230)
                } else if (left + 348..left + 452).contains(&x) {
                    (240, 230)
                } else {
                    return;
                }
            } else {
                (x, y)
            };
            if (220..250).contains(&y) {
                if x < 110 {
                    self.confirm();
                } else if x < 220 {
                    self.cancel();
                } else {
                    if self.field == Field::Cell {
                        self.commit_cell();
                        if self.field == Field::Cell {
                            return;
                        }
                        if matches!(self.field, Field::ReplaceQuery | Field::ReplaceValue) {
                            return;
                        }
                        if self.field == Field::Cell && y >= 56 {
                            self.commit_cell();
                            if self.field == Field::Cell {
                                return;
                            }
                        }
                    }
                    self.request = Some(Action::Save);
                }
            }
            return;
        }
        if self.spacious() {
            if y < 28 {
                let width = self.view.expect("configured").width;
                let segment = if (width - 168..width - 76).contains(&x) {
                    Some(if x < width - 124 {
                        Module::Docs
                    } else {
                        Module::Sheets
                    })
                } else {
                    None
                };
                if x < 36 || segment.is_some_and(|module| module != self.module) {
                    if self.dirty() {
                        self.pending = Some(Pending::Switch);
                    } else {
                        self.switch();
                    }
                } else if x >= width - 68 {
                    self.guarded(Action::Exit);
                } else if x < width - 286 {
                    self.field = Field::Path;
                    self.replace_input = true;
                    self.message("Editing file path; Enter accepts");
                }
                return;
            }
            if (60..112).contains(&y) && self.module == Module::Docs {
                let result = match x {
                    12..=43 => {
                        self.undo(false);
                        return;
                    }
                    44..=79 => {
                        self.undo(true);
                        return;
                    }
                    96..=167 => self.docs.heading(0),
                    168..=215 => self.docs.heading(1),
                    216..=263 => self.docs.heading(2),
                    280..=319 => self.docs.toggle_bold(),
                    320..=359 => self.docs.toggle_underline(),
                    376..=415 => self.docs.set_color(0),
                    416..=455 => self.docs.set_color(1),
                    456..=495 => self.docs.set_color(2),
                    496..=535 => self.docs.set_color(3),
                    552..=591 => self.docs.toggle_list(),
                    592..=631 => self.docs.numbered_list(),
                    648..=687 => self.docs.apply_style(Style::NORMAL),
                    _ => return,
                };
                if result.is_err() {
                    self.message("Formatting failed");
                }
                return;
            }
            if (60..84).contains(&y) && self.module == Module::Sheets {
                match x {
                    12..=43 => self.undo(false),
                    44..=79 => self.undo(true),
                    96..=167 => self.key(0, &[24]),
                    168..=239 => self.key(0, &[3]),
                    240..=319 => self.key(0, &[22]),
                    336..=415 => self.clear_cells(),
                    _ => (),
                }
                return;
            }
        }
        if y < 28 {
            let (switch, undo, redo) = if self.spacious() {
                (140, 215, 285)
            } else {
                (110, 175, 230)
            };
            if x < switch {
                if self.dirty() {
                    self.pending = Some(Pending::Switch);
                } else {
                    self.switch();
                }
            } else if x < undo {
                self.undo(false);
            } else if x < redo {
                self.undo(true);
            } else {
                self.guarded(Action::Exit);
            }
            return;
        }
        if y < 56 {
            if self.module == Module::Docs && self.spacious() && (400..920).contains(&x) {
                if x < 480 {
                    self.key(0, &[6]);
                } else if x < 590 {
                    self.key(0, &[18]);
                } else if x < 660 {
                    self.key(0, &[3]);
                } else if x < 740 {
                    self.key(0, &[22]);
                } else if x < 820 {
                    self.key(0, &[24]);
                } else if self.docs.apply_style(Style::NORMAL).is_err() {
                    self.message("Formatting failed");
                } else {
                    self.message("Selection formatting cleared");
                }
                return;
            }
            if self.module == Module::Sheets && self.spacious() && (400..740).contains(&x) {
                self.range_function(if x < 480 {
                    "SUM"
                } else if x < 590 {
                    "AVERAGE"
                } else if x < 660 {
                    "MIN"
                } else {
                    "MAX"
                });
                return;
            }
            if self.module == Module::Sheets && self.spacious() && (800..900).contains(&x) {
                self.clear_cells();
                return;
            }
            let actions = [
                Action::New,
                Action::Open,
                Action::Save,
                Action::Import,
                Action::Export,
            ];
            let index = usize::from(x / 62);
            if let Some(&action) = actions.get(index) {
                self.guarded(action);
            }
            return;
        }
        if y < 84 {
            self.field = Field::Path;
            self.replace_input = true;
            self.message("Editing file path; Enter accepts");
            return;
        }
        if self.module == Module::Docs {
            if y < 112 {
                let result = if self.spacious() {
                    match x / 76 {
                        0 => self.docs.toggle_bold(),
                        1 => self.docs.toggle_underline(),
                        2 => self.docs.heading(1),
                        3 => self.docs.heading(2),
                        4 => self.docs.heading(0),
                        5 => self.docs.toggle_list(),
                        6 => self.docs.numbered_list(),
                        7 => self.docs.set_color(1),
                        8 => self.docs.set_color(2),
                        9 => self.docs.set_color(3),
                        10 => self.docs.set_color(0),
                        _ => return,
                    }
                } else if x < 62 {
                    self.docs.toggle_bold()
                } else if x < 124 {
                    self.docs.heading(1)
                } else if x < 186 {
                    self.docs.heading(0)
                } else if x < 248 {
                    self.docs.toggle_list()
                } else {
                    self.field = Field::Find;
                    self.replace_input = true;
                    return;
                };
                if result.is_err() {
                    self.message("Formatting failed");
                }
            } else if y >= self.doc_origin().1 {
                let target =
                    self.doc_top + usize::from((y - self.doc_origin().1) / self.doc_line_step());
                let mut at = 0;
                if let Some(line) = self.docs.text().split('\n').nth(target) {
                    for previous in self.docs.text().split('\n').take(target) {
                        at += previous.len() + 1;
                    }
                    let style = self.docs.style_at(at);
                    let size = self.doc_size(style);
                    let advance = (u16::from(size) * 3 + 4) / 5;
                    let prefix = match self.doc_prefix(target, style) {
                        Ok(prefix) => prefix,
                        Err(_) => {
                            self.message("List prefix exceeds rendering capacity");
                            return;
                        }
                    };
                    let origin = self.doc_origin().0
                        + if prefix.text().is_empty() {
                            0
                        } else {
                            advance * (prefix.text().len() as u16 + 1)
                        };
                    let column = self.doc_left + usize::from(x.saturating_sub(origin) / advance);
                    at += line
                        .char_indices()
                        .nth(column)
                        .map_or(line.len(), |(i, _)| i);
                    if self.docs.move_cursor(at, self.shift).is_err() {
                        self.message("Invalid caret position");
                    } else {
                        self.scroll_doc();
                    }
                }
            }
        } else if y < 112 {
            if self.spacious() && x < 96 {
                self.key(0, &[7]);
            } else {
                self.start_cell(false);
            }
        } else if (116..136).contains(&y) && x >= 28 {
            if let Some((_, col)) = self.sheet_hit(x, 136) {
                self.range_row = ROWS - 1;
                self.range_col = col;
                self.row = 0;
                self.col = col;
                self.field = Field::Body;
            }
        } else if y >= 136 && x < 28 {
            if let Some((row, _)) = self.sheet_hit(28, y) {
                self.range_row = row;
                self.range_col = COLS - 1;
                self.row = row;
                self.col = 0;
                self.field = Field::Body;
            }
        } else if let Some((row, col)) = self.sheet_hit(x, y) {
            self.row = row;
            self.col = col;
            if !self.shift {
                self.range_row = row;
                self.range_col = col;
            }
            self.field = Field::Body;
        }
    }
    fn draw_workspace_header(&self, canvas: &mut Canvas<'_>, view: View) -> Result<(), Fault> {
        let docs = self.module == Module::Docs;
        paint::icon(
            canvas,
            view,
            12,
            12,
            if docs {
                paint::Icon::Document
            } else {
                paint::Icon::Sheet
            },
            0x636366,
        )?;
        let filename = self
            .path
            .text()
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(if docs {
                "Untitled document"
            } else {
                "Untitled spreadsheet"
            });
        let title = if self.field == Field::Path {
            self.path.text()
        } else {
            filename
        };
        let title_width = (title.chars().count().min(96) as u16 * 8).min(view.width - 344);
        let title_x = if self.field == Field::Path {
            44
        } else {
            ((view.width - title_width) / 2).min(view.width - 300 - title_width)
        };
        paint::text(
            canvas,
            View {
                width: view.width - 300,
                ..view
            },
            title_x,
            5,
            title,
            0x1f1f1f,
            12,
        )?;
        if self.field != Field::Path {
            paint::text(
                canvas,
                view,
                view.width - 286,
                10,
                if self.dirty() { "Edited" } else { "Saved" },
                0x5f6368,
                8,
            )?;
        }
        canvas.push(minik_gui::Op::Rounded(
            minik_gui::Box2 {
                x: view.width - 168,
                y: 3,
                w: 92,
                h: 24,
            },
            0xd1d1d6,
            5,
        ))?;
        canvas.push(minik_gui::Op::Rounded(
            minik_gui::Box2 {
                x: view.width - if docs { 167 } else { 123 },
                y: 4,
                w: if docs { 43 } else { 46 },
                h: 22,
            },
            0xffffff,
            4,
        ))?;
        paint::text(canvas, view, view.width - 160, 10, "Docs", 0x3c4043, 8)?;
        paint::text(canvas, view, view.width - 119, 10, "Sheets", 0x3c4043, 8)?;
        paint::text(canvas, view, view.width - 58, 10, "Close", 0x5f6368, 8)?;
        for (i, label) in ["New", "Open", "Save", "Import", "Export"]
            .iter()
            .enumerate()
        {
            paint::text(canvas, view, i as u16 * 62 + 12, 38, label, 0x3c4043, 12)?;
        }
        let labels = if docs {
            [
                (408, "Find"),
                (488, "Replace"),
                (598, "Copy"),
                (668, "Paste"),
                (748, "Cut"),
                (828, "Clear fmt"),
            ]
        } else {
            [
                (408, "SUM"),
                (488, "AVERAGE"),
                (598, "MIN"),
                (668, "MAX"),
                (808, "Clear"),
                (0, ""),
            ]
        };
        for (x, label) in labels {
            if x + minik_gui::text_width(label, 12) < view.width {
                paint::text(canvas, view, x, 38, label, 0x3c4043, 12)?;
            }
        }
        if !docs {
            paint::rect(canvas, 0, 83, view.width, 1, 0xc7c7cc)?;
            paint::rect(canvas, 86, 64, 1, 16, 0xc7c7cc)?;
            paint::icon(canvas, view, 16, 62, paint::Icon::Undo, 0x444746)?;
            paint::icon(canvas, view, 52, 62, paint::Icon::Redo, 0x444746)?;
            for (x, label) in [(100, "Cut"), (172, "Copy"), (244, "Paste"), (340, "Clear")] {
                paint::text(canvas, view, x + 8, 66, label, 0x444746, 12)?;
            }
        }
        Ok(())
    }
    fn draw_document_toolbar(&self, canvas: &mut Canvas<'_>, view: View) -> Result<(), Fault> {
        let style = self.docs.style_at(self.docs.cursor.min(self.docs.anchor));
        paint::rect(canvas, 0, 60, view.width, 52, 0xececee)?;
        paint::rect(canvas, 0, 111, view.width, 1, 0xc7c7cc)?;
        for (x, w) in [
            (12, 68),
            (96, 168),
            (280, 80),
            (376, 160),
            (552, 80),
            (648, 40),
        ] {
            paint::control(canvas, x, 70, w, 30, false)?;
        }
        for x in [44, 168, 216, 320, 592] {
            paint::rect(canvas, x, 75, 1, 20, 0xc7c7cc)?;
        }
        paint::icon(canvas, view, 16, 76, paint::Icon::Undo, 0x444746)?;
        paint::icon(canvas, view, 52, 76, paint::Icon::Redo, 0x444746)?;
        for x in [88, 272, 368, 544, 640] {
            paint::rect(canvas, x, 76, 1, 20, 0xc7c7c7)?;
        }
        for (x, w, label, active) in [
            (96, 72, "Body", style.heading == 0),
            (168, 48, "H1", style.heading == 1),
            (216, 48, "H2", style.heading == 2),
            (280, 40, "B", style.bold),
            (320, 40, "U", style.underline),
        ] {
            if active {
                canvas.push(minik_gui::Op::Rounded(
                    minik_gui::Box2 {
                        x: x + 2,
                        y: 70,
                        w: w - 4,
                        h: 30,
                    },
                    0xffffff,
                    5,
                ))?;
            }
            paint::text(canvas, view, x + 12, 79, label, 0x1f1f1f, 12)?;
            if x == 280 {
                paint::text(canvas, view, x + 13, 79, label, 0x1f1f1f, 12)?;
            } else if x == 320 {
                paint::rect(canvas, x + 11, 94, 10, 1, 0x1f1f1f)?;
            }
        }
        for (i, color) in [0x202124, 0x145dbe, 0xaf2940, 0x167249].iter().enumerate() {
            let x = 376 + i as u16 * 40;
            canvas.push(minik_gui::Op::Rounded(
                minik_gui::Box2 {
                    x: x + 7,
                    y: 74,
                    w: 26,
                    h: 22,
                },
                if style.color == i as u8 {
                    0x007aff
                } else {
                    0xb8b8bd
                },
                4,
            ))?;
            canvas.push(minik_gui::Op::Rounded(
                minik_gui::Box2 {
                    x: x + 10,
                    y: 77,
                    w: 20,
                    h: 16,
                },
                *color,
                2,
            ))?;
        }
        for (x, active, numbered) in [
            (552, style.list && !style.numbered, false),
            (592, style.numbered, true),
        ] {
            if active {
                canvas.push(minik_gui::Op::Rounded(
                    minik_gui::Box2 {
                        x,
                        y: 70,
                        w: 36,
                        h: 30,
                    },
                    0xffffff,
                    5,
                ))?;
            }
            for (i, y) in [79, 89].iter().enumerate() {
                if numbered {
                    paint::text(
                        canvas,
                        view,
                        x + 4,
                        *y - 2,
                        if i == 0 { "1" } else { "2" },
                        0x444746,
                        8,
                    )?;
                } else {
                    paint::rect(canvas, x + 5, *y, 3, 3, 0x444746)?;
                }
                paint::rect(canvas, x + 13, *y + 1, 17, 1, 0x444746)?;
            }
        }
        paint::icon(canvas, view, 656, 76, paint::Icon::Eraser, 0x444746)?;
        let (page_x, page_width) = self.doc_page();
        paint::rect(canvas, page_x, 118, page_width, 1, 0xc7c7c7)?;
        for i in 0..=page_width / 20 {
            let x = page_x + i * 20;
            if x >= page_x + page_width {
                break;
            }
            paint::rect(canvas, x, 119, 1, if i % 5 == 0 { 8 } else { 4 }, 0x9aa0a6)?;
        }
        Ok(())
    }
    pub fn frame<'b>(&self, bytes: &'b mut [u8]) -> Result<&'b [u8], Fault> {
        let view = self.view()?;
        let mut canvas = Canvas::new(
            bytes,
            view,
            if view.width < 320 || view.height < 400 {
                0x24252b
            } else {
                0xf2f2f2
            },
        )?;
        if view.width < 320 || view.height < 400 {
            paint::text(
                &mut canvas,
                view,
                0,
                0,
                "Resize Office to edit",
                0xffffff,
                8,
            )?;
            paint::text(
                &mut canvas,
                view,
                0,
                16,
                if self.pending.is_some() {
                    "Unsaved: Y discard, N keep"
                } else {
                    "Draft preserved"
                },
                0xffc8a0,
                8,
            )?;
            if self.pending.is_some() {
                paint::text(&mut canvas, view, 0, 32, "S saves active file", 0xffffff, 8)?;
            }
            paint::text(&mut canvas, view, 0, 48, self.status.text(), 0xffc8a0, 8)?;
            return Ok(canvas.finish());
        }
        if self.spacious() {
            self.draw_workspace_header(&mut canvas, view)?;
        } else {
            paint::rect(&mut canvas, 0, 0, view.width, 28, 0xffffff)?;
            canvas.push(minik_gui::Op::Rounded(
                minik_gui::Box2 {
                    x: 4,
                    y: 28,
                    w: view.width - 8,
                    h: 30,
                },
                0xececee,
                8,
            ))?;
            paint::icon(
                &mut canvas,
                view,
                8,
                4,
                if self.module == Module::Docs {
                    paint::Icon::Document
                } else {
                    paint::Icon::Sheet
                },
                if self.module == Module::Docs {
                    0x4285f4
                } else {
                    0x188038
                },
            )?;
            for (x, label) in [
                (
                    34,
                    match (self.module, self.spacious()) {
                        (Module::Docs, true) => "Docs / Sheets",
                        (Module::Sheets, true) => "Sheets / Docs",
                        (Module::Docs, false) => "Docs",
                        (Module::Sheets, false) => "Sheets",
                    },
                ),
                (if self.spacious() { 148 } else { 114 }, "Undo"),
                (if self.spacious() { 222 } else { 178 }, "Redo"),
                (if self.spacious() { 302 } else { 244 }, "Exit"),
            ] {
                if x == 34 {
                    paint::text(&mut canvas, view, x, 6, label, 0x1f1f1f, 12)?;
                } else {
                    paint::icon(
                        &mut canvas,
                        view,
                        x,
                        4,
                        match label {
                            "Undo" => paint::Icon::Undo,
                            "Redo" => paint::Icon::Redo,
                            _ => paint::Icon::Close,
                        },
                        0x5f6368,
                    )?;
                    paint::text(&mut canvas, view, x + 22, 8, label, 0x5f6368, 8)?;
                }
            }
            for (i, label) in ["New", "Open", "Save", "Import", "Export"]
                .iter()
                .enumerate()
            {
                paint::icon(
                    &mut canvas,
                    view,
                    i as u16 * 62 + 4,
                    32,
                    [
                        paint::Icon::New,
                        paint::Icon::Folder,
                        paint::Icon::Save,
                        paint::Icon::Import,
                        paint::Icon::Export,
                    ][i],
                    0x5f6368,
                )?;
                paint::text(
                    &mut canvas,
                    view,
                    i as u16 * 62 + 25,
                    36,
                    label,
                    0x3c4043,
                    8,
                )?;
            }
            if self.module == Module::Sheets && self.spacious() {
                for (x, label) in [(408, "SUM"), (488, "AVERAGE"), (598, "MIN"), (668, "MAX")] {
                    paint::text(&mut canvas, view, x, 32, "fx", 0x188038, 12)?;
                    paint::text(&mut canvas, view, x + 23, 36, label, 0x3c4043, 8)?;
                }
                paint::icon(&mut canvas, view, 808, 32, paint::Icon::Eraser, 0x5f6368)?;
                paint::text(&mut canvas, view, 831, 36, "Clear", 0x3c4043, 8)?;
            } else if self.module == Module::Docs && self.spacious() {
                for (x, label) in [
                    (408, "Find"),
                    (488, "Replace"),
                    (598, "Copy"),
                    (668, "Paste"),
                    (748, "Cut"),
                    (828, "Clear fmt"),
                ] {
                    paint::icon(
                        &mut canvas,
                        view,
                        x,
                        32,
                        match label {
                            "Find" => paint::Icon::Search,
                            "Replace" => paint::Icon::Replace,
                            "Copy" => paint::Icon::Copy,
                            "Paste" => paint::Icon::Paste,
                            "Cut" => paint::Icon::Cut,
                            _ => paint::Icon::Eraser,
                        },
                        0x5f6368,
                    )?;
                    paint::text(&mut canvas, view, x + 23, 36, label, 0x3c4043, 8)?;
                }
            }
            paint::rect(&mut canvas, 0, 60, view.width, 24, 0xffffff)?;
            paint::text(&mut canvas, view, 8, 64, self.path.text(), 0x5f6368, 12)?;
        }
        let simplified = match self.module {
            Module::Docs => {
                if self.spacious() {
                    self.draw_document_toolbar(&mut canvas, view)?;
                } else {
                    paint::text(
                        &mut canvas,
                        view,
                        8,
                        92,
                        "Bold    H1     Body   List    Find",
                        0x3c4043,
                        12,
                    )?;
                }
                let simplified = self.draw_docs(&mut canvas, view)?;
                if self.field == Field::Find {
                    paint::rect(&mut canvas, view.width - 280, 116, 264, 28, 0xffffff)?;
                    paint::text(
                        &mut canvas,
                        view,
                        view.width - 272,
                        120,
                        self.find.text(),
                        0x1f1f1f,
                        12,
                    )?;
                }
                simplified
            }
            Module::Sheets => {
                self.draw_sheets(&mut canvas, view)?;
                false
            }
        };
        use core::fmt::Write;
        let mut details = Input::<96>::default();
        if self.module == Module::Docs {
            let text = self.docs.text();
            write!(
                details,
                "{} words | {} chars | {} paragraphs | Ctrl-B bold / Ctrl-L list",
                text.split_whitespace().count(),
                text.chars().count(),
                if text.is_empty() {
                    0
                } else {
                    text.split('\n').count()
                }
            )
            .map_err(|_| Fault::Text)?;
        } else {
            let kind = self
                .sheets
                .cell(self.row, self.col)
                .map_err(|_| Fault::Geometry)?
                .kind();
            let range = self.sheet_range();
            write!(
                details,
                "{}{}:{}{} | {} cells | {:?} | Shift+arrows / Ctrl-C,V,X",
                char::from(b'A' + range.left as u8),
                range.top + 1,
                char::from(b'A' + range.right as u8),
                range.bottom + 1,
                range.count(),
                kind
            )
            .map_err(|_| Fault::Text)?;
        }
        paint::rect(&mut canvas, 0, view.height - 54, view.width, 54, 0xf2f2f2)?;
        paint::rect(&mut canvas, 0, view.height - 54, view.width, 1, 0xc7c7cc)?;
        paint::text(
            &mut canvas,
            view,
            8,
            view.height - 48,
            self.status.text(),
            0x5f6368,
            8,
        )?;
        if !self.spacious() {
            paint::text(
                &mut canvas,
                view,
                8,
                view.height - 30,
                if self.dirty() {
                    "* Unsaved | Ctrl-S save | Enter edit/accept"
                } else {
                    "Saved | Ctrl-S save | Enter edit/accept"
                },
                0x5f6368,
                8,
            )?;
        }
        paint::text(
            &mut canvas,
            view,
            8,
            view.height - 16,
            if simplified {
                "Complex styles simplified; native styles preserved"
            } else {
                details.text()
            },
            0x5f6368,
            8,
        )?;
        if self.pending.is_some() && self.spacious() {
            let (left, top) = self.confirmation_origin();
            canvas.push(minik_gui::Op::Rounded(
                minik_gui::Box2 {
                    x: left + 3,
                    y: top + 4,
                    w: 480,
                    h: 160,
                },
                0xb8b8bd,
                10,
            ))?;
            canvas.push(minik_gui::Op::Rounded(
                minik_gui::Box2 {
                    x: left,
                    y: top,
                    w: 480,
                    h: 160,
                },
                0xc7c7cc,
                10,
            ))?;
            canvas.push(minik_gui::Op::Rounded(
                minik_gui::Box2 {
                    x: left + 1,
                    y: top + 1,
                    w: 478,
                    h: 158,
                },
                0xf2f2f2,
                9,
            ))?;
            let switching = matches!(self.pending, Some(Pending::Switch));
            paint::text(
                &mut canvas,
                view,
                left + 24,
                top + 22,
                if switching {
                    "Switch application?"
                } else {
                    "Unsaved changes"
                },
                0x1c1c1e,
                16,
            )?;
            paint::text(
                &mut canvas,
                view,
                left + 24,
                top + 60,
                if switching {
                    "Both drafts stay in memory."
                } else {
                    "Changes are not saved to disk."
                },
                0x48484a,
                12,
            )?;
            paint::control(&mut canvas, left + 24, top + 116, 112, 28, true)?;
            paint::control(&mut canvas, left + 240, top + 116, 92, 28, true)?;
            canvas.push(minik_gui::Op::Rounded(
                minik_gui::Box2 {
                    x: left + 348,
                    y: top + 116,
                    w: 104,
                    h: 28,
                },
                0x007aff,
                5,
            ))?;
            paint::text(
                &mut canvas,
                view,
                left + 34,
                top + 122,
                if switching { "Switch(Y)" } else { "Discard(Y)" },
                if switching { 0x1c1c1e } else { 0xb3261e },
                12,
            )?;
            paint::text(
                &mut canvas,
                view,
                left + 250,
                top + 122,
                "Cancel(N)",
                0x1c1c1e,
                12,
            )?;
            paint::text(
                &mut canvas,
                view,
                left + 370,
                top + 122,
                "Save(S)",
                0xffffff,
                12,
            )?;
        } else if self.pending.is_some() {
            paint::rect(&mut canvas, 8, 178, view.width - 16, 82, 0x51535e)?;
            paint::text(
                &mut canvas,
                view,
                20,
                188,
                if matches!(self.pending, Some(Pending::Switch)) {
                    "Keep draft and switch?"
                } else {
                    "Unsaved drafts. Discard?"
                },
                0xffffff,
                12,
            )?;
            paint::text(&mut canvas, view, 20, 222, "Yes(Y)", 0xffc8a0, 12)?;
            paint::text(&mut canvas, view, 120, 222, "Cancel(N)", 0xffffff, 12)?;
            paint::text(&mut canvas, view, 240, 222, "Save(S)", 0xffffff, 12)?;
        } else if matches!(self.field, Field::ReplaceQuery | Field::ReplaceValue) {
            paint::rect(&mut canvas, 8, 178, view.width - 16, 112, 0xf2f2f2)?;
            paint::rect(&mut canvas, 8, 178, view.width - 16, 1, 0xc7c7cc)?;
            paint::text(
                &mut canvas,
                view,
                20,
                188,
                "Replace all | Enter advances / Esc cancels",
                0x1c1c1e,
                12,
            )?;
            paint::text(&mut canvas, view, 20, 216, self.find.text(), 0x0066cc, 12)?;
            paint::text(
                &mut canvas,
                view,
                20,
                244,
                if self.field == Field::ReplaceQuery {
                    "Enter search text"
                } else {
                    self.edit.text()
                },
                0x1c1c1e,
                12,
            )?;
        }
        Ok(canvas.finish())
    }
    fn draw_docs(&self, canvas: &mut Canvas<'_>, view: View) -> Result<bool, Fault> {
        let (page_x, page_width) = self.doc_page();
        let (origin_x, origin_y) = self.doc_origin();
        if self.spacious() {
            paint::rect(canvas, 0, 132, view.width, view.height - 186, 0xe5e5e7)?;
            paint::rect(
                canvas,
                page_x + 2,
                146,
                page_width,
                view.height - 198,
                0xe0e3e7,
            )?;
            paint::rect(canvas, page_x, 144, page_width, view.height - 198, 0xffffff)?;
            paint::rect(canvas, page_x, 144, page_width, 1, 0xdadce0)?;
            paint::rect(canvas, page_x, 144, 1, view.height - 198, 0xdadce0)?;
            paint::rect(
                canvas,
                page_x + page_width - 1,
                144,
                1,
                view.height - 198,
                0xdadce0,
            )?;
        } else {
            paint::rect(canvas, 8, 124, view.width - 16, view.height - 178, 0xffffff)?;
        }
        let mut at = 0;
        let mut runs = 0;
        let mut simplified = false;
        for (index, line) in self.docs.text().split('\n').enumerate() {
            if index < self.doc_top {
                at += line.len() + 1;
                continue;
            }
            if index - self.doc_top >= 20 {
                break;
            }
            let y = origin_y + (index - self.doc_top) as u16 * self.doc_line_step();
            if y + self.doc_line_step() - 2 >= view.height - 54 {
                break;
            }
            let style = self.docs.style_at(at);
            let size = self.doc_size(style);
            let advance = (u16::from(size) * 3 + 4) / 5;
            let mut x = origin_x;
            let prefix = self.doc_prefix(index, style)?;
            if !prefix.text().is_empty() {
                paint::text(canvas, view, x, y, prefix.text(), 0x2d3038, size)?;
                x += advance * (prefix.text().len() as u16 + 1);
            }
            let mut start = line
                .char_indices()
                .nth(self.doc_left)
                .map_or(line.len(), |(at, _)| at);
            let mut columns = 0u16;
            let right = if self.spacious() {
                page_x + page_width - 40
            } else {
                view.width - 12
            };
            while start < line.len() && x + advance < right && columns < 80 {
                let fallback = runs >= 24;
                simplified |= fallback;
                let global = at + start;
                let selected = global >= self.docs.cursor.min(self.docs.anchor)
                    && global < self.docs.cursor.max(self.docs.anchor);
                let current = self.docs.style_at(global);
                let mut end = start;
                let max = usize::from((right - x) / advance).min(usize::from(80 - columns));
                let mut count = 0;
                for (offset, ch) in line[start..].char_indices().take(max) {
                    let pos = global + offset;
                    let selection = pos >= self.docs.cursor.min(self.docs.anchor)
                        && pos < self.docs.cursor.max(self.docs.anchor);
                    if (!fallback && self.docs.style_at(pos) != current) || selection != selected {
                        break;
                    }
                    end = start + offset + ch.len_utf8();
                    count += 1;
                }
                if end == start {
                    break;
                }
                if selected {
                    paint::rect(
                        canvas,
                        x,
                        y,
                        count * advance,
                        minik_gui::text_height(size).max(30),
                        0xb5d5ff,
                    )?;
                }
                let color = if selected {
                    0x1f1f1f
                } else {
                    match current.color {
                        1 => 0x145dbe,
                        2 => 0xaf2940,
                        3 => 0x167249,
                        _ => 0x2d3038,
                    }
                };
                paint::text(canvas, view, x, y, &line[start..end], color, size)?;
                if (current.bold || current.heading != 0) && !fallback {
                    paint::text(canvas, view, x + 1, y, &line[start..end], color, size)?;
                }
                if current.underline && !fallback {
                    paint::rect(
                        canvas,
                        x,
                        y + minik_gui::text_height(size) + 1,
                        count * advance,
                        1,
                        color,
                    )?;
                }
                if self.docs.cursor >= global && self.docs.cursor <= at + end {
                    let offset = line[start..self.docs.cursor - at].chars().count() as u16;
                    paint::rect(canvas, x + offset * advance, y, 1, 28, 0x007aff)?;
                }
                x += count * advance;
                columns += count;
                start = end;
                runs += 1;
            }
            if line.is_empty() && self.docs.cursor == at {
                paint::rect(canvas, x, y, 1, 28, 0x007aff)?;
            }
            at += line.len() + 1;
        }
        Ok(simplified)
    }
    fn draw_sheets(&self, canvas: &mut Canvas<'_>, view: View) -> Result<(), Fault> {
        use core::fmt::Write;
        let cell = self
            .sheets
            .cell(self.row, self.col)
            .expect("bounded selection");
        let mut formula_bar = Input::<160>::default();
        if self.field == Field::Address {
            write!(
                formula_bar,
                "Go to: {} (Enter selects; Escape cancels)",
                self.find.text()
            )
            .map_err(|_| Fault::Text)?;
        } else {
            write!(
                formula_bar,
                "{}{} | {}",
                char::from(b'A' + self.col as u8),
                self.row + 1,
                if self.field == Field::Cell {
                    self.edit.text()
                } else {
                    cell.input()
                }
            )
            .map_err(|_| Fault::Text)?;
        }
        paint::rect(canvas, 0, 84, view.width, 28, 0xffffff)?;
        if self.spacious() && self.field != Field::Address {
            let mut address = Input::<8>::default();
            write!(
                address,
                "{}{}",
                char::from(b'A' + self.col as u8),
                self.row + 1
            )
            .map_err(|_| Fault::Text)?;
            paint::text(canvas, view, 12, 92, address.text(), 0x3c4043, 12)?;
            paint::rect(canvas, 96, 88, 1, 20, 0xdadce0)?;
            paint::text(canvas, view, 108, 92, "fx", 0x80868b, 12)?;
            paint::text(
                canvas,
                view,
                144,
                92,
                if self.field == Field::Cell {
                    self.edit.text()
                } else {
                    cell.input()
                },
                0x3c4043,
                12,
            )?;
        } else {
            paint::text(canvas, view, 8, 92, formula_bar.text(), 0x3c4043, 12)?;
        }
        paint::rect(canvas, 0, 111, view.width, 1, 0xdadce0)?;
        let cell_width = self.cell_width();
        let columns = usize::from((view.width - 28) / cell_width)
            .min(8)
            .min(COLS - self.first_col);
        let rows = usize::from((view.height - 188) / 24)
            .min(self.sheet_rows())
            .min(ROWS - self.first_row);
        let range = self.sheet_range();
        paint::rect(
            canvas,
            0,
            112,
            28 + columns as u16 * cell_width,
            24,
            0xf1f3f4,
        )?;
        paint::rect(canvas, 0, 136, 28, rows as u16 * 24, 0xf1f3f4)?;
        paint::rect(
            canvas,
            28,
            136,
            columns as u16 * cell_width,
            rows as u16 * 24,
            0xffffff,
        )?;
        let left = range.left.max(self.first_col);
        let right = range.right.min(self.first_col + columns - 1);
        let top = range.top.max(self.first_row);
        let bottom = range.bottom.min(self.first_row + rows - 1);
        if left <= right {
            paint::rect(
                canvas,
                28 + (left - self.first_col) as u16 * cell_width,
                112,
                (right - left + 1) as u16 * cell_width,
                24,
                0xe6f4ea,
            )?;
        }
        if top <= bottom {
            paint::rect(
                canvas,
                0,
                136 + (top - self.first_row) as u16 * 24,
                28,
                (bottom - top + 1) as u16 * 24,
                0xe6f4ea,
            )?;
        }
        if left <= right && top <= bottom {
            paint::rect(
                canvas,
                28 + (left - self.first_col) as u16 * cell_width,
                136 + (top - self.first_row) as u16 * 24,
                (right - left + 1) as u16 * cell_width,
                (bottom - top + 1) as u16 * 24,
                0xe6f4ea,
            )?;
        }
        for c in 0..=columns {
            if 28 + c as u16 * cell_width >= view.width {
                continue;
            }
            paint::rect(
                canvas,
                28 + c as u16 * cell_width,
                136,
                1,
                rows as u16 * 24,
                0xdadce0,
            )?;
        }
        for r in 0..=rows {
            paint::rect(
                canvas,
                28,
                136 + r as u16 * 24,
                columns as u16 * cell_width,
                1,
                0xdadce0,
            )?;
        }
        if (self.first_row..self.first_row + rows).contains(&self.row)
            && (self.first_col..self.first_col + columns).contains(&self.col)
        {
            let x = 28 + (self.col - self.first_col) as u16 * cell_width;
            let y = 136 + (self.row - self.first_row) as u16 * 24;
            paint::rect(canvas, x, y, cell_width, 24, 0x137333)?;
            paint::rect(canvas, x + 2, y + 2, cell_width - 4, 20, 0xffffff)?;
        }
        for c in 0..columns {
            let label = [(b'A' + (self.first_col + c) as u8)];
            paint::text(
                canvas,
                view,
                28 + c as u16 * cell_width + (cell_width - 8) / 2,
                116,
                core::str::from_utf8(&label).map_err(|_| Fault::Text)?,
                if (range.left..=range.right).contains(&(self.first_col + c)) {
                    0x137333
                } else {
                    0x5f6368
                },
                12,
            )?;
        }
        for r in 0..rows {
            use core::fmt::Write;
            let mut label = crate::desktop::Text::<8>::default();
            write!(label, "{}", self.first_row + r + 1).map_err(|_| Fault::Text)?;
            paint::text(
                canvas,
                view,
                2,
                140 + r as u16 * 24,
                label.as_str(),
                if (range.top..=range.bottom).contains(&(self.first_row + r)) {
                    0x137333
                } else {
                    0x5f6368
                },
                8,
            )?;
            for c in 0..columns {
                let row = self.first_row + r;
                let col = self.first_col + c;
                let x = 28 + c as u16 * cell_width;
                let y = 136 + r as u16 * 24;
                if self.pending.is_some() && self.spacious() {
                    let (left, top) = self.confirmation_origin();
                    if x >= left && x + cell_width <= left + 480 && y >= top && y + 24 <= top + 160
                    {
                        continue;
                    }
                }
                let mut value = [0; 96];
                let display = self
                    .sheets
                    .display_into(row, col, &mut value)
                    .map_err(|_| Fault::Text)?;
                // Clip to this cell, never allow text to overlap its neighbour.
                let size = if self.spacious() { 12 } else { 8 };
                let advance = (u16::from(size) * 3 + 4) / 5;
                let end = display
                    .char_indices()
                    .nth(usize::from((cell_width - 6) / advance).min(12))
                    .map_or(display.len(), |(i, _)| i);
                let numeric = matches!(
                    self.sheets
                        .cell(row, col)
                        .map_err(|_| Fault::Geometry)?
                        .kind(),
                    CellKind::Number | CellKind::Formula
                ) && !display.starts_with('#');
                let text_x = if numeric {
                    x + cell_width - 3 - display[..end].chars().count() as u16 * advance
                } else {
                    x + 3
                };
                paint::text(
                    canvas,
                    view,
                    text_x,
                    y + 5,
                    &display[..end],
                    if display.starts_with('#') {
                        0xb3261e
                    } else {
                        0x1f1f1f
                    },
                    size,
                )?;
            }
        }
        Ok(())
    }
}
