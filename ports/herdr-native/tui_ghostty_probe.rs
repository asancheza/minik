#![no_main]
#[path = "ghostty_io.rs"]
mod ghostty_io;
#[path = "native.rs"]
pub mod native;
#[path = "observation.rs"]
pub mod observation;
mod minik {
    pub use crate::{native, observation};
}
mod checksum {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../src/checksum.rs"));
}

fn main() {
    let executable = std::env::current_exe().unwrap();
    let mut loaded = minik_abi::ExecutableInfo::default();
    native::call(minik_abi::EXECUTABLE_INFO, (&raw mut loaded) as u64, 0, 0).unwrap();
    let expected: String = loaded
        .sha256
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(checksum::file_sha256(&executable).unwrap(), expected);
    checksum::verify_sha256(&executable, &expected).unwrap();
    assert_eq!(
        checksum::verify_sha256(&executable, "invalid")
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::InvalidData
    );
    assert_eq!(
        checksum::verify_sha256(&executable, &"0".repeat(64))
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::InvalidData
    );
    println!("ghostty: original full executable checksum matches loaded identity");
    println!(
        "ghostty: creating original terminal source={}",
        ghostty_vt::MINIK_SOURCE_SHA256
    );
    let mut terminal = ghostty_vt::Terminal::new(10, 5, 0).unwrap();
    println!("ghostty: original terminal created");
    assert_eq!(terminal.cols().unwrap(), 10);
    assert_eq!(terminal.rows().unwrap(), 5);
    terminal.write(b"native\x1b[31m red\x1b[0m");
    println!("ghostty: text parsed");
    let (_, characters) = terminal.screen_cell(0, 0).unwrap();
    assert_eq!(characters, vec!['n' as u32]);
    terminal.enable_kitty_graphics().unwrap();
    println!("ghostty: inline graphics enabled");
    terminal.write(b"\x1b[H\x1b_Ga=T,f=32,t=d,i=7,p=3,s=1,v=1,c=10,r=5,q=2;/wAA/w==\x1b\\");
    let first = terminal
        .kitty_image_placements_with_data_filter(|_| true)
        .unwrap();
    println!("ghostty: first inline image retrieved");
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].image_id, 7);
    assert_eq!(first[0].data, [255, 0, 0, 255]);
    let generation = terminal.kitty_graphics_generation().unwrap();
    terminal.write(b"\x1b[H\x1b_Ga=T,f=32,t=d,i=7,p=3,s=1,v=1,c=10,r=5,q=2;AAAAAA==\x1b\\");
    let next = terminal
        .kitty_image_placements_with_data_filter(|_| true)
        .unwrap();
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].data, [0, 0, 0, 0]);
    assert_ne!(next[0].data_fingerprint, first[0].data_fingerprint);
    assert_ne!(terminal.kitty_graphics_generation().unwrap(), generation);
    terminal
        .write(b"\x1b[H\x1b_Ga=T,f=32,t=d,o=z,i=7,p=3,s=1,v=1,c=10,r=5,q=2;eJz7z8DwHwAE/wH/\x1b\\");
    let compressed = terminal
        .kitty_image_placements_with_data_filter(|_| true)
        .unwrap();
    assert_eq!(compressed.len(), 1);
    assert_eq!(compressed[0].data, [255, 0, 0, 255]);
    drop(compressed);
    drop(next);
    drop(first);
    drop(terminal);
    let mut terminal = ghostty_vt::Terminal::new(200, 3, 0).unwrap();
    let text = format!("{}\u{e9}\u{10400}", "x".repeat(63));
    terminal.write(&text.as_bytes()[..64]);
    terminal.write(&text.as_bytes()[64..]);
    assert_eq!(
        terminal.screen_cell(63, 0).unwrap().1,
        vec!['\u{e9}' as u32]
    );
    assert_eq!(
        terminal.screen_cell(64, 0).unwrap().1,
        vec!['\u{10400}' as u32]
    );
    terminal.write(b"\x1b[H#\x1b[99b");
    assert_eq!(terminal.screen_cell(99, 0).unwrap().1, vec!['#' as u32]);
    drop(terminal);
    println!("MINIK_TUI_GHOSTTY_PASS original_terminal real_cells inline_rgba retransmission generation actual_allocator");
}
#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    main();
    std::process::exit(0)
}
