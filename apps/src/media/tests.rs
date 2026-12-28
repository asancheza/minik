extern crate std;
use crate::media::{
    container,
    hls::{Adaptive, Master},
    Error, Player, State,
};
use std::{fs, path::PathBuf, sync::Mutex};
use std::{vec, vec::Vec};
static SERIAL: Mutex<()> = Mutex::new(());
fn fixture(name: &str) -> Vec<u8> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("media/fixtures");
    fs::read(root.join(name)).expect("read committed original media regression fixture")
}
#[test]
#[ignore = "requires independently generated full-song PCM references"]
fn full_music_independent_pcm_reference() {
    let _serial = SERIAL.lock().unwrap();
    let references =
        PathBuf::from(std::env::var("MINIK_MUSIC_REFERENCE").expect("PCM reference directory"));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("music");
    for track in &crate::music::TRACKS {
        let name = track.path.rsplit('/').next().unwrap();
        let bytes = fs::read(root.join(name)).unwrap();
        let reference = fs::read(references.join(name.replace(".mp2", ".pcm"))).unwrap();
        let mut decoder = super::audio::Decoder::open_music(&bytes).unwrap();
        let mut offset = 0;
        let (mut energy, mut actual_energy, mut error, mut dot) = (0f64, 0f64, 0f64, 0f64);
        while decoder.decode().unwrap() {
            for &actual in decoder.samples() {
                let expected =
                    i16::from_le_bytes(reference[offset..offset + 2].try_into().unwrap()) as f64;
                let actual = actual as f64;
                energy += expected * expected;
                actual_energy += actual * actual;
                error += (actual - expected).powi(2);
                dot += actual * expected;
                offset += 2;
            }
        }
        assert_eq!(offset, reference.len());
        let rms = (error / energy).sqrt();
        let correlation = dot / (energy * actual_energy).sqrt();
        std::eprintln!("{name}: full PCM relative RMS={rms} correlation={correlation}");
        assert!(rms < 0.15 && correlation > 0.985);
    }
}
#[test]
fn full_cc0_music_profile_preserves_short_video_limits() {
    let _serial = SERIAL.lock().unwrap();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("music");
    for track in &crate::music::TRACKS {
        let name = track.path.rsplit('/').next().unwrap();
        let bytes = fs::read(root.join(name)).unwrap();
        assert!(super::audio::Decoder::open(&bytes).is_err());
        let mut decoder = super::audio::Decoder::open_music(&bytes).unwrap();
        let mut audible = 0;
        while decoder.decode().unwrap() {
            audible += decoder
                .samples()
                .iter()
                .filter(|sample| sample.abs() > 100)
                .count();
        }
        assert_eq!(decoder.decoded_frames(), decoder.total_frames());
        assert!(decoder.total_frames() / 48 > 40000);
        assert!(audible > 48000);
        decoder.rewind().unwrap();
        assert!(decoder.decode().unwrap());
    }
    let oversized = vec![0; super::audio::MUSIC_INPUT_LIMIT + 1];
    assert!(super::audio::Decoder::open_music(&oversized).is_err());
}
#[test]
fn music_reader_matches_pcm_and_rejects_failed_or_invalid_input() {
    let _serial = SERIAL.lock().unwrap();
    let bytes = fixture("tone.mp2");
    let mut direct = super::audio::Decoder::open_music_reader(bytes.len(), |input| {
        input.copy_from_slice(&bytes);
        Ok(())
    }).unwrap();
    let mut copied = super::audio::Decoder::open_music(&bytes).unwrap();
    while direct.decode().unwrap() {
        assert!(copied.decode().unwrap());
        assert_eq!(direct.samples(), copied.samples());
    }
    assert!(!copied.decode().unwrap());
    direct.rewind().unwrap();
    assert!(direct.decode().unwrap());
    for length in [0, super::audio::MUSIC_INPUT_LIMIT + 1] {
        assert!(matches!(
            super::audio::Decoder::open_music_reader(length, |_| panic!("invalid size admitted")),
            Err(Error::Limit)
        ));
    }
    assert!(matches!(
        super::audio::Decoder::open_music_reader(bytes.len(), |_| Err(Error::System(-141))),
        Err(Error::System(-141))
    ));
    assert!(super::audio::Decoder::open_music_reader(bytes.len(), |input| {
        input.fill(0);
        Ok(())
    }).is_err());
    assert!(super::audio::Decoder::open_music_reader(bytes.len() - 1, |input| {
        input.copy_from_slice(&bytes[..bytes.len() - 1]);
        Ok(())
    }).is_err());
    assert!(super::audio::Decoder::open_music(&bytes).unwrap().decode().unwrap());
}
#[test]
fn mp2_pcm_matches_reference_and_rewind() {
    let _serial = SERIAL.lock().unwrap();
    let bytes = fixture("tone.mp2");
    let expected: Vec<i16> = fixture("tone-reference.pcm")
        .chunks_exact(2)
        .map(|sample| i16::from_le_bytes([sample[0], sample[1]]))
        .collect();
    let mut decoder = super::audio::Decoder::open(&bytes).unwrap();
    let mut actual = Vec::new();
    while decoder.decode().unwrap() {
        actual.extend_from_slice(decoder.samples());
    }
    assert_eq!(actual.len(), expected.len());
    let mean = actual
        .iter()
        .zip(&expected)
        .map(|(a, b)| a.abs_diff(*b) as u64)
        .sum::<u64>() as f64
        / actual.len() as f64;
    let energy = expected.iter().map(|x| (*x as f64).powi(2)).sum::<f64>();
    let actual_energy = actual.iter().map(|x| (*x as f64).powi(2)).sum::<f64>();
    let error_energy = actual
        .iter()
        .zip(&expected)
        .map(|(a, b)| (*a as f64 - *b as f64).powi(2))
        .sum::<f64>();
    let dot = actual
        .iter()
        .zip(&expected)
        .map(|(a, b)| *a as f64 * *b as f64)
        .sum::<f64>();
    std::eprintln!(
        "PCM mean={mean} relative_rms={} correlation={}",
        (error_energy / energy).sqrt(),
        dot / (energy * actual_energy).sqrt()
    );
    assert!(
        mean < 300.0
            && error_energy / energy < 0.01
            && dot / (energy * actual_energy).sqrt() > 0.995
    );
    assert!(actual.iter().any(|sample| sample.abs() > 1000));
    decoder.rewind().unwrap();
    let mut rewind = Vec::new();
    while decoder.decode().unwrap() {
        rewind.extend_from_slice(decoder.samples());
    }
    assert_eq!(rewind, actual);
}
#[test]
fn mp2_rejects_free_bitrate_truncation_and_rate_changes() {
    let _serial = SERIAL.lock().unwrap();
    let original = fixture("tone.mp2");
    let mut broken = original.clone();
    broken[2] &= 15;
    assert!(super::audio::Decoder::open(&broken).is_err());
    assert!(super::audio::Decoder::open(&original[..original.len() - 1]).is_err());
    let mut broken = original;
    broken[384 + 2] ^= 4;
    assert!(super::audio::Decoder::open(&broken).is_err());
}
#[test]
fn reference_play_pause_seek_and_end() {
    let _serial = SERIAL.lock().unwrap();
    let clip = fixture("clip.mpg");
    let reference = fixture("reference.rgb");
    let mut player = Player::open_bytes(&clip).unwrap();
    assert_eq!(player.dimensions(), (160, 120));
    assert_eq!(player.duration_ms(), 2000);
    player.seek_ms(0, 0).unwrap();
    let first = player.frame().unwrap().rgb.to_vec();
    let difference: u64 = first
        .iter()
        .zip(&reference)
        .map(|(a, b)| a.abs_diff(*b) as u64)
        .sum();
    assert!(
        difference as f64 / (first.len() as f64) < 3.0,
        "independent FFmpeg RGB mean error={}",
        difference as f64 / first.len() as f64
    );
    player.play(0).unwrap();
    player.tick(200).unwrap();
    assert_ne!(player.frame().unwrap().rgb, &first);
    player.pause(200).unwrap();
    let paused = player.frame().unwrap().rgb.to_vec();
    player.tick(800).unwrap();
    assert_eq!(player.frame().unwrap().rgb, &paused);
    player.play(800).unwrap();
    player.tick(840).unwrap();
    assert!(
        player.current_time_ms() < 400,
        "paused clock must not advance"
    );
    player.seek_ms(1000, 900).unwrap();
    assert!(player.current_time_ms() >= 1000);
    for now in (940..=4000).step_by(40) {
        player.tick(now).unwrap();
        if player.state() == State::Ended {
            break;
        }
    }
    assert_eq!(player.state(), State::Ended);
    assert_eq!(player.current_time_ms(), player.duration_ms());
    assert!(player.stats().decoded >= 50);
    assert!(player.duration_ms() >= 1900);
    assert_eq!(player.play(800), Err(Error::Clock));
    player.seek_ms(player.duration_ms(), 4000).unwrap();
    assert_eq!(player.state(), State::Ended);
    assert_eq!(player.current_time_ms(), player.duration_ms());
    player.seek_ms(0, 4000).unwrap();
    assert_eq!(player.frame().unwrap().rgb, &first);
}
#[test]
fn transport_profiles_and_real_decodes() {
    let _serial = SERIAL.lock().unwrap();
    for (name, dimensions) in [("low.ts", (160, 120)), ("high.ts", (320, 240))] {
        let bytes = fixture(name);
        let mut player = Player::open_bytes(&bytes).unwrap();
        assert_eq!(player.dimensions(), dimensions);
        player.play(0).unwrap();
        for now in (0..2000).step_by(40) {
            player.tick(now).unwrap();
            if player.state() == State::Ended {
                break;
            }
        }
        assert_eq!(player.state(), State::Ended);
        assert!(player.stats().decoded >= 24);
    }
    let mut broken = fixture("low.ts");
    broken.remove(188);
    assert!(Player::open_bytes(&broken).is_err());
    assert!(Player::open_bytes(b"not a video").is_err());
    let mut out = vec![0; 1024 * 1024];
    let mut clip = fixture("clip.mpg");
    clip.truncate(clip.len() / 2 + 1);
    assert!(container::video(&clip, &mut out).is_err());
    assert!(Player::open_bytes(&vec![0; 1024 * 1024 + 1]).is_err());
    let mut elementary = vec![0; 1024 * 1024];
    let length = container::video(&fixture("clip.mpg"), &mut elementary).unwrap();
    let mut oversized = elementary[..length].to_vec();
    oversized[4] = 0x40;
    oversized[5] = 0;
    assert!(Player::open_bytes(&oversized).is_err());
    let mut invalid_rate = elementary[..length].to_vec();
    invalid_rate[7] &= 0xf0;
    assert!(Player::open_bytes(&invalid_rate).is_err());
    let mut odd_width = elementary[..length].to_vec();
    odd_width[5] |= 0x10;
    assert!(Player::open_bytes(&odd_width).is_err());
    let mut bad_slice = elementary[..length].to_vec();
    let slice = bad_slice
        .windows(4)
        .position(|bytes| bytes == [0, 0, 1, 1])
        .unwrap();
    bad_slice[slice + 3] = 0xaf;
    let mut corrupt = Player::open_bytes(&bad_slice).unwrap();
    corrupt.play(0).unwrap();
    assert_eq!(corrupt.tick(0), Err(Error::Decoder(-5)));
    assert_eq!(corrupt.state(), State::Error);
    assert!(corrupt.frame().is_none());
    // The actual FFI allocation boundary must fail without dereferencing null.
    let mut arena = [0u128; 8];
    let (mut width, mut height, mut rate) = (0, 0, 0.0);
    let _guard = super::Guard::enter().unwrap();
    let handle = unsafe {
        super::minik_media_open(
            arena.as_mut_ptr().cast(),
            128,
            elementary.as_mut_ptr(),
            length,
            &mut width,
            &mut height,
            &mut rate,
        )
    };
    assert!(handle.is_null());
}
#[test]
fn adaptive_downloads_change_real_resolution() {
    let _serial = SERIAL.lock().unwrap();
    use std::{
        io::{Read, Write},
        net::{TcpListener, TcpStream},
        thread,
        time::{Duration, Instant},
    };
    fn download(bytes: Vec<u8>, delay: u64) -> (Vec<u8>, u64) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let worker = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            for chunk in bytes.chunks(4096) {
                thread::sleep(Duration::from_millis(delay));
                stream.write_all(chunk).unwrap();
            }
        });
        let start = Instant::now();
        let mut stream = TcpStream::connect(address).unwrap();
        let mut data = Vec::new();
        stream.read_to_end(&mut data).unwrap();
        worker.join().unwrap();
        (data, start.elapsed().as_millis().max(1) as u64)
    }
    let manifest = std::format!("#EXTM3U\n#EXT-X-INDEPENDENT-SEGMENTS\n#EXT-X-STREAM-INF:BANDWIDTH={}\nlow.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH={}\nhigh.m3u8\n",
        fixture("low.ts").len()*8, fixture("high.ts").len()*8);
    let master = Master::parse(&manifest).unwrap();
    let mut adaptive = Adaptive::new(&master);
    assert_eq!(adaptive.choose(2000), 0);
    let (low, time) = download(fixture("low.ts"), 80);
    assert_eq!(
        adaptive.downloaded(&low, time, 2000).unwrap().dimensions(),
        (160, 120)
    );
    assert_eq!(adaptive.choose(2000), 0);
    for _ in 0..4 {
        let (low, time) = download(fixture("low.ts"), 1);
        adaptive.downloaded(&low, time, 2000).unwrap();
    }
    assert_eq!(adaptive.choose(2000), 1);
    let (high, time) = download(fixture("high.ts"), 1);
    assert_eq!(
        adaptive.downloaded(&high, time, 2000).unwrap().dimensions(),
        (320, 240)
    );
    assert_eq!(adaptive.choose(0), 0);
    assert_eq!(adaptive.stats().switches, 2);
    assert!(adaptive.stats().downloaded_bytes > 0);
}

#[test]
#[ignore = "requires user-authorized scenic clip and independent RGB reference"]
fn authorized_footage() {
    let _serial = SERIAL.lock().unwrap();
    let clip = fs::read(std::env::var("MINIK_MEDIA_SCENIC").unwrap()).unwrap();
    let reference = fs::read(std::env::var("MINIK_MEDIA_SCENIC_REFERENCE").unwrap()).unwrap();
    let mut player = Player::open_bytes(&clip).unwrap();
    let (width, height) = player.dimensions();
    let size = width as usize * height as usize * 3;
    let count = reference.len() / size;
    assert_eq!(reference.len() % size, 0);
    player.seek_ms(0, 0).unwrap();
    player.play(0).unwrap();
    let mut samples = 0;
    for now in (0..=player.duration_ms() + 1000).step_by(40) {
        player.tick(now).unwrap();
        if player.state() == State::Ended {
            break;
        }
        if now % 400 == 0 {
            let actual = player.frame().unwrap();
            let index = player.current_time_ms() / 40;
            let expected = &reference[index as usize * size..(index as usize + 1) * size];
            let difference: u64 = actual
                .rgb
                .iter()
                .zip(expected)
                .map(|(a, b)| a.abs_diff(*b) as u64)
                .sum();
            assert!(difference as f64 / (size as f64) < 3.0);
            samples += 1;
        }
    }
    assert_eq!(player.state(), State::Ended);
    assert!(player.stats().decoded >= count as u64);
    assert!(samples >= 5);
}
