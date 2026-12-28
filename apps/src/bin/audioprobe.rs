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
fn byte(fd: u64) -> Result<u8, i64> {
    let mut b = [0];
    require(os::read(fd, &mut b)? == 1, "control pipe byte")?;
    Ok(b[0])
}
fn master_stream() -> Result<(), i64> {
    loop {
        let command = byte(0)?;
        if command == b'q' {
            return Ok(());
        }
        let output = Output::open()?;
        require(
            matches!(os::audio::master(), Err(os::PERMISSION)),
            "stream owner without display cannot read master",
        )?;
        require(
            matches!(os::audio::set_master(0, true), Err(os::PERMISSION)),
            "stream owner without display cannot change master",
        )?;
        output.control(
            os::AUDIO_VOLUME,
            match command {
                b'v' => 500,
                b'm' => 0x10000 | 1000,
                _ => 1000,
            },
        )?;
        output.control(os::AUDIO_FLUSH, 0)?;
        os::write_all(1, b"r")?;
        let mut written = 0;
        let mut samples = [0i16; os::AUDIO_MAX_SAMPLES];
        let start = os::monotonic_ms()?;
        while written < 48_000 {
            require(os::monotonic_ms()? - start < 5000, "bounded PCM producer")?;
            let count = samples.len().min(48_000 - written);
            for (index, sample) in samples[..count].iter_mut().enumerate() {
                *sample = if (written + index) / 2 % 48 < 24 {
                    12000
                } else {
                    -12000
                };
            }
            match output.write(&samples[..count]) {
                Ok(count) => {
                    if written == 0 {
                        output.control(os::AUDIO_PLAY, 0)?;
                    }
                    written += count;
                }
                Err(os::WOULD_BLOCK) => os::thread::sleep_ms(2)?,
                Err(error) => return Err(error),
            }
        }
        output.control(os::AUDIO_DRAIN, 0)?;
        loop {
            require(os::monotonic_ms()? - start < 5000, "bounded PCM drain")?;
            let status = output.status()?;
            if status.flags & os::AUDIO_DRAINED != 0 {
                require(status.played_frames == 24_000, "all PCM frames consumed")?;
                break;
            }
            os::thread::sleep_ms(2)?;
        }
        drop(output);
        os::write_all(1, b"d")?;
    }
}
fn master_probe(absent: bool) -> Result<(), i64> {
    require(
        matches!(os::audio::master(), Err(os::PERMISSION)),
        "administrator without display lease denied",
    )?;
    let display = os::display::Display::acquire()?;
    if absent {
        require(
            matches!(os::audio::master(), Err(os::UNAVAILABLE)),
            "absent master get",
        )?;
        require(
            matches!(os::audio::set_master(1000, false), Err(os::UNAVAILABLE)),
            "absent master set",
        )?;
        os::println!("audio-master: absent explicitly unavailable");
        return Ok(());
    }
    let original = os::audio::master()?;
    for (operation, value, reserved_c, reserved_d) in [
        (os::AUDIO_MASTER_SET, 1001, 0, 0),
        (os::AUDIO_MASTER_SET, 1 << 17, 0, 0),
        (os::AUDIO_MASTER_GET, 1, 0, 0),
        (os::AUDIO_MASTER_SET, 1000, 1, 0),
        (os::AUDIO_MASTER_GET, 0, 1, 0),
        (os::AUDIO_MASTER_SET, 1000, 0, 1),
        (os::AUDIO_MASTER_GET, 0, 0, 1),
    ] {
        require(
            unsafe { os::raw_syscall(os::AUDIO_CONTROL, operation, value, reserved_c, reserved_d) }
                == os::INVALID,
            "invalid master arguments rejected",
        )?;
        require(
            os::audio::master()? == original,
            "invalid arguments have no effects",
        )?;
    }
    let [input, send] = os::pipe()?;
    let [receive, output] = os::pipe()?;
    let pid = os::spawn_io("/data/audioprobe --master-stream", [input, output, 2])?;
    os::close(input)?;
    os::close(output)?;
    for (index, (volume, muted, command)) in [
        (1000, false, b'p'),
        (500, false, b'p'),
        (1000, true, b'p'),
        (1000, false, b'm'),
        (500, false, b'v'),
        (1000, false, b'p'),
    ]
    .into_iter()
    .enumerate()
    {
        os::audio::set_master(volume, muted)?;
        require(
            os::audio::master()? == (volume, muted),
            "master exact readback",
        )?;
        os::write_all(send, &[command])?;
        require(byte(receive)? == b'r', "other PID owns PCM")?;
        require(
            os::audio::master()? == (volume, muted),
            "master survives another PID open and flush",
        )?;
        require(
            matches!(Output::open(), Err(os::BUSY)),
            "master does not acquire stream",
        )?;
        require(
            unsafe { os::raw_syscall(os::AUDIO_CONTROL, os::AUDIO_VOLUME, 0, 0, 0) }
                == os::PERMISSION,
            "display owner cannot control foreign stream gain",
        )?;
        os::audio::set_master(volume, muted)?;
        require(
            os::audio::master()? == (volume, muted),
            "master while other PID streams",
        )?;
        os::println!(
            "audio-master: phase={} volume={} mute={} stream={} pid={}",
            index,
            volume,
            muted,
            command,
            pid
        );
        require(byte(receive)? == b'd', "child DMA drained 24000 frames")?;
        require(
            os::audio::master()? == (volume, muted),
            "master survives stream close",
        )?;
        os::println!("audio-master: phase={} drained=24000", index);
    }
    os::write_all(send, b"q")?;
    os::close(send)?;
    os::close(receive)?;
    require(os::wait(pid)? == 0, "other PID cleanup")?;
    os::audio::set_master(original.0, original.1)?;
    drop(display);
    require(
        matches!(os::audio::master(), Err(os::PERMISSION)),
        "released display lease revoked",
    )?;
    os::println!("audio-master: real PCM, 2PID, reopen, permissions, invalid and restore passed");
    Ok(())
}
fn av_actions(path: &str) -> Result<(), i64> {
    use minik_apps::media::{native, State};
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
    if args.split_whitespace().any(|arg| arg == "--bell") {
        os::write_all(1, b"\x07Terminal BEL from native audioprobe\r\n")?;
        return Ok(());
    }
    if args.split_whitespace().any(|arg| arg == "--master-stream") {
        return master_stream();
    }
    if args.split_whitespace().any(|arg| arg == "--master") {
        return master_probe(false);
    }
    if args.split_whitespace().any(|arg| arg == "--master-absent") {
        return master_probe(true);
    }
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
        require(
            matches!(os::audio::master(), Err(os::PERMISSION)),
            "unprivileged master get denied",
        )?;
        require(
            matches!(os::audio::set_master(0, true), Err(os::PERMISSION)),
            "unprivileged master set denied",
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
