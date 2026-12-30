#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

const USAGE: &str = "usage: ls [-laAhSr1d] [--] [PATH...]\n  -l real type/mode/uid/gid/size; -a/-A dot names; -h IEC sizes\n  -S size descending (name ties); -r reverse; -1 names only; -d list directory operands\n  --all --almost-all --human-readable --reverse --directory --sort=name|size\n  Default /, bytewise name order. At most 128 entries; no invented dates or link counts.";

#[derive(Default)]
struct Options {
    long: bool,
    all: bool,
    human: bool,
    size: bool,
    reverse: bool,
    names: bool,
    directory: bool,
}

fn size(value: u64, human: bool) {
    if !human {
        os::print!("{}", value);
        return;
    }
    let units = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];
    let (mut unit, mut index) = (1, 0);
    while index + 1 < units.len() && value / unit >= 1024 {
        unit *= 1024;
        index += 1;
    }
    if index == 0 {
        os::print!("{}B", value);
    } else {
        os::print!(
            "{}.{}{}",
            value / unit,
            (value % unit) * 10 / unit,
            units[index]
        );
    }
}

fn display(label: &str, stat: os::FileStat, options: &Options) {
    if options.long {
        os::print!(
            "{} {:04o} {} {} ",
            if stat.kind == 1 { "d" } else { "-" },
            stat.mode,
            stat.uid,
            stat.gid
        );
        size(stat.size, options.human);
        os::print!(" ");
    }
    os::terminal::print_safe(label.as_bytes());
    if stat.kind == 1 {
        os::print!("/");
    }
    if !options.long && !options.names {
        os::print!("  ");
        size(stat.size, options.human);
    }
    os::println!();
}

fn list(path: &str, options: &Options, heading: bool) -> os::Result<()> {
    let stat = os::control::stat(path)?;
    if stat.kind != 1 || options.directory {
        display(path, stat, options);
        return Ok(());
    }
    let mut entries = [os::DirectoryEntry::EMPTY; 128];
    let (mut count, mut index) = (0, 0);
    while let Some(entry) = os::read_dir(path, index)? {
        index += 1;
        let name = os::name(&entry.name)?;
        if !options.all && name.starts_with('.') {
            continue;
        }
        if count == entries.len() {
            return Err(os::TOO_LARGE);
        }
        entries[count] = entry;
        count += 1;
    }
    entries[..count].sort_unstable_by(|a, b| {
        let order = if options.size {
            b.size.cmp(&a.size).then_with(|| a.name.cmp(&b.name))
        } else {
            a.name.cmp(&b.name)
        };
        if options.reverse {
            order.reverse()
        } else {
            order
        }
    });
    if heading {
        os::terminal::print_safe(path.as_bytes());
        os::println!(":");
    }
    let parent = os::filetools::Path::new(path)?;
    for entry in &entries[..count] {
        let name = os::name(&entry.name)?;
        let stat = if options.long {
            os::control::stat(parent.child(name)?.text())?
        } else {
            os::FileStat {
                kind: entry.kind,
                size: entry.size,
                ..os::FileStat::default()
            }
        };
        display(name, stat, options);
    }
    Ok(())
}

fn main() -> i32 {
    let argv = os::require(os::arguments::argv(), "ls: argv");
    let mut parts = argv.iter().skip(1).peekable();
    let mut options = Options::default();
    while let Some(&part) = parts.peek() {
        if part == "--help" {
            os::println!("{}", USAGE);
            return 0;
        }
        if part == "--" {
            parts.next();
            break;
        }
        if !part.starts_with('-') || part == "-" {
            break;
        }
        parts.next();
        match part {
            "--all" | "--almost-all" => {
                options.all = true;
                continue;
            }
            "--human-readable" => {
                options.human = true;
                continue;
            }
            "--reverse" => {
                options.reverse = true;
                continue;
            }
            "--directory" => {
                options.directory = true;
                continue;
            }
            "--sort=name" => {
                options.size = false;
                continue;
            }
            "--sort=size" => {
                options.size = true;
                continue;
            }
            _ => {}
        }
        for flag in part[1..].bytes() {
            match flag {
                b'l' => options.long = true,
                b'a' | b'A' => options.all = true,
                b'h' => options.human = true,
                b'S' => options.size = true,
                b'r' => options.reverse = true,
                b'1' => options.names = true,
                b'd' => options.directory = true,
                _ => {
                    os::eprintln!("ls: unknown option\n{}", USAGE);
                    return 2;
                }
            }
        }
    }
    let mut paths = [""; os::MAX_ARGC];
    let mut count = 0;
    for part in parts {
        paths[count] = part;
        count += 1;
    }
    if count == 0 {
        paths[0] = "/";
        count = 1;
    }
    let mut status = 0;
    for path in &paths[..count] {
        if let Err(error) = list(path, &options, count > 1) {
            os::eprintln!("ls: {}", os::error_message(error));
            status = 1;
        }
    }
    status
}
