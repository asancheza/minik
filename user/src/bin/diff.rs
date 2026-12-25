#![no_std]
#![no_main]
use core::fmt::Write;
use minik_user as os;
os::entry!(main);
fn output(arguments: core::fmt::Arguments<'_>) -> os::Result<()> {
    let mut buffer = os::buffer::Buffer::<128>::default();
    buffer.write_fmt(arguments).map_err(|_| os::TOO_LARGE)?;
    os::write_all(1, buffer.bytes())
}
fn show(prefix: &str, bytes: &[u8]) -> os::Result<()> {
    os::write_all(1, prefix.as_bytes())?;
    let mut buffer = os::buffer::Buffer::<256>::default();
    for &byte in bytes {
        if buffer.bytes().len() + 4 > 256 {
            os::write_all(1, buffer.bytes())?;
            buffer.clear();
        }
        match byte {
            b'\n' | b'\t' | 0x20..=0x7e => buffer.write_char(byte as char),
            _ => write!(buffer, "\\x{:02x}", byte),
        }
        .map_err(|_| os::TOO_LARGE)?;
    }
    os::write_all(1, buffer.bytes())?;
    if !bytes.ends_with(b"\n") {
        os::write_all(1, b"\n\\ No newline at end of file\n")?;
    }
    Ok(())
}
fn compare_text(a: &str, b: &str) -> os::Result<bool> {
    let mut left = os::filetools::Lines::open(a)?;
    let mut right = os::filetools::Lines::open(b)?;
    let mut x = [0; os::filetools::STREAM];
    let mut y = [0; os::filetools::STREAM];
    let mut different = false;
    let mut line = 1;
    loop {
        let l = left.next(&mut x)?;
        let r = right.next(&mut y)?;
        if l == 0 && r == 0 {
            break;
        }
        if x[..l] != y[..r] {
            output(format_args!("different: line {}\n", line))?;
            if l != 0 {
                show("< ", &x[..l])?;
            }
            if r != 0 {
                show("> ", &y[..r])?;
            }
            different = true;
        }
        line += 1;
    }
    left.close()?;
    right.close()?;
    Ok(different)
}
fn compare(a: &str, b: &str) -> os::Result<bool> {
    let left = os::open(a, os::OPEN_READ)?;
    let right = os::open(b, os::OPEN_READ)?;
    let l = os::filetools::regular(left)?;
    let r = os::filetools::regular(right)?;
    let mut x = [0; 512];
    let mut y = [0; 512];
    let mut offset = 0;
    let mut line = 1;
    while offset < l.size.min(r.size) as usize {
        let n = x.len().min(l.size.min(r.size) as usize - offset);
        os::filetools::read_exact(left, &mut x[..n])?;
        os::filetools::read_exact(right, &mut y[..n])?;
        for i in 0..n {
            if x[i] != y[i] {
                output(format_args!(
                    "different: byte {} line {}: {:02x} != {:02x}\n",
                    offset + i + 1,
                    line,
                    x[i],
                    y[i]
                ))?;
                return Ok(true);
            }
            if x[i] == b'\n' {
                line += 1;
            }
        }
        offset += n;
    }
    if l.size != r.size {
        output(format_args!(
            "different: EOF at byte {} (sizes {} != {})\n",
            offset + 1,
            l.size,
            r.size
        ))?;
        return Ok(true);
    }
    os::close(left)?;
    os::close(right)?;
    Ok(false)
}
fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "diff: args");
    let mut words = args.split_whitespace().skip(1);
    let first = words.next();
    let text = first == Some("-t");
    let a = if text { words.next() } else { first };
    let (Some(a), Some(b), None) = (a, words.next(), words.next()) else {
        os::eprintln!("usage: diff [-t] FILE FILE (byte or paired-line differences)");
        return 2;
    };
    match if text {
        compare_text(a, b)
    } else {
        compare(a, b)
    } {
        Ok(false) => 0,
        Ok(true) => 1,
        Err(e) => {
            os::eprintln!("diff: {}", os::error_message(e));
            2
        }
    }
}
