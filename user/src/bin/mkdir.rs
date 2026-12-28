#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

const USAGE: &str = "usage: mkdir [-p] [--] PATH...\n  -p creates missing parents and accepts existing directories, never files.\n  Paths/components retain native 128/47-byte limits; partial trees may remain on error.";

fn create(path: &str, parents: bool) -> os::Result<()> {
    if !parents {
        return os::create(path, true);
    }
    if path.is_empty() {
        return Err(os::INVALID);
    }
    os::filetools::Path::new(path)?;
    let mut buffer = [0; os::MAX_PATH];
    let cwd = os::getcwd(&mut buffer)?;
    let mut current = os::filetools::Path::new(if path.starts_with('/') { "/" } else { cwd })?;
    for component in path.split('/').filter(|s| !s.is_empty()) {
        current = os::filetools::canonical(current.text(), component)?;
        match os::control::stat(current.text()) {
            Ok(stat) if stat.kind == 1 => {}
            Ok(_) => return Err(os::NOT_DIR),
            Err(os::NOT_FOUND) => match os::create(current.text(), true) {
                Ok(()) => {}
                Err(os::EXISTS) => {
                    if os::control::stat(current.text())?.kind != 1 {
                        return Err(os::NOT_DIR);
                    }
                }
                Err(error) => return Err(error),
            },
            Err(error) => return Err(error),
        }
    }
    if os::control::stat(current.text())?.kind != 1 {
        return Err(os::NOT_DIR);
    }
    Ok(())
}

fn main() -> i32 {
    let argv = os::require(os::arguments::argv(), "mkdir: argv");
    let mut parts = argv.iter().skip(1).peekable();
    let mut parents = false;
    while let Some(&part) = parts.peek() {
        match part {
            "--help" => {
                os::println!("{}", USAGE);
                return 0;
            }
            "--" => {
                parts.next();
                break;
            }
            _ if !part.starts_with('-') || part == "-" => break,
            _ if part[1..].bytes().all(|b| b == b'p') => parents = true,
            _ => {
                os::eprintln!("mkdir: unknown option\n{}", USAGE);
                return 2;
            }
        }
        parts.next();
    }
    if parts.peek().is_none() {
        os::eprintln!("{}", USAGE);
        return 2;
    }
    let mut status = 0;
    for path in parts {
        if let Err(error) = create(path, parents) {
            os::eprintln!("mkdir: {}", os::error_message(error));
            status = 1;
        }
    }
    status
}
