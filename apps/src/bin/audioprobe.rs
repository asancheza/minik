#![no_std]
#![no_main]
use minik_apps::media::audio::{Decoder, Playback};
use minik_user::{self as os, audio::Output};
os::entry!(main);

struct Input(u64);
impl Drop for Input {
    fn drop(&mut self) {
        if let Err(error) = os::memory::unmap(self.0, 64) {
            os::eprintln!("audio input unmap: {error}");
        }
    }
}
fn require(condition: bool, label: &str) -> Result<(), i64> {
    if condition {
        Ok(())
    } else {
        os::eprintln!("audio assertion: {label}");
        Err(os::INVALID)
    }
}
fn av_actions(path: &str) -> Result<(), i64> {
    use minik_apps::media::{State, native};
    let mut player = native::open(native::Source::TrustedFile(path)).map_err(|error| {
        os::eprintln!("audio AV load: {error}");
        os::INVALID
    })?;
    require(player.audio_supported(), "AV output attached")?;
    let now = os::monotonic_ms()?;
    player.play(now).map_err(|_| os::INVALID)?;
    os::thread::sleep_ms(100)?;
    player.pause(os::monotonic_ms()?).map_err(|_| os::INVALID)?;
    let before = player
        .audio_status()
        .map_err(|_| os::INVALID)?
        .played_frames;
    os::thread::sleep_ms(100)?;
    require(
        player
            .audio_status()
            .map_err(|_| os::INVALID)?
            .played_frames
            == before,
        "AV paused hardware clock",
    )?;
    player
        .seek_ms(1250, os::monotonic_ms()?)
        .map_err(|_| os::INVALID)?;
    require(player.current_time_ms() == 1280, "AV seek quantized frame")?;
    require(
        player
            .audio_status()
            .map_err(|_| os::INVALID)?
            .played_frames
            == 0,
        "AV seek resets PCM",
    )?;
    player.play(os::monotonic_ms()?).map_err(|_| os::INVALID)?;
    let start = os::monotonic_ms()?;
    while player.state() != State::Ended {
        let now = os::monotonic_ms()?;
        require(now - start < 5000, "AV bounded completion")?;
        player.tick(now).map_err(|error| {
            os::eprintln!("audio AV tick: {error:?}");
            os::INVALID
        })?;
        os::thread::sleep_ms(5)?;
    }
    require(
        player.current_time_ms() == player.duration_ms(),
        "AV exact end",
    )?;
    player
        .seek_ms(player.duration_ms(), os::monotonic_ms()?)
        .map_err(|_| os::INVALID)?;
    require(player.state() == State::Ended, "AV endpoint seek")?;
    player.play(os::monotonic_ms()?).map_err(|_| os::INVALID)?;
    require(player.state() == State::Playing, "AV restart")?;
    os::println!("audio: AV pause/seek/end/restart passed {path}");
    Ok(())
}
fn run() -> Result<(), i64> {
    let mut arguments = [0; os::MAX_ARGS];
    let args = os::args(&mut arguments)?;
    os::memory::limit(2048)?;
    if args.split_whitespace().any(|arg| arg == "--av-actions") {
        return av_actions(args.split_whitespace().nth(1).ok_or(os::INVALID)?);
    }
    if args.split_whitespace().any(|arg| arg == "--absent") {
        require(
            matches!(Output::open(), Err(os::UNAVAILABLE)),
            "missing audio device explicit",
        )?;
        os::println!("audio: missing device explicitly unavailable");
        return Ok(());
    }
    if args.split_whitespace().any(|arg| arg == "--denied") {
        require(
            unsafe { os::raw_syscall(os::SET_IDENTITY, 1000, 1000, 0, 0) } == 0,
            "test unprivileged identity",
        )?;
        require(
            matches!(Output::open(), Err(os::PERMISSION)),
            "unprivileged audio denied",
        )?;
        os::println!("audio: unprivileged permission checks passed");
        return Ok(());
    }
    if args.split_whitespace().any(|arg| arg == "--underrun") {
        let output = Output::open()?;
        let samples = [0i16; os::AUDIO_MAX_SAMPLES];
        output.write(&samples)?;
        output.control(os::AUDIO_PLAY, 0)?;
        os::thread::sleep_ms(100)?;
        let status = output.status()?;
        require(
            status.played_frames == 1024 && status.queued_frames == 0 && status.underruns == 1,
            "real DMA starvation counted",
        )?;
        output.write(&samples)?;
        os::thread::sleep_ms(100)?;
        let status = output.status()?;
        require(
            status.played_frames == 2048 && status.underruns == 2,
            "starved DMA resumed",
        )?;
        os::println!("audio: hardware underrun/recovery status={status:?}");
        return Ok(());
    }
    if args.split_whitespace().any(|arg| arg == "--foreign") {
        require(matches!(Output::open(), Err(os::BUSY)), "foreign open busy")?;
        require(
            unsafe { os::raw_syscall(os::AUDIO_STATUS, 0, 0, 0, 0) } == os::PERMISSION,
            "foreign status permission",
        )?;
        os::println!("audio: foreign ownership checks passed");
        return Ok(());
    }
    if args.split_whitespace().any(|arg| arg == "--lease") {
        let output = Output::open()?;
        os::println!("audio: lease ready");
        os::thread::sleep_ms(2000)?;
        drop(output);
        return Ok(());
    }
    let path = args.split_whitespace().nth(1).ok_or(os::INVALID)?;
    if !path.starts_with('/') || path.len() >= os::MAX_PATH {
        return Err(os::INVALID);
    }
    let input = Input(os::memory::reserve(64, os::VM_READ | os::VM_WRITE)?);
    let bytes = unsafe { core::slice::from_raw_parts_mut(input.0 as *mut u8, 256 * 1024) };
    let fd = os::open(path, os::OPEN_READ)?;
    let read = (|| {
        let mut used = 0;
        loop {
            if used == bytes.len() {
                return Err(os::TOO_LARGE);
            }
            let count = os::read(fd, &mut bytes[used..])?;
            if count == 0 {
                return Ok(used);
            }
            used += count;
        }
    })();
    let closed = os::close(fd);
    let length = read?;
    closed?;
    let mut decoder = Decoder::open(&bytes[..length]).map_err(|error| {
        os::eprintln!("audio decode open: {error:?}");
        os::INVALID
    })?;
    let fd = os::open(
        "/data/decoded.pcm",
        os::OPEN_WRITE | os::OPEN_CREATE | os::OPEN_TRUNCATE,
    )?;
    let decoded = (|| {
        while decoder.decode().map_err(|_| os::INVALID)? {
            let samples = decoder.samples();
            let bytes = unsafe {
                core::slice::from_raw_parts(samples.as_ptr().cast::<u8>(), samples.len() * 2)
            };
            os::write_all(fd, bytes)?;
        }
        Ok::<(), i64>(())
    })();
    let closed = os::close(fd);
    decoded?;
    closed?;
    os::println!("audio: native PCM frames={}", decoder.decoded_frames());
    decoder.rewind().map_err(|_| os::INVALID)?;
    let mut playback = Playback::new(decoder);
    playback.attach().map_err(|error| {
        os::eprintln!("audio device attach: {error:?}");
        os::UNAVAILABLE
    })?;
    let initial = playback.status().map_err(|_| os::INVALID)?;
    require(
        initial.rate == 48000 && initial.played_frames == 0 && initial.queued_frames == 0,
        "initial clock",
    )?;
    require(
        unsafe { os::raw_syscall(os::AUDIO_WRITE, 0, 1, 0, 0) } == os::INVALID,
        "odd PCM rejected",
    )?;
    require(
        unsafe { os::raw_syscall(os::AUDIO_WRITE, 0, 2048, 0, 0) } < 0,
        "invalid PCM pointer rejected",
    )?;
    require(
        playback.status().map_err(|_| os::INVALID)?.queued_frames == 0,
        "failed write leaves queue intact",
    )?;
    playback.play().map_err(|_| os::INVALID)?;
    os::println!("audio: playing AC97");
    if args.split_whitespace().any(|arg| arg == "--fault") {
        unsafe {
            core::arch::asm!("ud2", options(noreturn));
        }
    }
    for option in ["--uid-drop", "--jail"] {
        if args.split_whitespace().any(|arg| arg == option) {
            let result = if option == "--uid-drop" {
                unsafe { os::raw_syscall(os::SET_IDENTITY, 1000, 1000, 0, 0) }
            } else {
                let path = b"/data";
                unsafe {
                    os::raw_syscall(
                        os::JAIL_ENTER,
                        path.as_ptr() as u64,
                        path.len() as u64,
                        1000,
                        1000,
                    )
                }
            };
            require(result == 0, "drop audio capability")?;
            require(
                unsafe { os::raw_syscall(os::AUDIO_STATUS, 0, 0, 0, 0) } == os::PERMISSION,
                "retired audio inaccessible",
            )?;
            os::println!("audio: capability retired {option}");
            return Ok(());
        }
    }
    let mut paused = false;
    let mut muted = false;
    let mut sought = false;
    let start = os::monotonic_ms()?;
    let mut last_frames = 0;
    loop {
        playback.pump().map_err(|error| {
            os::eprintln!("audio pump: {error:?}");
            os::INVALID
        })?;
        let status = playback.status().map_err(|_| os::INVALID)?;
        require(
            status.played_frames >= last_frames,
            "monotonic hardware PCM clock",
        )?;
        last_frames = status.played_frames;
        if !paused && status.played_frames >= 9600 {
            playback.pause().map_err(|_| os::INVALID)?;
            let before = playback.status().map_err(|_| os::INVALID)?.played_frames;
            os::thread::sleep_ms(120)?;
            let after = playback.status().map_err(|_| os::INVALID)?.played_frames;
            require(before == after, "paused PCM clock stable")?;
            os::println!("audio: pause stable frames={before}");
            playback.play().map_err(|_| os::INVALID)?;
            paused = true;
        }
        if !muted && status.played_frames >= 19200 {
            playback.volume(1000, true).map_err(|_| os::INVALID)?;
            os::thread::sleep_ms(100)?;
            playback.volume(1000, false).map_err(|_| os::INVALID)?;
            os::println!("audio: mute/unmute");
            muted = true;
        }
        if !sought && status.played_frames >= 28800 {
            playback.seek(1000).map_err(|_| os::INVALID)?;
            require(
                playback.status().map_err(|_| os::INVALID)?.played_frames == 0,
                "seek flush resets hardware clock",
            )?;
            playback.play().map_err(|_| os::INVALID)?;
            os::println!("audio: seek=1000");
            last_frames = 0;
            sought = true;
        }
        if status.flags & os::AUDIO_DRAINED != 0 {
            require(paused && muted && sought, "controls exercised")?;
            os::println!("audio: drained status={status:?}");
            break;
        }
        require(
            os::monotonic_ms()? - start < 8000,
            "bounded hardware completion",
        )?;
        os::thread::sleep_ms(5)?;
    }
    drop(playback);
    os::println!("audio: closed");
    Ok(())
}
fn main() -> i32 {
    match run() {
        Ok(()) => 0,
        Err(error) => {
            os::eprintln!("audioprobe: {} ({error})", os::error_message(error));
            1
        }
    }
}
