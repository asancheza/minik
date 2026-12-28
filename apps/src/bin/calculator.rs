#![no_std]
#![no_main]
use core::fmt::Write;
use minik_apps::calculator_client::State;
use minik_apps::desktop::Text;
use minik_gui::{client::Client, Event, MAX_FRAME};
use minik_user as os;
os::entry!(main);

fn run() -> os::Result<()> {
    let mut client = Client::new();
    let mut state = State::default();
    let mut bytes = [0; MAX_FRAME];
    let mut sequence = 0u32;
    loop {
        let event = client.event()?;
        sequence = sequence.checked_add(1).ok_or(os::TOO_LARGE)?;
        match state.event(event) {
            Ok(false) => return Ok(()),
            Ok(true) => (),
            Err(fault) => {
                os::eprintln!("calculator-client: event rejected: {:?}", fault);
                client.error("Calculator: invalid event or unsupported window geometry")?;
                return Err(os::INVALID);
            }
        }
        let payload = match state.frame(&mut bytes) {
            Ok(payload) => payload,
            Err(fault) => {
                os::eprintln!("calculator-client: frame rejected: {:?}", fault);
                client.error("Calculator: frame geometry or capacity limit exceeded")?;
                return Err(os::INVALID);
            }
        };
        client.frame(payload, state.view().map_err(|_| os::INVALID)?)?;
        if matches!(
            event,
            Event::Configure(_) | Event::Key { .. } | Event::Pointer { buttons: 1, .. }
        ) {
            let model = &state.frontend.model;
            let mut line = Text::<160>::default();
            write!(
                line,
                "calculator-client: display={} error={:?} frame_bytes={} sequence={}",
                model.display().as_str(),
                model.error,
                payload.len(),
                sequence
            )
            .map_err(|_| os::TOO_LARGE)?;
            os::eprintln!("{}", line.as_str());
        }
    }
}
fn main() -> i32 {
    match run() {
        Ok(()) => 0,
        Err(error) => {
            os::eprintln!(
                "calculator-client: {} ({})",
                os::error_message(error),
                error
            );
            1
        }
    }
}
