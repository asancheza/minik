#![no_std]
#![no_main]
use core::fmt::Write;
use minik_gui::{self as gui, Box2, Canvas, Event, Op};
use minik_user as os;
os::entry!(main);

fn run() -> os::Result<()> {
    let mut args = [0; os::MAX_ARGS];
    let args = os::args(&mut args)?;
    let mut client = gui::client::Client::new();
    let mut view = gui::View {
        width: 360,
        height: 480,
        scale: 1,
        light: false,
        focused: true,
    };
    let mut value = 0u32;
    let mut previous = 0;
    let mut confirmation = false;
    let mut registered = false;
    let mut event_sequence = 0u32;
    let listener = if args.contains("--async") {
        let socket = os::Socket::new(os::TCP)?;
        socket.bind(os::SocketAddress::new([0; 4], 3344))?;
        socket.listen(1)?;
        Some(socket)
    } else {
        None
    };
    let mut peer: Option<os::Socket> = None;
    let mut frame = [0; gui::MAX_FRAME];
    let mut pixels = [0; 4096];
    let mut scratch = [0; 4102];
    loop {
        if registered && listener.is_some() {
            loop {
                if peer.is_none() {
                    match listener.as_ref().ok_or(os::INVALID)?.try_accept() {
                        Ok((socket, _)) => peer = Some(socket),
                        Err(os::WOULD_BLOCK) => (),
                        Err(e) => return Err(e),
                    }
                }
                if let Some(socket) = &peer {
                    let mut bytes = [0; 64];
                    match socket.recv(&mut bytes, 0) {
                        Ok(0) => peer = None,
                        Ok(n) => {
                            for byte in &bytes[..n] {
                                if !byte.is_ascii_digit() {
                                    return Err(os::INVALID);
                                }
                                value =
                                    value.wrapping_mul(10).wrapping_add(u32::from(*byte - b'0'));
                            }
                            client.invalidate()?;
                            os::eprintln!("gui-probe: TCP model={}", value);
                        }
                        Err(os::WOULD_BLOCK | os::TIMED_OUT) => (),
                        Err(e) => return Err(e),
                    }
                }
                let mut fd = [os::PollFd {
                    fd: 0,
                    events: os::POLL_READ,
                    revents: 0,
                }];
                if os::pty::poll(&mut fd, 10)? != 0 {
                    break;
                }
            }
        }
        let event = client.guard_event()?;
        event_sequence = event_sequence.checked_add(1).ok_or(os::TOO_LARGE)?;
        match event {
            gui::GuardEvent::Event(Event::Configure(v)) => {
                if (args.contains("--close-guard") || cfg!(feature = "probe-default-guard"))
                    && !registered
                {
                    client.enable_capabilities(
                        if listener.is_some() || args.contains("--post-accept") {
                            3
                        } else {
                            1
                        },
                    )?;
                    registered = true;
                    if args.contains("--close-bad") {
                        client.close_decision(gui::CloseDecision::Accept)?;
                    }
                }
                view = v;
            }
            gui::GuardEvent::Event(Event::Focus(v)) => view.focused = v,
            gui::GuardEvent::Event(Event::Pointer { x, y, buttons }) => {
                if buttons & 1 != 0 && previous & 1 == 0 && x < 220 && (80..140).contains(&y) {
                    value = value.wrapping_add(1);
                }
                previous = buttons;
            }
            gui::GuardEvent::Event(Event::Key {
                scan,
                bytes,
                length,
            }) if scan & 128 == 0 => {
                if registered && length != 0 && bytes[0] == b'q' {
                    client.close_decision(gui::CloseDecision::Accept)?;
                    continue;
                }
                if confirmation && length != 0 && matches!(bytes[0], b'c' | b'a') {
                    let decision = if bytes[0] == b'c' {
                        gui::CloseDecision::Cancel
                    } else {
                        gui::CloseDecision::Accept
                    };
                    client.close_decision(decision)?;
                    confirmation = false;
                    if decision == gui::CloseDecision::Accept {
                        if client.invalidate() != Err(os::INVALID)
                            || client.close_decision(gui::CloseDecision::Accept) != Err(os::INVALID)
                        {
                            return Err(os::INVALID);
                        }
                        os::eprintln!("gui-probe: terminal writes rejected");
                        if args.contains("--post-accept") {
                            let h = gui::Header {
                                kind: gui::INVALIDATE,
                                length: 1,
                                generation: 1,
                                sequence: event_sequence,
                            };
                            os::write_all(1, &h.encode())?;
                            os::write_all(1, &[1])?;
                        }
                        continue;
                    }
                }
                if length != 0 && bytes[0].is_ascii_digit() {
                    value = value
                        .wrapping_mul(10)
                        .wrapping_add(u32::from(bytes[0] - b'0'));
                } else if length != 0 && bytes[0] == b'r' {
                    value = 0;
                }
            }
            gui::GuardEvent::Event(Event::Close) => return Ok(()),
            gui::GuardEvent::CloseRequest => {
                if args.contains("--close-fault") {
                    unsafe {
                        core::ptr::read_volatile(0x4000_0000 as *const u64);
                    }
                }
                if args.contains("--close-hang") {
                    os::thread::sleep_ms(5000)?;
                }
                client.close_decision(gui::CloseDecision::Wait)?;
                confirmation = true;
            }
            gui::GuardEvent::Ping => {
                if args.contains("--ping-hang") && confirmation {
                    os::thread::sleep_ms(5000)?;
                }
                client.alive()?;
                continue;
            }
            gui::GuardEvent::Paint => (),
            _ => (),
        }
        os::eprintln!(
            "gui-probe: model={} focused={} view={}x{}",
            value,
            view.focused,
            view.width,
            view.height
        );
        if args.contains("--oversized") {
            let h = gui::Header {
                kind: gui::FRAME,
                length: 8193,
                generation: 1,
                sequence: 1,
            };
            os::write_all(1, &h.encode())?;
            os::thread::sleep_ms(5000)?;
            return Ok(());
        }
        if args.contains("--truncated") {
            os::write_all(1, b"MGUI\x01\x10")?;
            return Ok(());
        }
        if args.contains("--fault") {
            unsafe {
                core::ptr::read_volatile(0x4000_0000 as *const u64);
            }
        }
        if args.contains("--malformed") {
            let h = gui::Header {
                kind: gui::FRAME,
                length: 7,
                generation: 1,
                sequence: 1,
            };
            os::write_all(1, &h.encode())?;
            os::write_all(1, &[0; 7])?;
            os::thread::sleep_ms(5000)?;
            return Ok(());
        }
        if args.contains("--stale") || args.contains("--version") {
            let h = gui::Header {
                kind: gui::FRAME,
                length: 6,
                generation: 42,
                sequence: 1,
            };
            let mut bytes = h.encode();
            if args.contains("--version") {
                bytes[4] = 2;
            }
            os::write_all(1, &bytes)?;
            os::thread::sleep_ms(5000)?;
            return Ok(());
        }
        if args.contains("--surface") {
            client.surface_begin(256, 256)?;
            for y in (0..256u16).step_by(8) {
                for (i, pixel) in pixels.chunks_exact_mut(2).enumerate() {
                    let x = i % 256;
                    let row = usize::from(y) + i / 256;
                    let color =
                        (((x + value as usize) % 32) as u16) << 11 | ((row % 64) as u16) << 5 | 15;
                    pixel.copy_from_slice(&color.to_le_bytes());
                }
                client.surface_rows(y, 256, 8, &pixels, &mut scratch)?;
            }
        }
        let mut c = Canvas::new(
            &mut frame,
            view,
            if confirmation {
                0x703030
            } else if view.light {
                0xf3f5f9
            } else {
                0x202127
            },
        )
        .map_err(|_| os::INVALID)?;
        let mut text = os::buffer::Buffer::<64>::default();
        write!(text, "Independent process value {}", value).map_err(|_| os::TOO_LARGE)?;
        c.push(Op::Text {
            x: 12,
            y: 12,
            color: 0x8793ae,
            size: 12,
            text: "Native GUI protocol probe",
        })
        .map_err(|_| os::INVALID)?;
        if confirmation {
            c.push(Op::Text {
                x: 12,
                y: 220,
                color: 0xffffff,
                size: 12,
                text: "Unsaved: C cancel / A discard",
            })
            .map_err(|_| os::INVALID)?;
        }
        c.push(Op::Text {
            x: 12,
            y: 40,
            color: 0x52c783,
            size: 12,
            text: text.text(),
        })
        .map_err(|_| os::INVALID)?;
        c.push(Op::Rounded(
            Box2 {
                x: 12,
                y: 80,
                w: 208,
                h: 60,
            },
            0x3b536d,
            10,
        ))
        .map_err(|_| os::INVALID)?;
        c.push(Op::Text {
            x: 28,
            y: 100,
            color: 0xffffff,
            size: 16,
            text: "Click increments",
        })
        .map_err(|_| os::INVALID)?;
        c.push(Op::Text {
            x: 12,
            y: 164,
            color: 0x8793ae,
            size: 8,
            text: "Digits append / R resets / F6 focus",
        })
        .map_err(|_| os::INVALID)?;
        if args.contains("--surface") {
            c.push(Op::Surface(Box2 {
                x: 12,
                y: 200,
                w: 256,
                h: 256,
            }))
            .map_err(|_| os::INVALID)?;
        }
        client.frame(c.finish(), view)?;
    }
}
fn main() -> i32 {
    match run() {
        Ok(()) => 0,
        Err(e) => {
            os::eprintln!("gui-probe: {} ({})", os::error_message(e), e);
            1
        }
    }
}
