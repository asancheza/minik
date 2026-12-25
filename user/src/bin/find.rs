#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);
struct Filters<'a> {
    pattern: Option<&'a str>,
    kind: Option<u64>,
    size: Option<&'a str>,
    min: usize,
    max: Option<usize>,
}
impl Filters<'_> {
    fn matches(&self, path: &str, kind: u64, size: u64, depth: usize) -> bool {
        if depth < self.min || self.kind.is_some_and(|k| k != kind) {
            return false;
        }
        let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
        if self
            .pattern
            .is_some_and(|p| !os::filetools::glob_match(p, name))
        {
            return false;
        }
        if let Some(text) = self.size {
            let number = text.trim_start_matches(['+', '-']).parse::<u64>().unwrap();
            return match text.as_bytes()[0] {
                b'+' => size > number,
                b'-' => size < number,
                _ => size == number,
            };
        }
        true
    }
}
fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "find: args");
    let mut words = args.split_whitespace().skip(1);
    let mut words = words.by_ref().peekable();
    let path = if words.peek().is_some_and(|s| !s.starts_with('-')) {
        words.next().unwrap()
    } else {
        "."
    };
    let mut filters = Filters {
        pattern: None,
        kind: None,
        size: None,
        min: 0,
        max: None,
    };
    while let Some(option) = words.next() {
        let Some(value) = words.next() else {
            os::eprintln!("find: missing filter value");
            return 2;
        };
        let valid = match option {
            "-name" if filters.pattern.is_none() => {
                filters.pattern = Some(value);
                true
            }
            "-type" if filters.kind.is_none() && ["f", "d"].contains(&value) => {
                filters.kind = Some(u64::from(value == "d"));
                true
            }
            "-size" if filters.size.is_none() => {
                let digits = value.strip_prefix(['+', '-']).unwrap_or(value);
                if !digits.is_empty()
                    && digits.bytes().all(|b| b.is_ascii_digit())
                    && digits.parse::<u64>().is_ok()
                {
                    filters.size = Some(value);
                    true
                } else {
                    false
                }
            }
            "-mindepth" | "-maxdepth" => match value.parse::<usize>() {
                Ok(n) if n <= 16 => {
                    if option == "-mindepth" {
                        filters.min = n;
                    } else {
                        filters.max = Some(n);
                    }
                    true
                }
                _ => false,
            },
            _ => false,
        };
        if !valid {
            os::eprintln!("usage: find [PATH] [-name GLOB] [-type f|d] [-size [+|-]BYTES] [-mindepth N] [-maxdepth N] (N <= 16)");
            return 2;
        }
    }
    let mut paths = [[0u8; os::MAX_PATH]; 17];
    let mut lengths = [0usize; 17];
    let mut indices = [0usize; 17];
    if path.len() > os::MAX_PATH {
        os::eprintln!("find: path overflow");
        return 1;
    }
    paths[0][..path.len()].copy_from_slice(path.as_bytes());
    lengths[0] = path.len();
    let stat = os::require(os::control::stat(path), "find: stat");
    if filters.matches(path, stat.kind, stat.size, 0) {
        os::println!("{}", path);
    }
    if stat.kind != 1 || filters.max == Some(0) {
        return 0;
    }
    let mut depth = 0;
    let mut visited = 1;
    loop {
        let path = os::require(
            core::str::from_utf8(&paths[depth][..lengths[depth]]).map_err(|_| os::INVALID),
            "find: path",
        );
        match os::require(os::read_dir(path, indices[depth]), "find: read directory") {
            None => {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
            Some(entry) => {
                indices[depth] += 1;
                visited += 1;
                if visited > 128 {
                    os::eprintln!("find: 128-node traversal limit");
                    return 1;
                }
                let name = os::require(os::name(&entry.name), "find: name");
                let mut next = [0; os::MAX_PATH];
                let child = os::require(
                    os::filetools::joined(path, name, &mut next),
                    "find: path overflow",
                );
                let stat = os::require(os::control::stat(child), "find: stat");
                if filters.matches(child, stat.kind, stat.size, depth + 1) {
                    os::println!("{}", child);
                }
                if stat.kind == 1 && filters.max.is_none_or(|m| depth + 1 < m) {
                    if depth == 16 {
                        os::eprintln!("find: depth limit 16");
                        return 1;
                    }
                    let length = child.len();
                    depth += 1;
                    paths[depth] = next;
                    lengths[depth] = length;
                    indices[depth] = 0;
                }
            }
        }
    }
    0
}
