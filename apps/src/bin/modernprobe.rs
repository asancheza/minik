#![no_std]
#![no_main]
use minik_apps::{
    media::{Error, State},
    media_modern::{native::Player, Decoder, Event, INPUT_LIMIT},
};
use minik_user::{self as os, display::Display};
os::entry!(main);

struct Input(u64);
impl Drop for Input {
    fn drop(&mut self) {
        if let Err(error) = os::memory::unmap(self.0, INPUT_LIMIT / 4096) {
            os::eprintln!("modern input unmap: {error}");
        }
    }
}
fn load(path: &str) -> Result<Decoder, Error> {
    let input = Input(
        os::memory::reserve(INPUT_LIMIT / 4096, os::VM_READ | os::VM_WRITE)
            .map_err(Error::System)?,
    );
    let bytes = unsafe { core::slice::from_raw_parts_mut(input.0 as *mut u8, INPUT_LIMIT) };
    let fd = os::open(path, os::OPEN_READ).map_err(Error::System)?;
    let result = (|| {
        let mut length = 0;
        loop {
            if length == bytes.len() {
                let mut extra = [0];
                if os::read(fd, &mut extra).map_err(Error::System)? != 0 {
                    return Err(Error::Limit);
                }
                return Decoder::open_bytes(&bytes[..length]);
            }
            let count = os::read(fd, &mut bytes[length..]).map_err(Error::System)?;
            if count == 0 {
                return Decoder::open_bytes(&bytes[..length]);
            }
            length += count;
        }
    })();
    let closed = os::close(fd).map_err(Error::System);
    let player = result?;
    closed?;
    Ok(player)
}
fn save_reference(mut decoder: Decoder) -> Result<(), Error> {
    let pcm = os::open(
        "/data/modern-decoded.pcm",
        os::OPEN_WRITE | os::OPEN_CREATE | os::OPEN_TRUNCATE,
    )
    .map_err(Error::System)?;
    let rgb = match os::open(
        "/data/modern-decoded.rgb",
        os::OPEN_WRITE | os::OPEN_CREATE | os::OPEN_TRUNCATE,
    ) {
        Ok(fd) => fd,
        Err(error) => {
            os::close(pcm).map_err(Error::System)?;
            return Err(Error::System(error));
        }
    };
    let result = (|| {
        let mut frame = 0;
        loop {
            match decoder.next_event()? {
                Event::Video { .. } => {
                    if matches!(frame, 0 | 30 | 59) {
                        os::write_all(rgb, decoder.frame().ok_or(Error::Decode)?.rgb)
                            .map_err(Error::System)?;
                    }
                    frame += 1;
                }
                Event::Audio { .. } => {
                    let samples = decoder.pcm();
                    let bytes = unsafe {
                        core::slice::from_raw_parts(
                            samples.as_ptr().cast::<u8>(),
                            samples.len() * 2,
                        )
                    };
                    os::write_all(pcm, bytes).map_err(Error::System)?;
                }
                Event::End => break,
            }
        }
        os::println!("modern: native reference decoded info={:?}", decoder.info());
        Ok(())
    })();
    let closed_pcm = os::close(pcm).map_err(Error::System);
    let closed_rgb = os::close(rgb).map_err(Error::System);
    result?;
    closed_pcm?;
    closed_rgb?;
    Ok(())
}
fn memory(label: &str) -> Result<(), Error> {
    let pid = unsafe { os::raw_syscall(os::SELF_PID, 0, 0, 0, 0) };
    for index in 0..256 {
        let Some(info) = os::runtime::process_info(index).map_err(Error::System)? else {
            break;
        };
        if info.pid == pid as u64 {
            os::println!(
                "modern: memory phase={label} owned_pages={}",
                info.owned_frames
            );
            return Ok(());
        }
    }
    Err(Error::System(os::NO_PROCESS))
}
fn present(display: &Display, frame: minik_apps::media::Frame<'_>) -> Result<(), Error> {
    let mut row = [0u32; 320];
    let scale = 2;
    for y in 0..frame.height as usize {
        for (x, pixel) in row[..frame.width as usize].iter_mut().enumerate() {
            let p = y * frame.stride + x * 3;
            *pixel = (u32::from(frame.rgb[p]) << 16)
                | (u32::from(frame.rgb[p + 1]) << 8)
                | u32::from(frame.rgb[p + 2]);
        }
        for repeat in 0..scale {
            // Repeat individual pixels without retaining a full display-sized framebuffer.
            for start in (0..frame.width as usize).step_by(160) {
                let count = (frame.width as usize - start).min(160);
                let mut scaled = [0; 320];
                for x in 0..count {
                    scaled[x * 2] = row[start + x];
                    scaled[x * 2 + 1] = row[start + x];
                }
                display
                    .span(
                        32 + (start * scale) as u64,
                        32 + (y * scale + repeat) as u64,
                        &scaled[..count * 2],
                    )
                    .map_err(Error::System)?;
            }
        }
    }
    Ok(())
}
fn run() -> Result<(), Error> {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::args(&mut buffer).map_err(Error::System)?;
    let path = args.split_whitespace().nth(1).ok_or(Error::Format)?;
    let cancel = args.split_whitespace().any(|arg| arg == "--cancel");
    let tail_selftest = args.split_whitespace().any(|arg| arg == "--tail-selftest");
    let selftest = tail_selftest || args.split_whitespace().any(|arg| arg == "--selftest");
    let headless = args.split_whitespace().any(|arg| arg == "--headless");
    if !args
        .split_whitespace()
        .any(|arg| arg == "--default-profile")
    {
        os::memory::limit(2048).map_err(Error::System)?;
    }
    memory("before")?;
    let decoder = load(path)?;
    if args.split_whitespace().any(|arg| arg == "--decode") {
        save_reference(decoder)?;
        memory("closed")?;
        return Ok(());
    }
    let mut player = Player::from_decoder(decoder)?;
    player.enable_audio()?;
    let display = if headless {
        None
    } else {
        Some(Display::acquire().map_err(Error::System)?)
    };
    player.play(os::monotonic_ms().map_err(Error::System)?)?;
    os::println!(
        "modern: ready WebM/VP9-profile0/Opus stereo48k info={:?}",
        player.info()
    );
    memory("loaded")?;
    let mut tested = false;
    let mut paused = false;
    let mut maximum_paint_ms = 0;
    let start = os::monotonic_ms().map_err(Error::System)?;
    loop {
        let now = os::monotonic_ms().map_err(Error::System)?;
        if now - start > 30000 {
            return Err(Error::Clock);
        }
        if let Some(display) = display.as_ref() {
            if let Some(event) = display.input().map_err(Error::System)? {
                if event.kind == 1 && event.key & 128 == 0 {
                    if event.key == 1 {
                        player.cancel();
                        os::println!("modern: key cancel");
                        break;
                    }
                    if event.key == 57 {
                        paused = !paused;
                        if paused {
                            player.pause(now)?;
                            let before = player.status()?.played_frames;
                            os::thread::sleep_ms(250).map_err(Error::System)?;
                            if player.status()?.played_frames != before {
                                return Err(Error::Clock);
                            }
                            os::println!("modern: keyboard pause stable frames={before}");
                        } else {
                            player.play(now)?;
                        }
                        os::println!("modern: paused={paused} position={}", player.position_ms());
                    }
                }
            }
        }
        if selftest && !tested && player.position_ms() >= if tail_selftest { 3000 } else { 1000 } {
            player.pause(now)?;
            let before = player.status()?.played_frames;
            let position = player.position_ms();
            os::thread::sleep_ms(250).map_err(Error::System)?;
            let after = player.status()?.played_frames;
            player.tick(os::monotonic_ms().map_err(Error::System)?)?;
            if before != after || position != player.position_ms() {
                return Err(Error::Clock);
            }
            os::println!("modern: pause stable frames={before}");
            player.play(os::monotonic_ms().map_err(Error::System)?)?;
            os::println!("modern: resumed");
            tested = true;
        }
        let changed = player.tick(os::monotonic_ms().map_err(Error::System)?)?;
        if changed {
            if let Some(display) = display.as_ref() {
                let paint = os::monotonic_ms().map_err(Error::System)?;
                present(display, player.frame().ok_or(Error::Decode)?)?;
                maximum_paint_ms =
                    maximum_paint_ms.max(os::monotonic_ms().map_err(Error::System)? - paint);
            }
        }
        if cancel && player.position_ms() >= 1000 {
            os::println!("modern: cancel status={:?}", player.status()?);
            player.cancel();
            if player.frame().is_some() || player.enable_audio().is_ok() || player.play(now).is_ok()
            {
                return Err(Error::Decode);
            }
            os::println!("modern: cancelled frame and controls retired");
            break;
        }
        if player.state() == State::Ended {
            if player.play(now).is_ok()
                || player.pause(now).is_ok()
                || player.enable_audio().is_ok()
            {
                return Err(Error::Decode);
            }
            os::println!(
                "modern: ended status={:?} selected={} dropped={} decode_max_ms={} paint_max_ms={} info={:?}",
                player.status()?,
                player.selection_stats().selected,
                player.selection_stats().dropped,
                player.maximum_decode_ms(),
                maximum_paint_ms,
                player.info()
            );
            break;
        }
        os::thread::sleep_ms(2).map_err(Error::System)?;
    }
    memory("played")?;
    drop(display);
    drop(player);
    memory("closed")?;
    let lease = os::audio::Output::open().map_err(Error::System)?;
    os::println!(
        "modern: fresh lease after close status={:?}",
        lease.status().map_err(Error::System)?
    );
    drop(lease);
    Ok(())
}
fn main() -> i32 {
    match run() {
        Ok(()) => 0,
        Err(error) => {
            os::eprintln!("modernprobe: {error:?}");
            1
        }
    }
}
