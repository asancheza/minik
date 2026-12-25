#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);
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
                os::println!(
                    "different: byte {} line {}: {:02x} != {:02x}",
                    offset + i + 1,
                    line,
                    x[i],
                    y[i]
                );
                return Ok(true);
            }
            if x[i] == b'\n' {
                line += 1;
            }
        }
        offset += n;
    }
    if l.size != r.size {
        os::println!(
            "different: EOF at byte {} (sizes {} != {})",
            offset + 1,
            l.size,
            r.size
        );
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
    let (Some(a), Some(b), None) = (words.next(), words.next(), words.next()) else {
        os::eprintln!("usage: diff FILE FILE (first byte difference)");
        return 2;
    };
    match compare(a, b) {
        Ok(false) => 0,
        Ok(true) => 1,
        Err(e) => {
            os::eprintln!("diff: {}", os::error_message(e));
            2
        }
    }
}
