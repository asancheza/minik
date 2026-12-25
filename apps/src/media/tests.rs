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
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../build/media-fixtures");
    fs::read(root.join(name))
        .expect("run python3 tools/media-fixtures.py before media integration tests")
}
#[test]
fn reference_play_pause_seek_and_end() {
    let _serial = SERIAL.lock().unwrap();
    let clip = fixture("clip.mpg");
    let reference = fixture("reference.rgb");
    let mut player = Player::open_bytes(&clip).unwrap();
    assert_eq!(player.dimensions(), (160, 120));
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
    assert!(player.stats().decoded >= 50);
    assert!(player.duration_ms() >= 1900);
    assert_eq!(player.play(800), Err(Error::Clock));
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
    let master = Master::parse("#EXTM3U\n#EXT-X-INDEPENDENT-SEGMENTS\n#EXT-X-STREAM-INF:BANDWIDTH=160000\nlow.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=600000\nhigh.m3u8\n").unwrap();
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
