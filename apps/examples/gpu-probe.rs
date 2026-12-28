#![no_std]
#![no_main]
use minik_user::{self as os, display::Display, graphics::Compositor};
minik_user::entry!(main);

fn call(number: u64, address: u64) -> i64 {
    unsafe { os::raw_syscall(number, address, 0, 0, 0) }
}

fn main() -> i32 {
    let mut args = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut args), "gpu args");
    let mode = args.split_whitespace().nth(1).unwrap_or("bounds");
    if mode == "denied" {
        for number in os::GPU_INFO..=os::GPU_READBACK {
            assert_eq!(call(number, 0), os::PERMISSION);
        }
        os::println!("gpu-probe: non-root/jail denied");
        return 0;
    }
    let info = os::require(os::graphics::info(), "gpu info");
    os::println!(
        "gpu-probe: capabilities={} error={} host-physical=UNVERIFIED",
        info.capabilities,
        info.error
    );
    assert_eq!(call(os::GPU_INFO, 0), os::INVALID);
    assert_eq!(call(os::GPU_OPEN, 0), os::PERMISSION);
    if mode == "other-owner" {
        assert!(matches!(Display::acquire(), Err(os::BUSY)));
        let texture = os::GpuTexture {
            width: 1,
            height: 1,
            handle: 0,
        };
        let upload = os::GpuUpload::default();
        let frame = os::GpuFrame::default();
        let readback = os::GpuReadback::default();
        assert_eq!(
            call(os::GPU_CREATE, &texture as *const _ as u64),
            os::PERMISSION
        );
        assert_eq!(
            call(os::GPU_UPLOAD, &upload as *const _ as u64),
            os::PERMISSION
        );
        assert_eq!(
            call(os::GPU_PRESENT, &frame as *const _ as u64),
            os::PERMISSION
        );
        assert_eq!(
            call(os::GPU_READBACK, &readback as *const _ as u64),
            os::PERMISSION
        );
        assert_eq!(call(os::GPU_DESTROY, 1), os::PERMISSION);
        assert_eq!(call(os::GPU_CLOSE, 0), os::PERMISSION);
        os::println!("gpu-probe: another root process denied by lease");
        return 0;
    }
    let display = os::require(Display::acquire(), "gpu display");
    if info.capabilities & os::GPU_VIRGL == 0 {
        assert!(matches!(Compositor::open(&display), Err(os::UNAVAILABLE)));
        os::println!("gpu-probe: no VirGL; CPU fallback required");
        return 0;
    }
    if mode == "busy" {
        assert!(matches!(Compositor::open(&display), Err(os::BUSY)));
        return 0;
    }
    let compositor = os::require(
        if mode == "hidpi" {
            Compositor::open_at(&display, 2560, 1600)
        } else {
            Compositor::open(&display)
        },
        "gpu open",
    );
    if mode == "hidpi" {
        assert_eq!(compositor.dimensions(), (2560, 1600));
        os::require(compositor.present(0x123456, &[]), "HiDPI clear");
        let mut edge = [0];
        os::require(
            compositor.readback(2559, 1599, &mut edge),
            "HiDPI far corner",
        );
        assert_eq!(edge[0] & 0xffffff, 0x123456);
        os::println!("gpu-probe: actual 2560x1600 scanout far-corner pixels verified");
    }
    assert!(matches!(Compositor::open(&display), Err(os::BUSY)));
    assert!(matches!(compositor.create(0, 1), Err(os::INVALID)));
    assert!(matches!(compositor.create(u64::MAX, 2), Err(os::INVALID)));
    assert!(matches!(compositor.create(2561, 1), Err(os::INVALID)));
    assert_eq!(call(os::GPU_CREATE, 0), os::INVALID);
    assert_eq!(call(os::GPU_CREATE, 0x400000), os::INVALID);
    let red = os::require(compositor.create(64, 64), "red");
    let green = os::require(compositor.create(64, 64), "green");
    let mut upload = os::GpuUpload {
        handle: red.handle,
        count: 1,
        pixels: 0,
        ..os::GpuUpload::default()
    };
    assert_eq!(
        call(os::GPU_UPLOAD, &upload as *const _ as u64),
        os::INVALID
    );
    upload.pixels = 0xffff_8000_0000_0000;
    assert_eq!(
        call(os::GPU_UPLOAD, &upload as *const _ as u64),
        os::INVALID
    );
    upload.x = u64::MAX;
    assert_eq!(
        call(os::GPU_UPLOAD, &upload as *const _ as u64),
        os::INVALID
    );
    assert_eq!(compositor.upload(red.handle, 64, 0, &[0]), Err(os::INVALID));
    assert_eq!(compositor.upload(red.handle, 0, 64, &[0]), Err(os::INVALID));
    assert_eq!(compositor.upload(u64::MAX, 0, 0, &[0]), Err(os::INVALID));
    assert_eq!(
        compositor.upload(red.handle, 0, 0, &[0; 961]),
        Err(os::INVALID)
    );
    let mut handles = [0; 6];
    for handle in &mut handles {
        *handle = os::require(compositor.create(1, 1), "texture count").handle;
    }
    assert!(matches!(compositor.create(1, 1), Err(os::QUOTA)));
    for handle in handles {
        os::require(compositor.destroy(handle), "destroy");
    }
    assert_eq!(compositor.destroy(handles[0]), Err(os::INVALID));
    let replacement = os::require(compositor.create(1, 1), "replacement");
    assert_ne!(replacement.handle, handles[0]);
    os::require(
        compositor.destroy(replacement.handle),
        "replacement destroy",
    );
    let mut large = [0u64; 2];
    let mut large_count = 0;
    for handle in &mut large {
        match compositor.create(2560, 2560) {
            Ok(texture) => {
                *handle = texture.handle;
                large_count += 1;
            }
            Err(os::QUOTA) => break,
            Err(error) => {
                os::eprintln!("gpu-probe: large resource error={error}");
                return 1;
            }
        }
    }
    assert!(large_count != 0);
    assert!(matches!(compositor.create(2560, 2560), Err(os::QUOTA)));
    for handle in &large[..large_count] {
        os::require(compositor.destroy(*handle), "large destroy");
    }
    for y in 0..64 {
        os::require(
            compositor.upload(red.handle, 0, y, &[0xffff0000; 64]),
            "red upload",
        );
        os::require(
            compositor.upload(green.handle, 0, y, &[0x8000ff00; 64]),
            "green upload",
        );
    }
    let mut layers = [
        os::GpuLayer {
            handle: red.handle,
            source_width: 64,
            source_height: 64,
            x: 32,
            y: 32,
            width: 128,
            height: 128,
            ..os::GpuLayer::default()
        },
        os::GpuLayer {
            handle: green.handle,
            source_width: 64,
            source_height: 64,
            x: 96,
            y: 96,
            width: 64,
            height: 64,
            alpha: 1,
            ..os::GpuLayer::default()
        },
    ];
    let valid = layers[1];
    layers[1].alpha = 2;
    assert_eq!(compositor.present(255, &layers), Err(os::INVALID));
    layers[1] = valid;
    layers[1].source_x = u64::MAX;
    assert_eq!(compositor.present(255, &layers), Err(os::INVALID));
    layers[1] = valid;
    layers[1].width = u64::MAX;
    assert_eq!(compositor.present(255, &layers), Err(os::INVALID));
    layers[1] = valid;
    assert_eq!(compositor.present(0x01000000, &layers), Err(os::INVALID));
    let frame = os::GpuFrame {
        layers: 0xffff800000000000,
        count: 1,
        clear: 255,
    };
    assert_eq!(
        call(os::GPU_PRESENT, &frame as *const _ as u64),
        os::INVALID
    );
    os::require(compositor.present(255, &layers), "fenced alpha frame");
    let mut pixel = [0u32; 1];
    os::require(compositor.readback(8, 8, &mut pixel), "background readback");
    assert_eq!(pixel[0] & 0xffffff, 255);
    os::require(
        compositor.readback(48, 48, &mut pixel),
        "scaled red readback",
    );
    assert_eq!(pixel[0] & 0xffffff, 0xff0000);
    os::require(compositor.readback(110, 110, &mut pixel), "alpha readback");
    os::println!("gpu-probe: measured overlap={:08x}", pixel[0]);
    let red_value = pixel[0] >> 16 & 255;
    let green_value = pixel[0] >> 8 & 255;
    assert!(
        (126..=128).contains(&red_value)
            && (127..=129).contains(&green_value)
            && pixel[0] & 255 == 0
    );
    assert_eq!(
        compositor.readback(u64::MAX, 0, &mut pixel),
        Err(os::INVALID)
    );
    let invalid = os::GpuReadback {
        x: 0,
        y: 0,
        count: 1,
        pixels: 0x400000,
    };
    assert_eq!(
        call(os::GPU_READBACK, &invalid as *const _ as u64),
        os::INVALID
    );
    os::println!(
        "gpu-probe: real host-resource pixels blue=0000ff red=ff0000 alpha={:06x}",
        pixel[0] & 0xffffff
    );
    os::println!("gpu-probe: fenced textured alpha pixels ready");
    if mode == "fault" {
        unsafe {
            core::arch::asm!("ud2", options(noreturn));
        }
    }
    if mode == "exit" {
        os::exit(23);
    }
    if mode == "dropid" || mode == "jail" {
        if mode == "dropid" {
            os::require(os::control::set_identity(1001, 1001), "drop gpu identity");
        } else {
            os::require(os::jail_enter("/data", 1001, 1001), "jail gpu owner");
        }
        core::mem::forget(compositor);
        core::mem::forget(display);
        assert_eq!(call(os::GPU_OPEN, 0), os::PERMISSION);
        os::println!("gpu-probe: identity/jail retired");
        return 0;
    }
    if mode == "hold" {
        os::println!("gpu-probe: holding pid={}", call(os::SELF_PID, 0));
        loop {
            os::require(os::thread::sleep_ms(10), "gpu sleep");
        }
    }
    os::require(compositor.close(), "gpu close");
    assert_eq!(call(os::GPU_CLOSE, 0), os::PERMISSION);
    let next = os::require(Compositor::open(&display), "reopen gpu lease");
    assert_eq!(next.destroy(red.handle), Err(os::INVALID));
    os::require(next.close(), "reopened gpu close");
    drop(display);
    os::println!("gpu-probe: bounds/quota/copies/resources/release OK");
    0
}
