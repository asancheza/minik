#![no_std]
#![no_main]
use minik_apps::{messages_native::Owned, messages_view::Action};
use minik_gui::{client::Client, Event, MAX_FRAME};
use minik_user as os;
use minik_apps::messages_log;
os::entry!(main);
fn run() -> os::Result<()> {
    let mut owned = Owned::new()?;
    let app = owned.app(); app.load();
    let args = os::argv()?;
    if args.iter().nth(1) == Some("--storage-probe") { return app.storage_probe(); }
    app.listen()?;
    if args.iter().nth(1) == Some("--probe") {
        // Synthetic guest-to-guest transport harness, never used by the native UI.
        let local = args.iter().nth(2).ok_or(os::INVALID)?;
        let peer = args.iter().nth(3).ok_or(os::INVALID)?;
        if app.model.count == 0 && !app.blocked {
            app.ui.input.set(local).map_err(|_| os::INVALID)?;
            app.action(Action::Local)?;
            app.ui.input.set(peer).map_err(|_| os::INVALID)?;
            app.action(Action::Peer)?;
        }
        if let Some(text) = args.iter().nth(4) {
            app.model.draft.set(text).map_err(|_| os::TOO_LARGE)?;
            app.action(Action::Send)?;
        }
        messages_log!("messages: probe listening node={} port={}", app.model.node, app.model.port);
        let start = os::monotonic_ms()?;
        while os::monotonic_ms()?.saturating_sub(start) < 30000 {
            if let Err(e) = app.pump() { app.status("Probe pump failed; see error code"); messages_log!("messages: pump {}", e); }
            os::yield_now();
        }
        messages_log!("messages: probe complete records={}", app.model.used);
        return Ok(());
    }
    let mut client = Client::new();
    let mut bytes = [0; MAX_FRAME];
    #[cfg(feature = "messages-async")]
    let mut negotiated = false;
    #[cfg(feature = "messages-async")]
    let mut closing = false;
    loop {
        let mut poll = [os::PollFd { fd: 0, events: os::POLL_READ, revents: 0 }];
        os::pty::poll(&mut poll, 10)?;
        if poll[0].revents & os::POLL_READ != 0 {
            #[cfg(not(feature = "messages-async"))]
            let event = client.event()?;
            #[cfg(feature = "messages-async")]
            let event = match client.guard_event()? {
                minik_gui::GuardEvent::Event(event) => {
                    if !negotiated && matches!(event, Event::Configure(_)) {
                        client.enable_capabilities(minik_gui::CAP_ASYNC_PAINT | minik_gui::CAP_CLOSE_GUARD)?;
                        negotiated = true;
                    }
                    Some(event)
                }
                minik_gui::GuardEvent::Ping => {
                    client.alive()?;
                    continue;
                }
                minik_gui::GuardEvent::Paint => None,
                minik_gui::GuardEvent::CloseRequest => {
                    if app.action(Action::Save).is_ok() && !app.durability_unknown() {
                        client.close_decision(minik_gui::CloseDecision::Accept)?;
                        closing = true;
                        app.changed = false;
                        continue;
                    }
                    app.status("Close cancelled: save/flush failed");
                    client.close_decision(minik_gui::CloseDecision::Cancel)?;
                    None
                }
            };
            #[cfg(not(feature = "messages-async"))]
            let event = Some(event);
            if matches!(event, Some(Event::Close)) { return Ok(()); }
            if let Some(event) = event { match app.ui.event(event, &mut app.model) {
                Ok(action) => if let Err(e) = app.action(action) {
                    messages_log!("messages: action {}", e);
                    if !app.durability_unknown() { app.error("Action failed; retained", e); }
                },
                Err(f) => { messages_log!("messages: event {:?}", f); app.status("Invalid input or capacity limit"); }
            } }
            let frame = app.ui.render(&app.model, &mut bytes).map_err(|_| os::INVALID)?;
            client.frame(frame, app.ui.view)?;
            if matches!(event, Some(Event::Key { length: 1..=8, .. })) {
                messages_log!("messages: editor update draft={} settings={}",
                    app.model.draft.len, app.ui.input.len);
            }
            app.changed = false;
        } else if poll[0].revents & (os::POLL_HUP | os::POLL_INVALID) != 0 {
            return Err(os::BROKEN_PIPE);
        }
        #[cfg(feature = "messages-async")]
        if closing { continue; }
        if let Err(e) = app.pump() { messages_log!("messages: pump {}", e); }
        #[cfg(feature = "messages-async")]
        if app.changed && client.capabilities_confirmed() { client.invalidate()?; }
        // Without the optional prerequisite, paint only on normal input credits.
    }
}
fn main() -> i32 {
    match run() {
        Ok(()) => 0,
        Err(e) => { messages_log!("messages: {} ({})", os::error_message(e), e); 1 }
    }
}
