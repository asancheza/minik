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
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "cp: args");
    let mut words = args.split_whitespace().skip(1);
    let first = words.next();
    let recursive_mode = first == Some("-r");
    let source = if recursive_mode { words.next() } else { first };
    let (Some(source), Some(target), None) = (source, words.next(), words.next()) else {
        os::eprintln!("usage: cp [-r] SOURCE NEW_DEST (no overwrite)");
        return 2;
    };
    if recursive_mode {
        match recursive(source, target) {
            Ok(()) => return 0,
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
    0
}
