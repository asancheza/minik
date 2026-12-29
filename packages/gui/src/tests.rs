use super::*;
const VIEW: View = View {
    width: 360,
    height: 480,
    scale: 1,
    light: false,
    focused: true,
};

fn retained_frame<'a>(
    bytes: &'a mut [u8], view: View, background: u32, ops: &[Op<'_>],
) -> Frame<'a> {
    let mut canvas = Canvas::new(bytes, view, background).unwrap();
    for op in ops {
        canvas.push(*op).unwrap();
    }
    Frame::validate(canvas.finish(), view).unwrap()
}

#[test]
fn host_retained_surface_damage_distinguishes_complete_upload_from_no_upload() {
    let area = Box2 { x: 20, y: 80, w: 64, h: 48 };
    for op in [Op::Surface(area), Op::ScaledSurface {
        destination: area, width: 2, height: 2,
    }] {
        let mut bytes = [0; 256];
        let frame = retained_frame(&mut bytes, VIEW, 0, &[op]);
        assert!(frame.damage_with_surface_update(Some(&frame), false).regions().is_empty());
        assert_eq!(frame.damage_with_surface_update(Some(&frame), true).regions(), &[area]);
        assert_eq!(frame.damage(Some(&frame)).regions(), &[area]);
        assert_eq!(frame.damage_with_surface_update(None, false).regions(),
            &[Box2 { x: 0, y: 0, w: VIEW.width, h: VIEW.height }]);
    }
}

#[test]
fn retained_surface_preview_path_key_excludes_the_162864_pixel_body() {
    let view = View { width: 480, height: 439, ..VIEW };
    let body = Box2 { x: 8, y: 80, w: 464, h: 351 };
    let surface = Op::ScaledSurface { destination: body, width: 256, height: 194 };
    let path = |text| Op::Text { x: 8, y: 40, size: 12, color: 0x2469bc, text };
    let mut before = [0; 512];
    let mut after = [0; 512];
    let old = retained_frame(&mut before, view, 0x20242c, &[path("preview.pdf"), surface]);
    let new = retained_frame(&mut after, view, 0x20242c, &[path("previewx.pdf"), surface]);
    new.validate_surface(CAP_SCALED_SURFACE, Some((256, 194))).unwrap();
    let damage = new.damage_with_surface_update(Some(&old), false);
    assert_eq!(damage.regions(), &[Box2 { x: 64, y: 40, w: 40, h: 15 }]);
    assert_eq!(damage.regions().iter()
        .map(|r| u32::from(r.w)*u32::from(r.h)).sum::<u32>(), 600);
    assert!(new.damage_with_surface_update(Some(&old), true).regions().contains(&body));
}

#[test]
fn retained_surface_does_not_hide_chrome_geometry_removal_reorder_or_view_damage() {
    let body = Box2 { x: 20, y: 80, w: 64, h: 48 };
    let moved = Box2 { x: 30, y: 100, w: 80, h: 60 };
    for surface in [Op::Surface(body), Op::ScaledSurface {
        destination: body, width: 2, height: 2,
    }] {
        let text = |value| Op::Text { x: 8, y: 20, size: 8, color: 0xffffff, text: value };
        let mut old_bytes = [0; 512];
        let old = retained_frame(&mut old_bytes, VIEW, 0, &[text("file"), surface]);
        let mut new_bytes = [0; 512];
        let key = retained_frame(&mut new_bytes, VIEW, 0, &[text("filex"), surface]);
        assert_eq!(key.damage_with_surface_update(Some(&old), false).regions(),
            &[Box2 { x: 28, y: 20, w: 5, h: 10 }]);
        let changed = match surface {
            Op::Surface(_) => Op::Surface(moved),
            _ => Op::ScaledSurface { destination: moved, width: 2, height: 2 },
        };
        for ops in [
            &[text("file"), changed][..],
            &[text("file")][..],
            &[surface, text("file")][..],
            &[text("file"), Op::ScaledSurface { destination: body, width: 3, height: 2 }][..],
        ] {
            let current = retained_frame(&mut new_bytes, VIEW, 0, ops);
            let damage = current.damage_with_surface_update(Some(&old), false);
            let areas = if ops.contains(&changed) { &[body, moved][..] } else { &[body][..] };
            for area in areas {
                for (x, y) in [(area.x, area.y), (area.x+area.w-1, area.y+area.h-1)] {
                    assert!(damage.regions().iter()
                        .any(|r| r.x <= x && r.y <= y && r.x+r.w > x && r.y+r.h > y));
                }
            }
        }
        for view in [
            View { focused: false, ..VIEW }, View { width: 320, ..VIEW },
            View { height: 400, ..VIEW }, View { scale: 2, ..VIEW },
            View { light: true, ..VIEW },
        ] {
            let current = retained_frame(&mut new_bytes, view, 0, &[text("file"), surface]);
            assert_eq!(current.damage_with_surface_update(Some(&old), false).regions(),
                &[Box2 { x: 0, y: 0, w: view.width, h: view.height }]);
        }
        let current = retained_frame(&mut new_bytes, VIEW, 1, &[text("file"), surface]);
        assert_eq!(current.damage_with_surface_update(Some(&old), false).regions(),
            &[Box2 { x: 0, y: 0, w: VIEW.width, h: VIEW.height }]);
    }
}

#[test]
fn retained_damage_erases_old_text_without_invalidating_unchanged_paper() {
    let mut before = [0; 1024];
    let mut after = [0; 1024];
    let paper = Op::Rect(
        Box2 {
            x: 0,
            y: 0,
            w: 360,
            h: 480,
        },
        0xffffff,
    );
    let mut old = Canvas::new(&mut before, VIEW, 0).unwrap();
    old.push(paper).unwrap();
    old.push(Op::Text {
        x: 20,
        y: 40,
        size: 16,
        color: 0,
        text: "long text",
    })
    .unwrap();
    let old = Frame::validate(old.finish(), VIEW).unwrap();
    let mut new = Canvas::new(&mut after, VIEW, 0).unwrap();
    new.push(paper).unwrap();
    new.push(Op::Text {
        x: 20,
        y: 40,
        size: 16,
        color: 0,
        text: "x",
    })
    .unwrap();
    let new = Frame::validate(new.finish(), VIEW).unwrap();
    assert_eq!(
        new.damage(Some(&old)).regions(),
        &[Box2 {
            x: 20,
            y: 40,
            w: 90,
            h: 20
        }]
    );
    assert!(old.damage(Some(&old)).regions().is_empty());
    assert_eq!(
        new.damage(None).regions(),
        &[Box2 {
            x: 0,
            y: 0,
            w: 360,
            h: 480
        }]
    );
}

#[test]
fn retained_damage_covers_removed_operations_background_view_and_surface_pixels() {
    let mut before = [0; 256];
    let mut after = [0; 256];
    let mut old = Canvas::new(&mut before, VIEW, 0).unwrap();
    old.push(Op::Line {
        x0: 80,
        y0: 60,
        x1: 20,
        y1: 40,
        color: 1,
    })
    .unwrap();
    let old = Frame::validate(old.finish(), VIEW).unwrap();
    let new = Frame::validate(Canvas::new(&mut after, VIEW, 0).unwrap().finish(), VIEW).unwrap();
    assert_eq!(
        new.damage(Some(&old)).regions(),
        &[Box2 {
            x: 20,
            y: 40,
            w: 61,
            h: 21
        }]
    );
    let changed =
        Frame::validate(Canvas::new(&mut after, VIEW, 1).unwrap().finish(), VIEW).unwrap();
    assert_eq!(
        changed.damage(Some(&old)).regions(),
        &[Box2 {
            x: 0,
            y: 0,
            w: 360,
            h: 480
        }]
    );
    let view = View { width: 320, ..VIEW };
    let resized =
        Frame::validate(Canvas::new(&mut after, view, 0).unwrap().finish(), view).unwrap();
    assert_eq!(
        resized.damage(Some(&old)).regions(),
        &[Box2 {
            x: 0,
            y: 0,
            w: 320,
            h: 480
        }]
    );
    let mut canvas = Canvas::new(&mut after, VIEW, 0).unwrap();
    let area = Box2 {
        x: 10,
        y: 20,
        w: 32,
        h: 32,
    };
    canvas.push(Op::Surface(area)).unwrap();
    let surface = Frame::validate(canvas.finish(), VIEW).unwrap();
    assert_eq!(surface.damage(Some(&surface)).regions(), &[area]);
}

#[test]
fn bounded_damage_overflow_conservatively_covers_every_changed_operation() {
    let mut before = [0; 1024];
    let mut after = [0; 1024];
    let mut old = Canvas::new(&mut before, VIEW, 0).unwrap();
    let mut new = Canvas::new(&mut after, VIEW, 0).unwrap();
    for index in 0..12 {
        let area = Box2 {
            x: index * 24,
            y: index * 24,
            w: 8,
            h: 8,
        };
        old.push(Op::Rounded(area, 1, 2)).unwrap();
        new.push(Op::Rounded(area, 2, 2)).unwrap();
    }
    let old = Frame::validate(old.finish(), VIEW).unwrap();
    let new = Frame::validate(new.finish(), VIEW).unwrap();
    let damage = new.damage(Some(&old));
    assert!(damage.regions().len() <= 8);
    for index in 0..12 {
        let x = index * 24;
        assert!(damage
            .regions()
            .iter()
            .any(|r| r.x <= x && r.y <= x && r.x + r.w >= x + 8 && r.y + r.h >= x + 8));
    }
}

#[test]
fn text_damage_preserves_stationary_prefix_suffix_but_covers_shifted_suffixes() {
    let mut before = [0; 128];
    let mut after = [0; 128];
    let mut canvas = Canvas::new(&mut before, VIEW, 0).unwrap();
    canvas
        .push(Op::Text {
            x: 20,
            y: 40,
            size: 16,
            color: 0,
            text: "abXde",
        })
        .unwrap();
    let old = Frame::validate(canvas.finish(), VIEW).unwrap();
    for (text, width) in [("abYde", 10), ("abQXde", 40), ("abde", 30)] {
        let mut canvas = Canvas::new(&mut after, VIEW, 0).unwrap();
        canvas
            .push(Op::Text {
                x: 20,
                y: 40,
                size: 16,
                color: 0,
                text,
            })
            .unwrap();
        let new = Frame::validate(canvas.finish(), VIEW).unwrap();
        assert_eq!(
            new.damage(Some(&old)).regions(),
            &[Box2 {
                x: 40,
                y: 40,
                w: width,
                h: 20
            }]
        );
    }
}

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
fn scaled_surface_preserves_source_cap_and_validates_destination() {
    let mut b=[0;64];
    let mut canvas=Canvas::new(&mut b,VIEW,0).unwrap();
    let destination=Box2{x:8,y:20,w:340,h:280};
    let op=Op::ScaledSurface{destination,width:256,height:179};
    canvas.push(op).unwrap();
    let frame=Frame::validate(canvas.finish(),VIEW).unwrap();
    assert_eq!(frame.ops().next().unwrap().unwrap(),op);
    assert_eq!(frame.validate_surface(0,Some((256,179))),Err(Fault::Record));
    assert_eq!(frame.validate_surface(CAP_SCALED_SURFACE,Some((256,179))),Ok(true));
    assert_eq!(frame.validate_surface(CAP_SCALED_SURFACE,Some((255,179))),Err(Fault::Geometry));
    assert_eq!(frame.validate_surface(CAP_SCALED_SURFACE,None),Err(Fault::Geometry));
    assert_eq!(frame.damage(Some(&frame)).regions(),&[destination]);
    assert!(Frame::validate(&b[..18],VIEW).is_err());
    let mut bad=b;
    bad[15..17].copy_from_slice(&257u16.to_le_bytes());
    assert!(matches!(Frame::validate(&bad[..19],VIEW),Err(Fault::Geometry)));
    let mut canvas=Canvas::new(&mut b,VIEW,0).unwrap();
    assert_eq!(canvas.push(Op::ScaledSurface{destination,width:0,height:1}),Err(Fault::Geometry));
    assert_eq!(canvas.push(Op::ScaledSurface{destination,width:257,height:1}),Err(Fault::Geometry));
    assert_eq!(canvas.push(Op::Surface(destination)),Err(Fault::Geometry));
    assert_eq!(canvas.push(Op::ScaledSurface{
        destination:Box2{x:VIEW.width-1,y:0,w:2,h:1},width:1,height:1,
    }),Err(Fault::Geometry));
}

#[test]
fn mixed_surface_references_are_rejected_before_commit() {
    let mut b=[0;64];
    let mut canvas=Canvas::new(&mut b,VIEW,0).unwrap();
    canvas.push(Op::Surface(Box2{x:0,y:0,w:2,h:2})).unwrap();
    canvas.push(Op::ScaledSurface{
        destination:Box2{x:4,y:0,w:340,h:280},width:2,height:2,
    }).unwrap();
    let frame=Frame::validate(canvas.finish(),VIEW).unwrap();
    assert_eq!(frame.validate_surface(CAP_SCALED_SURFACE,Some((2,2))),Err(Fault::Length));
}

#[test]
fn scaled_surface_nearest_samples_edges_without_crossing_source() {
    let source=(256,179);
    let destination=(464,324);
    assert_eq!(surface_sample_offset(source,destination,(0,0)),Ok(0));
    assert_eq!(surface_sample_offset(source,destination,(463,323)),Ok((178*256+255)*2));
    assert_eq!(surface_sample_offset(source,destination,(232,162)),Ok((89*256+128)*2));
    for (x,y) in [(0,0),(1279,799),(640,400)] {
        assert!(surface_sample_offset((256,256),(1280,800),(x,y)).unwrap()+2<=131072);
    }
    assert_eq!(surface_sample_offset(source,(0,324),(0,0)),Err(Fault::Geometry));
    assert_eq!(surface_sample_offset((257,1),destination,(0,0)),Err(Fault::Geometry));
    assert_eq!(surface_sample_offset(source,destination,(464,0)),Err(Fault::Geometry));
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
