#![no_std]
#![no_main]
use minik_apps::{
    media::{Error, State},
    music::{Player, TRACKS},
};
use minik_user as os;
os::entry!(main);

fn media_error(error: Error) -> i64 {
    os::eprintln!("music playback: {error:?}");
    match error {
        Error::System(code) => code,
        _ => os::INVALID,
    }
}
struct RawMode(u64);
impl Drop for RawMode {
    fn drop(&mut self) {
        if let Err(error) = os::terminal::mode(self.0) {
            os::eprintln!("music terminal restore: {error}");
        }
    }
}
fn show(player: &Player) {
    let track = &TRACKS[player.index()];
    os::println!(
        "music: track={} {} | {} | {} | duration_ms={}",
        player.index() + 1,
        track.title,
        track.artist,
        track.license,
        player.duration_ms()
    );
}
fn run() -> Result<(), i64> {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::args(&mut buffer)?;
    os::println!("Minik Music | free instrumental collection");
    for (index, track) in TRACKS.iter().enumerate() {
        os::println!(
            "{}: {} - {} ({})",
            index + 1,
            track.title,
            track.artist,
            track.license
        );
    }
    os::println!("Credits: https://opengameart.org/content/instrumental-music3");
    if args.split_whitespace().any(|arg| arg == "--list") {
        return Ok(());
    }
    let start = args
        .split_whitespace()
        .skip(1)
        .find(|arg| !arg.starts_with("--"))
        .map(|arg| arg.parse::<usize>().map_err(|_| os::INVALID))
        .transpose()?
        .unwrap_or(1);
    if !(1..=TRACKS.len()).contains(&start) {
        return Err(os::INVALID);
    }
    // Explicit music profile; not a kernel/global quota change.
    os::memory::limit(1024)?;
    let mut player = Player::open(start - 1).map_err(media_error)?;
    let background = args.split_whitespace().any(|arg| arg == "--background");
    let _raw = if background { None } else {
        let previous_mode = os::terminal::info()?.mode;
        os::terminal::mode(os::TERMINAL_RAW)?;
        Some(RawMode(previous_mode))
    };
    player.play().map_err(media_error)?;
    show(&player);
    os::println!("Space pause/play | s stop | n next | p previous | 1/2/3 select | r repeat | m mute | +/- volume | a/d seek10s | q quit");
    let mut volume = 1000u16;
    let mut muted = false;
    let mut last_progress = 0;
    loop {
        let mut keys = [0u8; 32];
        let count = if background {
            os::thread::sleep_ms(5)?;
            0
        } else { match os::terminal::read_timeout(0, &mut keys, 5) {
            Ok(count) => count,
            Err(os::WOULD_BLOCK) => 0,
            Err(error) => return Err(error),
        }};
        for key in &keys[..count] {
            match key {
                b'q' | 3 => {
                    os::println!("music: closed");
                    return Ok(());
                }
                b' ' => {
                    if player.state() == State::Playing {
                        player.pause()
                    } else {
                        player.play()
                    }
                    .map_err(media_error)?;
                    os::println!("music: state={:?}", player.state());
                }
                b'n' => {
                    player.next().map_err(media_error)?;
                    show(&player);
                }
                b's' => {
                    player.stop().map_err(media_error)?;
                    os::println!("music: stopped");
                }
                b'p' => {
                    player.previous().map_err(media_error)?;
                    show(&player);
                }
                b'1'..=b'3' => {
                    player
                        .select(usize::from(*key - b'1'))
                        .map_err(media_error)?;
                    show(&player);
                }
                b'r' => {
                    player.set_repeat(!player.repeating());
                    os::println!("music: repeat={}", player.repeating());
                }
                b'm' => {
                    muted = !muted;
                    player.set_volume(volume, muted).map_err(media_error)?;
                    os::println!("music: muted={muted}");
                }
                b'+' | b'-' => {
                    volume = if *key == b'+' {
                        volume.saturating_add(100).min(1000)
                    } else {
                        volume.saturating_sub(100)
                    };
                    player.set_volume(volume, muted).map_err(media_error)?;
                    os::println!("music: volume={volume}");
                }
                b'a' | b'd' => {
                    let position = if *key == b'a' {
                        player.position_ms().saturating_sub(10000)
                    } else {
                        player
                            .position_ms()
                            .saturating_add(10000)
                            .min(player.duration_ms())
                    };
                    player.seek_ms(position).map_err(media_error)?;
                    os::println!("music: seek_ms={position}");
                }
                _ => {}
            }
        }
        if player.tick().map_err(media_error)? {
            show(&player);
        }
        let now = os::monotonic_ms()?;
        if now - last_progress >= 1000 {
            last_progress = now;
            let status = player.status().map_err(media_error)?;
            os::println!(
                "music: position_ms={} duration_ms={} played={} underruns={}",
                player.position_ms(),
                player.duration_ms(),
                status.played_frames,
                status.underruns
            );
        }
        if player.state() == State::Ended {
            os::println!("music: playlist ended");
            return Ok(());
        }
    }
}
fn main() -> i32 {
    match run() {
        Ok(()) => 0,
        Err(error) => {
            os::eprintln!("music: {} ({error})", os::error_message(error));
            1
        }
    }
}
