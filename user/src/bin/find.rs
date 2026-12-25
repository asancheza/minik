#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);
fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "find: args");
    let mut words = args.split_whitespace().skip(1);
    let path = words.next().unwrap_or(".");
    if words.next().is_some() {
        os::eprintln!("usage: find [PATH]");
        return 2;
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
    os::println!("{}", path);
    if os::require(os::control::stat(path), "find: stat").kind != 1 {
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
                os::println!("{}", child);
                if entry.kind == 1 {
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
