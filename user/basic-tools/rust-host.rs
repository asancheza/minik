/* Host-only boundary tests for the actual du traversal and df reporting code. */
pub use minik_abi::*;
pub type Result<T> = core::result::Result<T, i64>;
use crate as os;
use std::sync::Mutex;
static OUTPUT: Mutex<Vec<u8>> = Mutex::new(Vec::new());
static WRITE_ERROR: Mutex<Option<i64>> = Mutex::new(None);
static STORAGE: Mutex<StorageInfo> = Mutex::new(StorageInfo {
    sectors: 100,
    mounted: 1,
    readonly: 0,
    used_nodes: 2,
    total_nodes: 32,
    file_capacity: 2097152,
    generation: 7,
    error: 0,
});
#[macro_export]
macro_rules! host_println {
    ($($arg:tt)*) => {
        $crate::write_all(1, format!("{}\n", format_args!($($arg)*)).as_bytes()).unwrap()
    };
}
pub use host_println as println;
pub use host_println as eprintln;
pub fn write_all(_: u64, bytes: &[u8]) -> Result<()> {
    if let Some(error) = *WRITE_ERROR.lock().unwrap() {
        return Err(error);
    }
    OUTPUT.lock().unwrap().extend_from_slice(bytes);
    Ok(())
}
pub fn require<T>(value: Result<T>, _: &str) -> T {
    value.unwrap()
}
pub fn argv() -> Result<ArgVector> {
    let mut args = ArgVector::EMPTY;
    args.push("df", MAX_ARGC)?;
    Ok(args)
}
pub fn storage_info() -> Result<StorageInfo> {
    Ok(*STORAGE.lock().unwrap())
}
pub fn error_message(_: i64) -> &'static str {
    "native error"
}
pub mod control {
    use super::*;
    use std::os::unix::fs::MetadataExt;
    pub fn stat(path: &str) -> Result<FileStat> {
        let meta = std::fs::metadata(path).map_err(|_| NOT_FOUND)?;
        Ok(FileStat {
            node: meta.ino(),
            size: meta.len(),
            kind: u64::from(meta.is_dir()),
            uid: meta.uid(),
            gid: meta.gid(),
            mode: u64::from(meta.mode()),
        })
    }
}
pub fn read_dir(path: &str, index: usize) -> Result<Option<DirectoryEntry>> {
    let mut entries = std::fs::read_dir(path)
        .map_err(|_| NOT_FOUND)?
        .collect::<std::io::Result<Vec<_>>>()
        .map_err(|_| INVALID)?;
    entries.sort_by_key(|e| e.file_name());
    let Some(entry) = entries.get(index) else {
        return Ok(None);
    };
    let name = entry.file_name().into_string().map_err(|_| INVALID)?;
    if name.len() > 47 {
        return Err(TOO_LARGE);
    }
    let mut record = DirectoryEntry::EMPTY;
    record.name[..name.len()].copy_from_slice(name.as_bytes());
    Ok(Some(record))
}
pub fn name(bytes: &[u8]) -> Result<&str> {
    let length = bytes.iter().position(|&b| b == 0).ok_or(INVALID)?;
    core::str::from_utf8(&bytes[..length]).map_err(|_| INVALID)
}

#[test]
fn actual_storage_algorithms() {
    let root = std::path::PathBuf::from(std::env::var("BASIC_RUST_FIXTURES").unwrap());
    std::fs::create_dir(&root).unwrap();
    let tree = root.join("tree");
    std::fs::create_dir(&tree).unwrap();
    std::fs::write(tree.join("a"), b"123").unwrap();
    std::fs::create_dir(tree.join("dir")).unwrap();
    std::fs::write(tree.join("dir/b"), b"12345").unwrap();
    measure(tree.to_str().unwrap(), false, true).unwrap();
    let summary = String::from_utf8(OUTPUT.lock().unwrap().clone()).unwrap();
    assert_eq!(summary, format!("8 logical-bytes\t{}\n", tree.display()));
    OUTPUT.lock().unwrap().clear();
    measure(tree.to_str().unwrap(), true, false).unwrap();
    let full = String::from_utf8(OUTPUT.lock().unwrap().clone()).unwrap();
    assert!(full.contains("3 logical-bytes\t"));
    assert!(full.contains("5 logical-bytes\t"));
    assert!(full.contains(&format!("8 logical-bytes\t{}\n", tree.display())));
    OUTPUT.lock().unwrap().clear();
    let empty = root.join("empty");
    std::fs::create_dir(&empty).unwrap();
    measure(empty.to_str().unwrap(), false, true).unwrap();
    assert!(OUTPUT.lock().unwrap().starts_with(b"0 logical-bytes\t"));
    *WRITE_ERROR.lock().unwrap() = Some(BROKEN_PIPE);
    assert_eq!(
        measure(empty.to_str().unwrap(), false, true),
        Err(BROKEN_PIPE)
    );
    *WRITE_ERROR.lock().unwrap() = None;
    assert_eq!(
        measure(root.join("missing").to_str().unwrap(), false, true),
        Err(NOT_FOUND)
    );
    let wide = root.join("wide");
    std::fs::create_dir(&wide).unwrap();
    for i in 0..128 {
        std::fs::write(wide.join(format!("f{i}")), b"").unwrap();
    }
    assert_eq!(measure(wide.to_str().unwrap(), false, true), Err(TOO_LARGE));
    let deep = root.join("deep");
    std::fs::create_dir(&deep).unwrap();
    let mut path = deep.clone();
    for _ in 0..17 {
        path = path.join("d");
        std::fs::create_dir(&path).unwrap();
    }
    assert_eq!(measure(deep.to_str().unwrap(), false, true), Err(TOO_LARGE));
    OUTPUT.lock().unwrap().clear();
    assert_eq!(df_main(), 0);
    let text = String::from_utf8(OUTPUT.lock().unwrap().clone()).unwrap();
    assert!(text.contains("used_nodes=2 total_nodes=32 file_capacity=2097152"));
    assert!(text.contains("available_node_slots=30"));
    assert!(!text.contains("4194304"));
    STORAGE.lock().unwrap().used_nodes = 33;
    assert_eq!(df_main(), 1);
    STORAGE.lock().unwrap().used_nodes = 2;
    STORAGE.lock().unwrap().mounted = 0;
    assert_eq!(df_main(), 1);
    STORAGE.lock().unwrap().mounted = 1;
    STORAGE.lock().unwrap().error = INVALID;
    assert_eq!(df_main(), 1);
}
