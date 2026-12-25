#![no_std]
#![no_main]
use minik_apps::media::{
    native::{self, Source},
    State, OWNED_PAGES,
};
use minik_apps::wm::glyph;
use minik_user::{self as os, display::Display};
os::entry!(main);

fn footprint() -> Result<(), i64> {
    let pid = unsafe { os::raw_syscall(os::SELF_PID, 0, 0, 0, 0) };
    if pid < 0 {
        return Err(pid);
    }
    for index in 0..256 {
        let Some(info) = os::runtime::process_info(index)? else {
            break;
        };
        if info.pid == pid as u64 {
            os::println!("media: owned_pages={} pid={pid}", info.owned_frames);
            return Ok(());
        }
    }
    Err(os::NO_PROCESS)
}

fn present(
    display: &Display,
    frame: minik_apps::media::Frame<'_>,
    centered: bool,
    row: &mut [u32; 960],
) -> Result<(), i64> {
    let scale = if centered {
        4.min(display.info.width / frame.width as u64)
            .min(display.info.height.saturating_sub(20) / frame.height as u64)
    } else {
        1
    };
    if scale == 0 || display.info.max_span == 0 {
        return Err(os::INVALID);
    }
    let width = frame.width as usize * scale as usize;
    let height = frame.height as usize * scale as usize;
    let (left, top) = if centered {
        (
            (display.info.width - width as u64) / 2,
            (display.info.height - height as u64) / 2,
        )
    } else {
        (32, 32)
    };
    if left + width as u64 > display.info.width || top + height as u64 > display.info.height {
        return Err(os::INVALID);
    }
    let chunk = row.len().min(display.info.max_span as usize);
    if centered {
        let help = b"MPEG-1 video | Space pause | R restart | Esc close | Audio unsupported";
        for y in 0..7 {
            for start in (0..width).step_by(chunk) {
                let count = chunk.min(width - start);
                for (index, pixel) in row[..count].iter_mut().enumerate() {
                    let x = start + index;
                    *pixel = if x / 6 < help.len()
                        && x % 6 < 5
                        && glyph(help[x / 6])[y] & (16 >> (x % 6)) != 0
                    {
                        0xeeeeee
                    } else {
                        0x101010
                    };
                }
                display.span(
                    left + start as u64,
                    top.saturating_sub(12) + y as u64,
                    &row[..count],
                )?;
            }
        }
    }
    for y in 0..frame.height as usize {
        for start in (0..width).step_by(chunk) {
            let count = chunk.min(width - start);
            for (x, pixel) in row[..count].iter_mut().enumerate() {
                let at = y * frame.stride + ((start + x) / scale as usize) * 3;
                *pixel = (frame.rgb[at] as u32) << 16
                    | (frame.rgb[at + 1] as u32) << 8
                    | frame.rgb[at + 2] as u32;
            }
            for repeat in 0..scale {
                display.span(
                    left + start as u64,
                    top + y as u64 * scale + repeat,
                    &row[..count],
                )?;
            }
        }
    }
    Ok(())
}

fn run() -> Result<(), i64> {
    let mut arguments = [0; os::MAX_ARGS];
    let args = os::args(&mut arguments)?;
    let source = args.split_whitespace().nth(1).ok_or(os::INVALID)?;
    let looping = args.split_whitespace().any(|arg| arg == "--loop");
    let adaptive = args.split_whitespace().any(|arg| arg == "--hls");
    let centered = args.split_whitespace().any(|arg| arg == "--scale4");
    // Private opt-in media proof, not a change to the kernel's default quota.
    os::memory::limit(2048)?;
    let mut stream = if adaptive {
        Some(native::Hls::open(source).map_err(|error| {
            os::eprintln!("media HLS open: {error:?}");
            os::INVALID
        })?)
    } else {
        None
    };
    let mut player = if let Some(stream) = &mut stream {
        stream
            .next(0)
            .map_err(|error| {
                os::eprintln!("media HLS first: {error:?}");
                os::INVALID
            })?
            .ok_or(os::INVALID)?
    } else {
        native::open(if source.starts_with("https://") {
            Source::Https(source)
        } else {
            Source::TrustedFile(source)
        })
        .map_err(|error| {
            os::eprintln!("media load: {error}");
            os::INVALID
        })?
    };
    let mut queued = if let Some(stream) = &mut stream {
        stream.next(stream.last_duration_ms()).map_err(|error| {
            os::eprintln!("media HLS prefetch: {error:?}");
            os::INVALID
        })?
    } else {
        None
    };
    let display = Display::acquire()?;
    let mut row = [0u32; 960];
    let now = os::monotonic_ms()?;
    player.play(now).map_err(|_| os::INVALID)?;
    os::println!("media: ready pages={OWNED_PAGES} audio=unsupported");
    os::println!("media: dimensions={:?}", player.dimensions());
    if centered {
        os::println!("media: centered scale<=4 Space=pause R=restart Esc=close");
    }
    footprint()?;
    let mut paused = false;
    loop {
        let now = os::monotonic_ms()?;
        if let Some(event) = display.input()? {
            if event.kind == 1 && event.key & 128 == 0 {
                match event.key {
                    1 => break,
                    57 => {
                        paused = !paused;
                        if paused {
                            player.pause(now)
                        } else {
                            player.play(now)
                        }
                        .map_err(|_| os::INVALID)?;
                        os::println!("media: paused={paused}");
                    }
                    19 => {
                        player.seek_ms(0, now).map_err(|_| os::INVALID)?;
                        os::println!("media: seek=0");
                    }
                    _ => {}
                }
            }
        }
        if player.tick(now).map_err(|error| {
            os::eprintln!("media decode: {error:?}");
            os::INVALID
        })? {
            let frame = player.frame().ok_or(os::INVALID)?;
            present(&display, frame, centered, &mut row)?;
        }
        if player.state() == State::Ended {
            os::println!(
                "media: ended duration={} position={} stats={:?}",
                player.duration_ms(),
                player.current_time_ms(),
                player.stats()
            );
            if let Some(stream) = &mut stream {
                if let Some(next) = queued.take() {
                    player = next;
                    os::println!("media: dimensions={:?}", player.dimensions());
                    player.play(os::monotonic_ms()?).map_err(|_| os::INVALID)?;
                    // Private sequential proof only. The integrated browser must use
                    // its network owner for prefetch, not block the WM paint loop.
                    queued = stream.next(stream.last_duration_ms()).map_err(|error| {
                        os::eprintln!("media HLS next: {error:?}");
                        os::INVALID
                    })?;
                    footprint()?;
                    continue;
                }
                os::println!("media: adaptive={:?}", stream.stats());
                break;
            }
            if !looping {
                break;
            }
            player.play(now).map_err(|_| os::INVALID)?;
        }
        os::thread::sleep_ms(5)?;
    }
    Ok(())
}
fn main() -> i32 {
    match run() {
        Ok(()) => 0,
        Err(error) => {
            os::eprintln!("mediaprobe: {} ({error})", os::error_message(error));
            1
        }
    }
}
