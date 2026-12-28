use super::*;
const VIEW: View = View {
    width: 360,
    height: 480,
    scale: 1,
    light: false,
    focused: true,
};

#[test]
fn complete_frame_and_exact_text_bounds() {
    let mut b = [0; 1024];
    let mut c = Canvas::new(&mut b, VIEW, 0x202127).unwrap();
    c.push(Op::Rounded(
        Box2 {
            x: 4,
            y: 4,
            w: 80,
            h: 40,
        },
        0xffffff,
        10,
    ))
    .unwrap();
    c.push(Op::Text {
        x: 8,
        y: 12,
        color: 0,
        size: 16,
        text: "AC",
    })
    .unwrap();
    c.push(Op::Line {
        x0: 0,
        y0: 479,
        x1: 359,
        y1: 0,
        color: 3,
    })
    .unwrap();
    let bytes = c.finish();
    assert_eq!(Frame::validate(bytes, VIEW).unwrap().ops().count(), 3);
    for end in 0..bytes.len() {
        assert!(Frame::validate(&bytes[..end], VIEW).is_err());
    }
    let mut c = Canvas::new(&mut b, VIEW, 0).unwrap();
    assert_eq!(
        c.push(Op::Text {
            x: 350,
            y: 0,
            color: 0,
            size: 16,
            text: "AC"
        }),
        Err(Fault::Geometry)
    );
    assert_eq!(
        c.push(Op::Text {
            x: 0,
            y: 0,
            color: 0,
            size: 16,
            text: "\n"
        }),
        Err(Fault::Text)
    );
}

#[test]
fn malformed_wire_is_rejected_before_presentation() {
    let mut b = [0; 64];
    let mut c = Canvas::new(&mut b, VIEW, 0).unwrap();
    c.push(Op::Rect(
        Box2 {
            x: 0,
            y: 0,
            w: 10,
            h: 10,
        },
        0,
    ))
    .unwrap();
    let bytes = c.finish();
    let n = bytes.len();
    b[6] = 99;
    assert!(Frame::validate(&b[..n], VIEW).is_err());
    b[6] = 1;
    b[7..9].copy_from_slice(&u16::MAX.to_le_bytes());
    assert!(matches!(
        Frame::validate(&b[..n], VIEW),
        Err(Fault::Geometry)
    ));
    b[7..9].fill(0);
    b[4..6].copy_from_slice(&0u16.to_le_bytes());
    assert!(matches!(Frame::validate(&b[..n], VIEW), Err(Fault::Length)));
    assert!(Frame::validate(&[0; MAX_FRAME + 1], VIEW).is_err());
}

#[test]
fn header_ownership_version_limits_and_event_reserved_bytes() {
    let h = Header {
        kind: FRAME,
        length: 6,
        generation: 7,
        sequence: 1,
    };
    assert_eq!(Header::decode(&h.encode()), Ok(h));
    assert_eq!(h.reply(8, 1), Err(Fault::Ownership));
    assert_eq!(h.reply(7, 2), Err(Fault::Sequence));
    let mut b = h.encode();
    b[4] = 2;
    assert_eq!(Header::decode(&b), Err(Fault::Version));
    b[4] = VERSION;
    b[6..8].copy_from_slice(&8193u16.to_le_bytes());
    assert_eq!(Header::decode(&b), Err(Fault::Length));
    for e in [
        Event::Configure(VIEW),
        Event::Pointer {
            x: 20,
            y: 30,
            buttons: 1,
        },
        Event::Key {
            scan: 30,
            bytes: [0; 8],
            length: 0,
        },
        Event::Focus(false),
        Event::Close,
    ] {
        let (kind, mut b) = e.encode().unwrap();
        assert_eq!(Event::decode(kind, &b), Ok(e));
        b[23] = 1;
        assert_eq!(Event::decode(kind, &b), Err(Fault::Record));
    }
}

#[test]
fn capacity_failure_leaves_valid_previous_records() {
    let mut b = [0; 20];
    let mut c = Canvas::new(&mut b, VIEW, 0).unwrap();
    let op = Op::Rect(
        Box2 {
            x: 0,
            y: 0,
            w: 10,
            h: 10,
        },
        0,
    );
    c.push(op).unwrap();
    assert_eq!(c.push(op), Err(Fault::Capacity));
    assert_eq!(Frame::validate(c.finish(), VIEW).unwrap().ops().count(), 1);
}

#[test]
fn genuine_tile_lengths_and_surface_geometry() {
    let mut b = [0; 256];
    let mut c = Canvas::new(&mut b, VIEW, 0).unwrap();
    let r = Box2 {
        x: 0,
        y: 0,
        w: 2,
        h: 2,
    };
    assert_eq!(c.push(Op::Tile(r, &[0; 7])), Err(Fault::Length));
    c.push(Op::Tile(r, &[0; 8])).unwrap();
    c.push(Op::Surface(Box2 {
        x: 10,
        y: 20,
        w: 256,
        h: 256,
    }))
    .unwrap();
    assert_eq!(Frame::validate(c.finish(), VIEW).unwrap().ops().count(), 2);
}

#[test]
fn surface_rows_require_exact_contiguous_complete_coverage() {
    assert_eq!(SurfaceTransfer::new(257, 256), Err(Fault::Geometry));
    let mut s = SurfaceTransfer::new(256, 16).unwrap();
    let mut b = [0; 4102];
    b[2..4].copy_from_slice(&256u16.to_le_bytes());
    b[4..6].copy_from_slice(&8u16.to_le_bytes());
    b[..2].copy_from_slice(&1u16.to_le_bytes());
    assert_eq!(s.rows(&b), Err(Fault::Geometry));
    b[..2].fill(0);
    assert_eq!(s.rows(&b[..4101]), Err(Fault::Length));
    assert_eq!(s.rows(&b[..5]), Err(Fault::Truncated));
    assert_eq!(s.rows(&b).unwrap().0, 0);
    assert!(!s.complete());
    assert_eq!(s.rows(&b), Err(Fault::Geometry));
    b[..2].copy_from_slice(&8u16.to_le_bytes());
    b[2..4].copy_from_slice(&255u16.to_le_bytes());
    assert_eq!(s.rows(&b), Err(Fault::Geometry));
    b[2..4].copy_from_slice(&256u16.to_le_bytes());
    assert_eq!(s.rows(&b).unwrap().0, 4096);
    assert!(s.complete());
    assert_eq!(s.rows(&b), Err(Fault::Geometry));
}

#[test]
fn optional_close_negotiation_preserves_terminal_legacy_close() {
    for state in [
        CloseGuard::Legacy,
        CloseGuard::Ready,
        CloseGuard::Queued,
        CloseGuard::Accepted,
    ] {
        let mut guard = state;
        assert_eq!(guard.decide(CloseDecision::Accept), Err(Fault::Sequence));
        assert_eq!(guard, state);
    }
    let mut guard = CloseGuard::Requested;
    guard.decide(CloseDecision::Wait).unwrap();
    assert_eq!(guard, CloseGuard::Waiting);
    guard.decide(CloseDecision::Cancel).unwrap();
    assert_eq!(guard, CloseGuard::Ready);
    guard = CloseGuard::Requested;
    guard.decide(CloseDecision::Accept).unwrap();
    assert_eq!(guard, CloseGuard::Accepted);
    assert_eq!(CloseDecision::decode(0), Err(Fault::Record));
    assert_eq!(CloseDecision::decode(4), Err(Fault::Record));
    for event in [
        GuardEvent::CloseRequest,
        GuardEvent::Ping,
        GuardEvent::Paint,
    ] {
        let (kind, mut bytes) = event.encode().unwrap();
        assert_eq!(GuardEvent::decode(kind, &bytes), Ok(event));
        bytes[1] = 1;
        assert_eq!(GuardEvent::decode(kind, &bytes), Err(Fault::Record));
    }
    for kind in [CAPABILITIES, CLOSE_DECISION, ALIVE, INVALIDATE] {
        let h = Header {
            kind,
            length: 1,
            generation: 1,
            sequence: 1,
        };
        assert_eq!(Header::decode(&h.encode()), Ok(h));
        assert_eq!(h.reply(1, 2), Err(Fault::Sequence));
        assert_eq!(
            Header::decode(&Header { length: 2, ..h }.encode()),
            Err(Fault::Length)
        );
    }
}
