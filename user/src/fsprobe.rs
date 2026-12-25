use super::check;
use minik_user::{self as os, control as ctl};

fn get<T>(value: os::Result<T>) -> T {
    os::require(value, "probe: filesystem")
}

fn resources() -> (u64, u64, u64, u64) {
    let group = get(ctl::group_info(0));
    (
        get(os::memory_info()).free_pages,
        group.pages,
        group.tasks,
        group.processes,
    )
}

fn contents(fd: u64, expected: &[u8]) {
    get(os::seek(fd, 0, 0));
    let mut bytes = [0; 64];
    check(
        get(os::read(fd, &mut bytes)) == expected.len(),
        "file length",
    );
    check(
        &bytes[..expected.len()] == expected,
        "file identity/content",
    );
}

pub fn progress() {
    get(os::create("/tmp/fs-progress", true));
    let fd = get(os::open(
        "/tmp/fs-progress/file",
        os::OPEN_CREATE | os::OPEN_READ | os::OPEN_WRITE,
    ));
    get(os::write_all(fd, b"independent"));
    contents(fd, b"independent");
    check(
        get(ctl::stat("/tmp/fs-progress/file")).size == 11,
        "RAM stat bypasses disk",
    );
    check(
        get(os::file_limit("/tmp/fs-progress/file")) == 4096,
        "RAM capacity bypasses disk",
    );
    check(
        get(os::read_dir("/tmp/fs-progress", 0)).is_some(),
        "RAM readdir bypasses disk",
    );
    let mut bytes = [0; 32];
    check(
        get(os::read_file("/tmp/fs-progress/file", &mut bytes)) == 11,
        "RAM path read bypasses disk",
    );
    get(os::write_file("/tmp/fs-progress/file", b"path-write"));
    get(os::rename(
        "/tmp/fs-progress/file",
        "/tmp/fs-progress/moved",
    ));
    get(os::unlink("/tmp/fs-progress/moved"));
    contents(fd, b"path-write");
    get(os::close(fd));
    get(os::unlink("/tmp/fs-progress"));
    for command in ["probe child", "/bin/probe child"] {
        let child = get(os::spawn(command));
        check(get(os::wait(child)) == 37, "embedded spawn bypasses disk");
    }
    os::println!("probe: absolute RAMFS/open/read/write/stat/readdir/rename/unlink/spawn progress with disk cwd");
}

pub fn run(args: &str) -> i32 {
    match args.split_whitespace().nth(1) {
        Some("fs-cwd-child") => {
            let mut cwd = [0; os::MAX_PATH];
            check(
                get(os::getcwd(&mut cwd)).ends_with("/moved"),
                "inherited cwd",
            );
            check(get(ctl::stat("child")).kind == 0, "relative child path");
            return 0;
        }
        Some("fs-permissions") => {
            get(os::create("/tmp/guard", true));
            get(os::create("/tmp/guard/secret", false));
            get(ctl::chmod("/tmp/guard", 0o700));
            get(os::chdir("/tmp"));
            get(ctl::set_identity(1000, 1000));
            check(
                os::chdir("guard/..") == Err(os::PERMISSION),
                "dotdot ancestor DAC",
            );
            check(
                os::unlink("guard/secret") == Err(os::PERMISSION),
                "parent DAC",
            );
            check(
                os::rename("guard", "/etc/guard") == Err(os::PERMISSION),
                "rename parent DAC",
            );
            check(os::chdir("guard") == Err(os::PERMISSION), "cwd search DAC");
            os::println!("probe: filesystem ancestor DAC OK");
            return 0;
        }
        Some("fs-rename") => {
            get(os::rename("/data/old", "/data/new"));
            return 0;
        }
        Some("fs-unlink") => {
            get(os::unlink("/data/old"));
            return 0;
        }
        _ => {}
    }
    let baseline = resources();
    let persistent = args.split_whitespace().nth(1) == Some("fs-disk");
    let root = if persistent { "/data" } else { "/tmp" };
    get(os::chdir(root));
    get(os::create("work", true));
    get(os::chdir("work"));
    let old = get(os::open(
        "old",
        os::OPEN_CREATE | os::OPEN_READ | os::OPEN_WRITE,
    ));
    get(os::write_all(old, b"old-content"));
    let destination = get(os::open(
        "new",
        os::OPEN_CREATE | os::OPEN_READ | os::OPEN_WRITE,
    ));
    get(os::write_all(destination, b"destination"));
    let old_node = get(ctl::fstat(old)).node;
    let destination_node = get(ctl::fstat(destination)).node;
    let duplicate = get(os::dup2(destination, 9));
    get(os::rename("old", "new"));
    check(
        ctl::stat("old").err() == Some(os::NOT_FOUND),
        "old name removed",
    );
    check(
        get(ctl::stat("new")).node == old_node,
        "rename keeps source identity",
    );
    check(
        get(ctl::fstat(destination)).node == destination_node,
        "replacement FD identity",
    );
    contents(old, b"old-content");
    contents(destination, b"destination");
    get(os::close(destination));
    contents(duplicate, b"destination");
    get(os::unlink("new"));
    check(
        ctl::stat("new").err() == Some(os::NOT_FOUND),
        "unlink name removed",
    );
    contents(old, b"old-content");
    get(os::seek(old, 0, 0));
    get(os::write_all(old, b"FD!"));
    contents(old, b"FD!-content");
    let replacement = get(os::open("new", os::OPEN_CREATE | os::OPEN_WRITE));
    let replacement_node = get(ctl::fstat(replacement)).node;
    check(
        replacement_node != old_node && replacement_node != destination_node,
        "pinned slots not reused",
    );
    get(os::close(replacement));
    get(os::unlink("new"));
    get(os::close(old));
    get(os::close(duplicate));
    get(os::create("dir", true));
    get(os::create("dir/child", false));
    check(
        os::unlink("dir") == Err(os::NOT_EMPTY),
        "nonempty directory",
    );
    get(os::rename("dir", "moved"));
    get(os::chdir("moved"));
    let mut cwd = [0; os::MAX_PATH];
    check(
        get(os::getcwd(&mut cwd)).ends_with("/work/moved"),
        "directory rename cwd",
    );
    check(
        os::getcwd(&mut [0; 1]) == Err(os::TOO_LARGE),
        "cwd buffer bounds",
    );
    check(
        os::unlink(".") == Err(os::NOT_EMPTY),
        "cwd nonempty rejection",
    );
    let child = get(os::spawn("probe fs-cwd-child"));
    check(get(os::wait(child)) == 0, "child cwd");
    get(os::unlink("child"));
    check(os::unlink(".") == Err(os::BUSY), "cwd lease");
    get(os::create("../empty", true));
    check(
        os::rename("../empty", ".") == Err(os::BUSY),
        "replacement cwd lease",
    );
    get(os::unlink("../empty"));
    get(os::chdir(".."));
    get(os::rename("moved", "again"));
    get(os::chdir("again"));
    get(os::rename("../again", "../renamed"));
    check(
        get(os::getcwd(&mut cwd)).ends_with("/renamed"),
        "live cwd follows rename",
    );
    get(os::chdir(".."));
    get(os::unlink("renamed"));
    get(os::create("a", true));
    get(os::create("a/b", true));
    check(
        os::rename("a", "a/b/c") == Err(os::INVALID),
        "directory cycle rejected",
    );
    get(os::create("file", false));
    check(
        os::rename("file", "a") == Err(os::IS_DIR),
        "file/directory replacement",
    );
    check(
        os::rename("a", "file") == Err(os::NOT_DIR),
        "directory/file replacement",
    );
    get(os::create("later", true));
    get(os::rename("a/b", "later/b"));
    check(get(ctl::stat("later/b")).kind == 1, "later-slot parent");
    get(os::rename("later/b", "a/b"));
    get(os::unlink("later"));
    check(
        os::rename("file", "/bin/file")
            == if persistent {
                Err(os::CROSS_DEVICE)
            } else {
                Ok(())
            },
        "mount boundary",
    );
    if !persistent {
        get(os::unlink("/bin/file"));
    } else {
        get(os::unlink("file"));
    }
    get(os::unlink("a/b"));
    get(os::unlink("a"));
    const LONG: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const NESTED: &str = "x/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const LEAF: &str = "x/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    get(os::create("x", true));
    get(os::create(NESTED, true));
    get(os::create(LEAF, false));
    check(
        os::rename("x", LONG) == Err(os::TOO_LARGE),
        "subtree path bound",
    );
    check(
        get(ctl::stat(LEAF)).kind == 0,
        "failed rename leaves subtree",
    );
    get(os::unlink(LEAF));
    get(os::unlink(NESTED));
    get(os::unlink("x"));
    for _ in 0..80 {
        let fd = get(os::open(
            "reuse",
            os::OPEN_CREATE | os::OPEN_READ | os::OPEN_WRITE,
        ));
        check(get(ctl::fstat(fd)).size == 0, "reused node cleared");
        get(os::write_all(fd, b"cycle"));
        get(os::unlink("reuse"));
        contents(fd, b"cycle");
        get(os::close(fd));
    }
    get(os::chdir(".."));
    get(os::unlink("work"));
    get(os::chdir("/"));
    check(resources() == baseline, "filesystem resource baseline");
    os::println!("probe: filesystem rename/unlink/cwd/leases/resources OK");
    0
}
