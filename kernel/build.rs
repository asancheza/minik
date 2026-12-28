use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo OUT_DIR"));
    let status = Command::new("make")
        .args(["-s", "-C", "../user/darwin"])
        .arg(format!("OUT={}", out.display()))
        .status()
        .expect("build the freestanding Darwin runtime");
    assert!(status.success(), "Darwin runtime build failed");
    let symbols = Command::new("x86_64-linux-gnu-nm")
        .arg("--defined-only")
        .arg(out.join("darwin-runtime.elf"))
        .output()
        .expect("read Darwin runtime symbols");
    assert!(
        symbols.status.success(),
        "Darwin runtime symbol read failed"
    );
    let symbols = String::from_utf8(symbols.stdout).expect("ASCII runtime symbols");
    let address = |name: &str| {
        symbols
            .lines()
            .find_map(|line| {
                let words: Vec<_> = line.split_whitespace().collect();
                (words.len() == 3 && words[2] == name)
                    .then(|| u64::from_str_radix(words[0], 16).expect("symbol address"))
            })
            .unwrap_or_else(|| panic!("missing runtime symbol {name}"))
    };
    let mut exports = format!("pub const ENTRY: u64 = {:#x};\n", address("_minik_start"));
    exports.push_str("pub const EXPORTS: &[(&str, u64)] = &[\n");
    let manifest =
        fs::read_to_string("../user/darwin/exports.txt").expect("Darwin exports manifest");
    let mut names = std::collections::BTreeSet::new();
    for line in manifest
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
    {
        let fields: Vec<_> = line.split_whitespace().collect();
        assert_eq!(fields.len(), 2, "invalid Darwin export: {line}");
        let (name, symbol) = (fields[0], fields[1]);
        assert!(names.insert(name), "duplicate Darwin export: {name}");
        exports.push_str(&format!("({name:?}, {:#x}),\n", address(symbol)));
    }
    exports.push_str("];\n");
    fs::write(out.join("darwin-exports.rs"), exports).expect("write runtime exports");
    println!("cargo:rerun-if-changed=../user/darwin");
    println!("cargo:rerun-if-changed=../user/c");
}
