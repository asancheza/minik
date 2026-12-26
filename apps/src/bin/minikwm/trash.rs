use core::fmt::Write;
use minik_apps::desktop::{child_path, Text, TrashRecord, TRASH_FILES, TRASH_INFO, TRASH_ROOT};
use minik_user as os;

const ENTRY_LIMIT: usize = 64;
const NODE_LIMIT: usize = 256;
const DEPTH_LIMIT: usize = 16;

fn directory(path: &str) -> os::Result<()> {
    match os::create(path, true) {
        Ok(()) => os::control::chmod(path, 0o700),
        Err(os::EXISTS) => {
            let stat = os::control::stat(path)?;
            if stat.kind != 1 {
                return Err(os::NOT_DIR);
            }
            if stat.uid != os::control::identity()?.uid || stat.mode & 0o077 != 0 {
                return Err(os::PERMISSION);
            }
            Ok(())
        }
        Err(error) => Err(error),
    }
}

pub fn ensure() -> os::Result<()> {
    // A no-replace self-rename cannot mutate data, including on unsupported disks.
    match os::rename_no_replace(TRASH_ROOT, TRASH_ROOT) {
        Err(os::NOT_FOUND | os::EXISTS) => (),
        Ok(()) => return Err(os::INVALID),
        Err(error) => return Err(error),
    }
    directory(TRASH_ROOT)?;
    directory(TRASH_FILES)?;
    directory(TRASH_INFO)?;
    os::storage_flush()
}

fn paths(name: &str) -> os::Result<(Text<127>, Text<127>)> {
    if name.len() != 25
        || !name.starts_with('t')
        || !name[1..].bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(os::INVALID);
    }
    Ok((
        child_path(TRASH_FILES, name).map_err(|_| os::INVALID)?,
        child_path(TRASH_INFO, name).map_err(|_| os::INVALID)?,
    ))
}

fn read_record(path: &str) -> os::Result<TrashRecord> {
    let input = os::text::Input::open(Some(path))?;
    let mut bytes = [0; 160];
    let mut count = 0;
    while count < bytes.len() {
        let n = input.read(&mut bytes[count..])?;
        if n == 0 {
            break;
        }
        count += n;
    }
    if input.read(&mut [0])? != 0 {
        return Err(os::TOO_LARGE);
    }
    let text = core::str::from_utf8(&bytes[..count]).map_err(|_| os::INVALID)?;
    TrashRecord::parse(text).ok_or(os::INVALID)
}

pub fn move_selected(source: &str, nonce: &mut u32) -> os::Result<()> {
    if !TrashRecord::original_allowed(source) {
        return Err(os::INVALID);
    }
    ensure()?;
    let record = TrashRecord {
        original: {
            let mut path = Text::default();
            path.set(source).map_err(|_| os::INVALID)?;
            path
        },
        node: os::control::stat(source)?.node,
    };
    let encoded = record.encode().map_err(|_| os::INVALID)?;
    for _ in 0..32 {
        *nonce = nonce.checked_add(1).ok_or(os::TOO_LARGE)?;
        let mut name = Text::<25>::default();
        write!(name, "t{:016x}{:08x}", os::monotonic_ms()?, nonce).map_err(|_| os::TOO_LARGE)?;
        let (data, info) = paths(name.as_str())?;
        match os::create(info.as_str(), false) {
            Ok(()) => (),
            Err(os::EXISTS) => continue,
            Err(error) => return Err(error),
        }
        os::control::chmod(info.as_str(), 0o600)?;
        let fd = os::open(info.as_str(), os::OPEN_WRITE)?;
        let written =
            os::write_all(fd, encoded.as_str().as_bytes()).and_then(|_| os::storage_flush());
        let closed = os::close(fd);
        written.and(closed)?;
        os::println!(
            "trash: metadata durable {} node={} source={}",
            name.as_str(),
            record.node,
            source
        );
        os::rename_no_replace(source, data.as_str())?;
        os::storage_flush()?;
        if os::control::stat(data.as_str())?.node != record.node {
            return Err(os::INVALID);
        }
        os::println!("trash: moved {}", name.as_str());
        return Ok(());
    }
    Err(os::EXISTS)
}

fn validated(name: &str) -> os::Result<(Text<127>, Text<127>, TrashRecord)> {
    let (data, info) = paths(name)?;
    let record = read_record(info.as_str())?;
    if os::control::stat(data.as_str())?.node != record.node {
        return Err(os::INVALID);
    }
    Ok((data, info, record))
}

pub fn restore(name: &str) -> os::Result<()> {
    let (data, info, record) = validated(name)?;
    os::rename_no_replace(data.as_str(), record.original.as_str())?;
    os::storage_flush()?;
    os::unlink(info.as_str())?;
    os::storage_flush()
}
pub fn original(name: &str) -> os::Result<Text<127>> {
    Ok(validated(name)?.2.original)
}

fn walk(path: &str, deleting: bool, depth: usize, remaining: &mut usize) -> os::Result<()> {
    if depth > DEPTH_LIMIT || *remaining == 0 {
        return Err(os::TOO_LARGE);
    }
    *remaining -= 1;
    let stat = os::control::stat(path)?;
    if stat.kind == 1 {
        let mut index = 0;
        while let Some(entry) = os::read_dir(path, index)? {
            let child = child_path(path, os::name(&entry.name)?).map_err(|_| os::INVALID)?;
            walk(child.as_str(), deleting, depth + 1, remaining)?;
            if !deleting {
                index += 1;
            }
        }
    } else if stat.kind != 0 {
        return Err(os::INVALID);
    }
    if deleting {
        os::unlink(path)?;
    }
    Ok(())
}

pub fn empty() -> os::Result<()> {
    recover()?;
    let mut remaining = NODE_LIMIT;
    for index in 0..=ENTRY_LIMIT {
        let Some(entry) = os::read_dir(TRASH_FILES, index)? else {
            break;
        };
        if index == ENTRY_LIMIT {
            return Err(os::TOO_LARGE);
        }
        let (data, _, _) = validated(os::name(&entry.name)?)?;
        walk(data.as_str(), false, 0, &mut remaining)?;
    }
    remaining = NODE_LIMIT;
    for _ in 0..ENTRY_LIMIT {
        let Some(entry) = os::read_dir(TRASH_FILES, 0)? else {
            return os::storage_flush();
        };
        let (data, info, _) = validated(os::name(&entry.name)?)?;
        walk(data.as_str(), true, 0, &mut remaining)?;
        os::storage_flush()?;
        os::unlink(info.as_str())?;
        os::storage_flush()?;
    }
    if os::read_dir(TRASH_FILES, 0)?.is_some() {
        Err(os::TOO_LARGE)
    } else {
        os::storage_flush()
    }
}

pub fn delete_selected(name: &str) -> os::Result<()> {
    let (data, info, _) = validated(name)?;
    let mut remaining = NODE_LIMIT;
    walk(data.as_str(), false, 0, &mut remaining)?;
    remaining = NODE_LIMIT;
    walk(data.as_str(), true, 0, &mut remaining)?;
    os::storage_flush()?;
    os::unlink(info.as_str())?;
    os::storage_flush()
}

// Only discard journal records whose original inode is demonstrably still safe.
pub fn recover() -> os::Result<()> {
    ensure()?;
    let mut index = 0;
    let mut visited = 0;
    while let Some(entry) = os::read_dir(TRASH_INFO, index)? {
        visited += 1;
        if visited > ENTRY_LIMIT {
            return Err(os::TOO_LARGE);
        }
        let (data, info) = paths(os::name(&entry.name)?)?;
        let record = read_record(info.as_str())?;
        match os::control::stat(data.as_str()) {
            Ok(stat) if stat.node == record.node => index += 1,
            Ok(_) => return Err(os::INVALID),
            Err(os::NOT_FOUND) => {
                if os::control::stat(record.original.as_str())?.node != record.node {
                    return Err(os::INVALID);
                }
                os::unlink(info.as_str())?;
                os::storage_flush()?;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}
