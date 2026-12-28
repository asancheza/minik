use super::check;
use core::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use minik_user::{self as os, pty, thread::{self, Thread}};

static COMPLETED: AtomicUsize = AtomicUsize::new(0);

fn get<T>(value: os::Result<T>) -> T {
    os::require(value, "probe: app runtime")
}

fn event(fd: i64, events: u64) -> os::PollFd {
    os::PollFd { fd, events, revents: 0 }
}

extern "C" fn writer(fd: usize) -> i64 {
    get(thread::sleep_ms(30));
    get(os::write_all(fd as u64, b"x"));
    17
}

extern "C" fn detached(_: usize) -> i64 {
    get(thread::sleep_ms(2));
    COMPLETED.fetch_add(1, SeqCst);
    23
}

fn descriptors() {
    let before = get(pty::count());
    let [read, write] = get(os::pipe());
    let duplicate = get(os::dup2(read, (os::MAX_FDS - 1) as u64));
    check(get(pty::count()) == before + 3, "descriptor count");
    get(pty::flags(duplicate, Some(os::FD_NONBLOCK)));
    check(get(pty::flags(read, None)) == os::FD_NONBLOCK, "OFD shared flags");
    check(pty::flags(read, Some(2)) == Err(os::INVALID), "unknown flag rejected");
    check(os::read(read, &mut [0]) == Err(os::WOULD_BLOCK), "nonblocking read");
    get(pty::flags(read, Some(0)));
    let start = get(os::monotonic_ms());
    check(get(pty::poll(&mut [event(read as i64, os::POLL_READ)], 20)) == 0, "poll timeout");
    check(get(os::monotonic_ms()) - start >= 20, "real timeout");
    let worker = get(Thread::spawn(writer, write as usize));
    let mut records = [event(read as i64, os::POLL_READ)];
    check(get(pty::poll(&mut records, -1)) == 1, "poll wakeup");
    check(records[0].revents == os::POLL_READ, "readable data");
    let mut byte = [0];
    check(get(os::read(read, &mut byte)) == 1 && byte == *b"x", "pipe content");
    check(get(worker.join()) == 17, "writer joined");
    get(os::close(write));
    let mut records = [event(read as i64, os::POLL_READ), event(999, 0), event(-1, os::POLL_READ)];
    check(get(pty::poll(&mut records, 0)) == 2, "EOF and invalid count");
    check(records[0].revents == os::POLL_READ | os::POLL_HUP
        && records[1].revents == os::POLL_INVALID && records[2].revents == 0, "EOF invalid negative events");
    check(pty::poll(&mut [event(read as i64, os::POLL_HUP)], 0) == Err(os::INVALID), "unknown poll request");
    check(pty::poll(&mut [], -2) == Err(os::INVALID), "invalid timeout");
    get(os::close(read));
    get(os::close(duplicate));
    let [read, write] = get(os::pipe());
    get(os::close(read));
    let mut records = [event(write as i64, os::POLL_WRITE)];
    check(get(pty::poll(&mut records, 0)) == 1
        && records[0].revents == os::POLL_HUP | os::POLL_ERROR, "writer hangup");
    get(os::close(write));
    check(get(pty::count()) == before, "descriptor reclamation");
    for expected in 1..=100 {
        let worker = get(Thread::spawn(detached, 0));
        let tid = worker.id();
        get(worker.detach());
        check(unsafe { os::raw_syscall(os::THREAD_DETACH, tid, 0, 0, 0) } == os::INVALID,
            "duplicate detach rejected");
        while COMPLETED.load(SeqCst) != expected {
            get(thread::sleep_ms(2));
        }
        get(thread::sleep_ms(2));
    }
    os::println!("app runtime: pipe/OFD/poll/timeouts/hangup/count/100 detached tasks OK");
}

fn audio() {
    let output = get(os::audio::Output::open());
    let mut samples = [0i16; os::AUDIO_MAX_SAMPLES];
    for (i, pair) in samples.chunks_exact_mut(2).enumerate() {
        let value = if i % 96 < 48 { 8000 } else { -8000 };
        pair.fill(value);
    }
    let mut frames = 0;
    for _ in 0..16 {
        check(get(output.write(&samples)) == samples.len(), "audio queued samples");
        frames += samples.len() / 2;
    }
    get(output.control(os::AUDIO_VOLUME, 1000));
    get(output.control(os::AUDIO_PLAY, 0));
    get(thread::sleep_ms(40));
    get(output.control(os::AUDIO_PAUSE, 0));
    let paused = get(output.status()).played_frames;
    get(thread::sleep_ms(30));
    check(get(output.status()).played_frames == paused, "audio pause stable");
    check(output.control(os::AUDIO_VOLUME, 1001) == Err(os::INVALID), "audio invalid volume");
    get(output.control(os::AUDIO_PLAY, 0));
    get(output.control(os::AUDIO_DRAIN, 0));
    let deadline = get(os::monotonic_ms()) + 3000;
    loop {
        let status = get(output.status());
        if status.flags & os::AUDIO_DRAINED != 0 {
            check(status.played_frames == frames as u64, "audio exact frames");
            break;
        }
        check(get(os::monotonic_ms()) < deadline, "audio drain deadline");
        get(thread::sleep_ms(5));
    }
    drop(output);
    drop(get(os::audio::Output::open()));
    os::println!("app runtime: AC97 nonzero PCM/pause/drain/exact frames/reopen OK");
}

pub fn run(args: &str) -> i32 {
    if args.split_whitespace().nth(1) == Some("app-runtime-audio") {
        audio();
    } else {
        descriptors();
    }
    0
}
