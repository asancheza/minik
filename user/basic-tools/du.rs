#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn report(total: u64, path: &str) -> os::Result<()> {
    // The filesystem supplies logical lengths, not allocated block counts.
    use core::fmt::Write;
    let mut output = os::buffer::Buffer::<192>::default();
    writeln!(output, "{} logical-bytes\t{}", total, path).map_err(|_| os::TOO_LARGE)?;
    os::write_all(1, output.bytes())
}

fn measure(root: &str, all: bool, summary: bool) -> os::Result<()> {
    let mut paths = [os::filetools::Path::EMPTY; 17];
    let mut indices = [0; 17];
    let mut totals = [0u64; 17];
    let mut directories = [0u64; 17];
    let mut nodes = [0u64; 128];
    let mut visited = 1;
    paths[0] = os::filetools::Path::new(root)?;
    let st = os::control::stat(root)?;
    nodes[0] = st.node;
    directories[0] = st.node;
    if st.kind == 0 {
        return report(st.size, root);
    }
    if st.kind != 1 {
        return Err(os::INVALID);
    }
    let mut depth = 0;
    loop {
        let path = paths[depth];
        match os::read_dir(path.text(), indices[depth])? {
            None => {
                let current = os::control::stat(path.text())?;
                if current.kind != 1 || current.node != directories[depth] {
                    return Err(os::INVALID);
                }
                if !summary || depth == 0 {
                    report(totals[depth], path.text())?;
                }
                if depth == 0 {
                    return Ok(());
                }
                let value = totals[depth];
                depth -= 1;
                totals[depth] = totals[depth].checked_add(value).ok_or(os::TOO_LARGE)?;
            }
            Some(entry) => {
                indices[depth] += 1;
                if visited == nodes.len() {
                    return Err(os::TOO_LARGE);
                }
                let child = path.child(os::name(&entry.name)?)?;
                let stat = os::control::stat(child.text())?;
                if nodes[..visited].contains(&stat.node) {
                    return Err(os::EXISTS);
                }
                nodes[visited] = stat.node;
                visited += 1;
                if stat.kind == 1 {
                    if depth == 16 {
                        return Err(os::TOO_LARGE);
                    }
                    depth += 1;
                    paths[depth] = child;
                    directories[depth] = stat.node;
                    indices[depth] = 0;
                    totals[depth] = 0;
                } else if stat.kind == 0 {
                    totals[depth] = totals[depth].checked_add(stat.size).ok_or(os::TOO_LARGE)?;
                    if all && !summary {
                        report(stat.size, child.text())?;
                    }
                } else {
                    return Err(os::INVALID);
                }
            }
        }
    }
}

fn main() -> i32 {
    let args = os::require(os::argv(), "du: args");
    let mut words = args.iter().skip(1).peekable();
    let (mut all, mut summary) = (false, false);
    while let Some(&word) = words.peek() {
        match word {
            "-a" => all = true,
            "-s" => summary = true,
            "--" => {
                words.next();
                break;
            }
            s if s.starts_with('-') => {
                os::eprintln!("usage: du [-a|-s] [--] [PATH ...] (logical bytes; depth <=16, nodes <=128 per operand)");
                return 2;
            }
            _ => break,
        }
        words.next();
    }
    if all && summary {
        os::eprintln!("du: -a and -s are mutually exclusive");
        return 2;
    }
    let mut status = 0;
    if words.peek().is_none() {
        if let Err(error) = measure(".", all, summary) {
            os::eprintln!("du: .: {}", os::error_message(error));
            status = 1;
        }
    } else {
        for path in words {
            if let Err(error) = measure(path, all, summary) {
                os::eprintln!("du: {}: {}", path, os::error_message(error));
                status = 1;
            }
        }
    }
    status
}
