#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);
fn recursive(source: &str, target: &str) -> os::Result<()> {
    let mut cwd_buffer = [0; os::MAX_PATH];
    let cwd = os::getcwd(&mut cwd_buffer)?;
    os::control::stat(source)?;
    let root = os::filetools::canonical(cwd, source)?;
    let dest = os::filetools::canonical(cwd, target)?;
    if os::filetools::within(dest.text(), root.text()) {
        return Err(os::INVALID);
    }
    os::filetools::absent(target)?;
    let limit = os::file_limit(target)?;
    let mut tree = os::filetools::Tree::default();
    tree.add(source, ".")?;
    for entry in &tree.entries[..tree.len] {
        let path = if entry.name.text() == "." {
            os::filetools::Path::new(target)?
        } else {
            os::filetools::Path::new(target)?.child(&entry.name.text()[2..])?
        };
        os::filetools::absent(path.text())?;
        if !entry.directory && entry.size > limit {
            return Err(os::TOO_LARGE);
        }
    }
    for entry in &tree.entries[..tree.len] {
        let path = if entry.name.text() == "." {
            os::filetools::Path::new(target)?
        } else {
            os::filetools::Path::new(target)?.child(&entry.name.text()[2..])?
        };
        os::filetools::copy_entry(entry, path.text())?;
    }
    Ok(())
}
fn main() -> i32 {
    let args = os::require(os::argv(), "cp: args");
    let mut words = args.iter().skip(1).peekable();
    let (mut recursive_mode, mut no_clobber, mut verbose) = (false, false, false);
    const USAGE: &str = "usage: cp [-rRnv] [--] SOURCE NEW_DEST\n  -r/-R/--recursive  -n/--no-clobber  -v/--verbose\n  Never overwrites or merges; -n skips an existing destination successfully.\n  No destination-directory expansion or metadata preservation.";
    while let Some(&word) = words.peek() {
        if word == "--help" {
            os::println!("{}", USAGE);
            return 0;
        }
        if word == "--" {
            words.next();
            break;
        }
        if !word.starts_with('-') || word == "-" {
            break;
        }
        words.next();
        match word {
            "--recursive" => recursive_mode = true,
            "--no-clobber" => no_clobber = true,
            "--verbose" => verbose = true,
            _ => {
                for flag in word[1..].bytes() {
                    match flag {
                        b'r' | b'R' => recursive_mode = true,
                        b'n' => no_clobber = true,
                        b'v' => verbose = true,
                        _ => {
                            os::eprintln!("cp: unsupported option\n{}", USAGE);
                            return 2;
                        }
                    }
                }
            }
        }
    }
    let (Some(source), Some(target), None) = (words.next(), words.next(), words.next()) else {
        os::eprintln!("{}", USAGE);
        return 2;
    };
    if no_clobber {
        let source_stat = os::require(os::control::stat(source), "cp: source");
        if source_stat.kind == 1 && !recursive_mode {
            os::eprintln!("cp: directory source requires -r or -R");
            return 1;
        }
        match os::control::stat(target) {
            Ok(_) => {
                if verbose {
                    os::println!("cp: destination exists; skipped");
                }
                return 0;
            }
            Err(os::NOT_FOUND) => {}
            Err(error) => {
                os::eprintln!("cp: destination: {}", os::error_message(error));
                return 1;
            }
        }
    }
    if recursive_mode {
        match recursive(source, target) {
            Ok(()) => {
                if verbose {
                    copied(source, target);
                }
                return 0;
            }
            Err(e) => {
                os::eprintln!(
                    "cp: {}; recursive output may be partial",
                    os::error_message(e)
                );
                return 1;
            }
        }
    }
    let input = os::require(os::open(source, os::OPEN_READ), "cp: source");
    let stat = os::require(os::filetools::regular(input), "cp: source");
    os::require(os::filetools::absent(target), "cp: destination");
    let limit = os::require(os::file_limit(target), "cp: capacity");
    if stat.size > limit as u64 {
        os::eprintln!("cp: destination capacity exceeded");
        return 1;
    }
    let output = os::require(
        os::open(target, os::OPEN_WRITE | os::OPEN_CREATE),
        "cp: destination",
    );
    let dest = os::require(os::filetools::regular(output), "cp: destination");
    if dest.node == stat.node || dest.size != 0 {
        os::eprintln!("cp: destination changed");
        return 1;
    }
    os::require(
        os::filetools::copy_exact(input, output, stat.size as usize),
        "cp: copy",
    );
    os::require(os::close(output), "cp: close");
    os::require(os::close(input), "cp: close");
    if verbose {
        copied(source, target);
    }
    0
}

fn copied(source: &str, target: &str) {
    os::terminal::print_safe(source.as_bytes());
    os::print!(" -> ");
    os::terminal::print_safe(target.as_bytes());
    os::println!();
}
