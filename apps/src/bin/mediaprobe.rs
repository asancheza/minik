#![no_std]
#![no_main]
use minik_apps::media::{
    native::{self, Source},
    State, OWNED_PAGES,
};
use minik_user::{self as os, display::Display};
os::entry!(main);

fn run() -> Result<(), i64> {
    let mut arguments = [0; os::MAX_ARGS];
    let args = os::args(&mut arguments)?;
    let source = args.split_whitespace().nth(1).ok_or(os::INVALID)?;
    let looping = args.split_whitespace().any(|arg| arg == "--loop");
    // Private opt-in media proof, not a change to the kernel's default quota.
    os::memory::limit(2048)?;
    let mut player = native::open(if source.starts_with("https://") {
        Source::Https(source)
    } else {
        Source::TrustedFile(source)
    })
    .map_err(|error| {
        os::eprintln!("media load: {error:?}");
        os::INVALID
    })?;
    let display = Display::acquire()?;
    let mut row = [0u32; 320];
    let now = os::monotonic_ms()?;
    player.play(now).map_err(|_| os::INVALID)?;
    os::println!("media: ready pages={OWNED_PAGES} audio=unsupported");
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
            for y in 0..frame.height as usize {
                for (x, pixel) in row[..frame.width as usize].iter_mut().enumerate() {
                    let at = y * frame.stride + x * 3;
                    *pixel = (frame.rgb[at] as u32) << 16
                        | (frame.rgb[at + 1] as u32) << 8
                        | frame.rgb[at + 2] as u32;
                }
                display.span(32, 32 + y as u64, &row[..frame.width as usize])?;
            }
        }
        if player.state() == State::Ended {
            os::println!(
                "media: ended duration={} stats={:?}",
                player.duration_ms(),
                player.stats()
            );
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
