#![no_std]
#![no_main]
use minik_apps::{
    office_client::{Action, Module, State},
    office_docs::Document,
    office_sheets::Sheet,
    office_storage as storage,
    office_ui::Input,
};
use minik_gui::{client::Client, CloseDecision, Event, GuardEvent, MAX_FRAME};
use minik_user as os;
os::entry!(main);

const STORAGE_BYTES: usize = 65536;
struct Arena<T> {
    ptr: *mut T,
    pages: usize,
}
impl<T> Arena<T> {
    fn new(init: unsafe fn(*mut T)) -> os::Result<Self> {
        let pages = (core::mem::size_of::<T>() + 4095) / 4096;
        let address = os::memory::reserve(pages, os::VM_READ | os::VM_WRITE)?;
        let ptr = address as *mut T;
        unsafe {
            init(ptr);
        }
        Ok(Self { ptr, pages })
    }
    fn get(&mut self) -> &mut T {
        unsafe { &mut *self.ptr }
    }
}
impl<T> Drop for Arena<T> {
    fn drop(&mut self) {
        unsafe {
            core::ptr::drop_in_place(self.ptr);
        }
        if let Err(error) = os::memory::unmap(self.ptr as u64, self.pages) {
            os::eprintln!("office: arena unmap failed {}", error);
        }
    }
}
unsafe fn zero<const N: usize>(ptr: *mut [u8; N]) {
    core::ptr::write_bytes(ptr.cast::<u8>(), 0, N);
}
fn run() -> os::Result<()> {
    let mut docs = Arena::new(Document::init_at)?;
    let mut sheets = Arena::new(Sheet::init_at)?;
    let mut io = Arena::<[u8; STORAGE_BYTES]>::new(zero)?;
    let mut previous = Arena::<[u8; STORAGE_BYTES]>::new(zero)?;
    let mut frames = Arena::<[u8; MAX_FRAME]>::new(zero)?;
    os::eprintln!(
        "office: arenas docs={} sheets={} io={} stack=65536 quota=512",
        docs.pages,
        sheets.pages,
        io.pages + previous.pages + frames.pages
    );
    let mut state = State::new(docs.get(), sheets.get());
    let mut paths: [Input<127>; 2] = [Input::default(), Input::default()];
    let mut hashes = [None; 2];
    let mut nonce = 0u32;
    let mut client = Client::new();
    let mut enabled = false;
    let mut accepted = false;
    loop {
        let event = match client.guard_event()? {
            GuardEvent::Ping => {
                client.alive()?;
                if !enabled {
                    return Err(os::INVALID);
                }
                os::write_all(2, b"office: close guard acknowledged/alive\n")?;
                continue;
            }
            GuardEvent::CloseRequest => {
                state.close_request();
                None
            }
            GuardEvent::Paint => return Err(os::INVALID),
            GuardEvent::Event(Event::Close) => {
                if !accepted && (state.docs.dirty || state.sheets.dirty) {
                    os::eprintln!("office: unexpected terminal Close with unsaved draft");
                    return Err(os::BUSY);
                }
                return Ok(());
            }
            GuardEvent::Event(event) => {
                state.event(event).map_err(|fault| {
                    os::eprintln!("office: event rejected {:?}", fault);
                    os::INVALID
                })?;
                if !enabled {
                    if !matches!(event, Event::Configure(_)) {
                        return Err(os::INVALID);
                    }
                    client.enable_close_guard()?;
                    enabled = true;
                }
                Some(event)
            }
        };
        if let Some(action) = state.request.take() {
            state.message("Working...");
            nonce = nonce.checked_add(1).ok_or(os::TOO_LARGE)?;
            let index = usize::from(state.module == Module::Sheets);
            let result = action_run(
                &mut state,
                action,
                &mut paths[index],
                &mut hashes[index],
                io.get(),
                previous.get(),
                nonce,
            );
            if let Err(error) = result {
                os::eprintln!(
                    "office: {:?} failed {} ({})",
                    action,
                    os::error_message(error),
                    error
                );
                if state.status.text() == "Working..." {
                    use core::fmt::Write;
                    let mut message = minik_apps::desktop::Text::<96>::default();
                    write!(message, "Error: {} ({})", os::error_message(error), error)
                        .map_err(|_| os::TOO_LARGE)?;
                    state.message(message.as_str());
                }
            }
        }
        if state.exit {
            state.exit = false;
            if client.close_guard_confirmed() {
                state.close_decision = Some(CloseDecision::Accept);
            } else {
                state.message("Close guard not yet acknowledged; retry Exit");
            }
        }
        if let Some(decision) = state.close_decision.take() {
            client.close_decision(decision)?;
            let marker = match decision {
                CloseDecision::Wait => b"office: close decision Wait\n".as_slice(),
                CloseDecision::Cancel => b"office: close decision Cancel\n".as_slice(),
                CloseDecision::Accept => b"office: close decision Accept\n".as_slice(),
            };
            os::write_all(2, marker)?;
            if decision == CloseDecision::Accept {
                accepted = true;
                continue;
            }
        }
        let view = state.view().map_err(|_| os::INVALID)?;
        let payload = match state.frame(frames.get()) {
            Ok(payload) => payload,
            Err(fault) => {
                os::eprintln!("office: frame rejected {:?}", fault);
                client.error("Office: window geometry or frame capacity exceeded")?;
                return Err(os::INVALID);
            }
        };
        client.frame(payload, view)?;
        if event.is_none()
            || matches!(
                event,
                Some(Event::Configure(_) | Event::Key { .. } | Event::Pointer { buttons: 1, .. })
            )
        {
            use core::fmt::Write;
            let mut value = [0; 96];
            let display = state
                .sheets
                .display_into(state.row, state.col, &mut value)
                .map_err(|_| os::INVALID)?;
            let mut line = Input::<768>::default();
            writeln!(line, "office: module={:?} dirty={} doc_bytes={} doc_hash={:016x} bold={} row={} col={} value={} edit={} path={} status={} frame={}",
                state.module, state.dirty(), state.docs.text().len(),
                storage::fingerprint(state.docs.text().as_bytes()), state.docs.style_at(0).bold, state.row, state.col,
                display, state.edit.text(), state.path.text(), state.status.text(), payload.len()).map_err(|_| os::TOO_LARGE)?;
            os::write_all(2, line.text().as_bytes())?;
        }
    }
}
fn action_run(
    state: &mut State<'_>,
    action: Action,
    saved_path: &mut Input<127>,
    hash: &mut Option<u64>,
    io: &mut [u8],
    previous: &mut [u8],
    nonce: u32,
) -> os::Result<()> {
    if action == Action::Exit {
        state.exit = true;
        return Ok(());
    }
    if action == Action::New {
        match state.module {
            Module::Docs => state.docs.clear(),
            Module::Sheets => state.sheets.clear(),
        }
        *hash = None;
        state.reset_navigation();
        saved_path.set("").map_err(|_| os::INVALID)?;
        state.message("New document");
        return Ok(());
    }
    if !minik_apps::desktop::valid_path(state.path.text()) || state.path.text() == "/" {
        return Err(os::INVALID);
    }
    if matches!(action, Action::Open | Action::Import) {
        let n = storage::read(state.path.text(), io)?;
        if action == Action::Open {
            let loaded = match state.module {
                Module::Docs => state.docs.decode(&io[..n]).is_ok(),
                Module::Sheets => state.sheets.decode(&io[..n]).is_ok(),
            };
            if !loaded {
                state.message("Error: native file corrupt, unsupported or over limit");
                return Err(os::INVALID);
            }
            *hash = Some(storage::fingerprint(&io[..n]));
            saved_path
                .set(state.path.text())
                .map_err(|_| os::TOO_LARGE)?;
            state.message("Opened native file");
        } else {
            let loaded = match state.module {
                Module::Docs => state.docs.import_txt(&io[..n]).is_ok(),
                Module::Sheets => state.sheets.import_csv(&io[..n]).is_ok(),
            };
            if !loaded {
                state.message("Error: malformed or oversized TXT/CSV");
                return Err(os::INVALID);
            }
            *hash = None;
            saved_path.set("").map_err(|_| os::INVALID)?;
            state
                .path
                .set(match state.module {
                    Module::Docs => "/data/document.mdoc",
                    Module::Sheets => "/data/workbook.msheet",
                })
                .map_err(|_| os::TOO_LARGE)?;
            state.message("Imported text; save in the native format");
        }
        state.reset_navigation();
        return Ok(());
    }
    let n = match (state.module, action) {
        (Module::Docs, Action::Save) => state.docs.encode_into(io).map_err(|_| os::TOO_LARGE)?,
        (Module::Sheets, Action::Save) => {
            state.sheets.encode_into(io).map_err(|_| os::TOO_LARGE)?
        }
        (Module::Docs, Action::Export) => state.docs.export_txt(io).map_err(|_| os::TOO_LARGE)?,
        (Module::Sheets, Action::Export) => {
            state.sheets.export_csv(io).map_err(|_| os::TOO_LARGE)?
        }
        _ => return Err(os::INVALID),
    };
    if action == Action::Export {
        let mut path = Input::<127>::default();
        use core::fmt::Write;
        let mut target = minik_apps::desktop::Text::<127>::default();
        let original = state.path.text();
        let stem = original.rsplit_once('.').map_or(original, |(stem, _)| stem);
        write!(
            target,
            "{}.{}",
            stem,
            if state.module == Module::Docs {
                "txt"
            } else {
                "csv"
            }
        )
        .map_err(|_| os::TOO_LARGE)?;
        path.set(target.as_str()).map_err(|_| os::TOO_LARGE)?;
        let mut export_hash = None;
        if let Err(error) = storage::save(path.text(), &io[..n], &mut export_hash, previous, nonce)
        {
            if error.committed {
                state.message("Written, but durability not confirmed; draft retained");
            }
            return Err(error.code);
        }
        state.message("Exported new TXT/CSV; existing exports are not overwritten");
    } else {
        if saved_path.text() != state.path.text() {
            *hash = None;
        }
        if let Err(error) = storage::save(state.path.text(), &io[..n], hash, previous, nonce) {
            if error.committed {
                saved_path
                    .set(state.path.text())
                    .map_err(|_| os::TOO_LARGE)?;
                state.message("Written, but durability not confirmed; draft retained");
            }
            return Err(error.code);
        }
        saved_path
            .set(state.path.text())
            .map_err(|_| os::TOO_LARGE)?;
        match state.module {
            Module::Docs => state.docs.mark_saved(),
            Module::Sheets => state.sheets.mark_saved(),
        }
        state.message("Saved native file");
    }
    Ok(())
}
fn main() -> i32 {
    match run() {
        Ok(()) => 0,
        Err(error) => {
            os::eprintln!("office: {} ({})", os::error_message(error), error);
            1
        }
    }
}
