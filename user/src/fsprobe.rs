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

fn await_name(path: &str) {
    let deadline = get(os::monotonic_ms()) + 5000;
    loop {
        match ctl::stat(path) {
            Ok(_) => return,
            Err(os::NOT_FOUND) => {}
            Err(error) => os::fail("probe: contender barrier", error),
        }
        check(get(os::monotonic_ms()) < deadline, "contender barrier timeout");
        get(os::thread::sleep_ms(1));
    }
}

fn no_replace() {
    let source = get(os::open(
        "nr-source", os::OPEN_CREATE | os::OPEN_READ | os::OPEN_WRITE,
    ));
    let target = get(os::open(
        "nr-target", os::OPEN_CREATE | os::OPEN_READ | os::OPEN_WRITE,
    ));
    get(os::write_all(source, b"source"));
    get(os::write_all(target, b"target"));
    get(ctl::chmod("nr-source", 0o640));
    get(ctl::chmod("nr-target", 0o600));
    let source_stat = get(ctl::stat("nr-source"));
    let target_stat = get(ctl::stat("nr-target"));
    check(os::rename_no_replace("nr-source", "nr-target") == Err(os::EXISTS),
          "no-replace occupied target");
    check(os::rename_no_replace("nr-source", "nr-source") == Err(os::EXISTS),
          "no-replace identical name");
    for (path, before) in [("nr-source", source_stat), ("nr-target", target_stat)] {
        let after = get(ctl::stat(path));
        check(after.node == before.node && after.size == before.size
              && after.uid == before.uid && after.gid == before.gid && after.mode == before.mode,
              "no-replace collision preserves identity/data/permissions");
    }
    contents(source, b"source");
    contents(target, b"target");
    check(os::rename_no_replace("", "nr-other") == Err(os::INVALID),
          "no-replace empty source");
    check(os::rename_no_replace("nr-source", "") == Err(os::INVALID),
          "no-replace empty destination");
    check(os::rename_no_replace("nr-missing", "nr-moved") == Err(os::NOT_FOUND),
          "no-replace missing source");
    get(os::rename_no_replace("nr-source", "nr-moved"));
    check(ctl::stat("nr-source").err() == Some(os::NOT_FOUND), "no-replace move");
    check(get(ctl::stat("nr-moved")).node == source_stat.node, "no-replace moved identity");
    get(os::rename_no_replace("nr-moved", "nr-source"));
    contents(source, b"source");
    get(os::close(source));
    get(os::close(target));
    get(os::unlink("nr-source"));
    get(os::unlink("nr-target"));
    get(os::create("nr-dir", true));
    get(os::create("nr-other", true));
    get(os::create("nr-other/child", false));
    check(os::rename_no_replace("nr-dir", "nr-other") == Err(os::EXISTS),
          "no-replace nonempty directory");
    let directory_node = get(ctl::stat("nr-dir")).node;
    get(os::rename_no_replace("nr-dir", "nr-moved"));
    check(get(ctl::stat("nr-moved")).node == directory_node, "no-replace directory identity");
    get(os::rename_no_replace("nr-moved", "nr-dir"));
    get(os::unlink("nr-dir"));
    get(os::unlink("nr-other/child"));
    get(os::unlink("nr-other"));
    for (name, bytes) in [("nr-a", b"A"), ("nr-b", b"B")] {
        let fd = get(os::open(name, os::OPEN_CREATE | os::OPEN_WRITE));
        get(os::write_all(fd, bytes));
        get(os::close(fd));
    }
    let first = get(os::spawn("probe fs-no-replace-child nr-a"));
    let second = get(os::spawn("probe fs-no-replace-child nr-b"));
    await_name("nr-a-ready");
    await_name("nr-b-ready");
    get(os::create("nr-go", false));
    let a = get(os::wait(first));
    let b = get(os::wait(second));
    check((a == 0 && b == 1) || (a == 1 && b == 0), "one no-replace contender wins");
    let winner = get(os::open("nr-winner", os::OPEN_READ));
    contents(winner, if a == 0 { b"A" } else { b"B" });
    get(os::close(winner));
    let loser_name = if a == 0 { "nr-b" } else { "nr-a" };
    let loser = get(os::open(loser_name, os::OPEN_READ));
    contents(loser, if a == 0 { b"B" } else { b"A" });
    get(os::close(loser));
    get(os::unlink("nr-winner"));
    get(os::unlink(loser_name));
    get(os::unlink("nr-a-ready"));
    get(os::unlink("nr-b-ready"));
    get(os::unlink("nr-go"));
    os::println!("probe: atomic no-replace collision/move/restore/contenders OK");
}

const V5_LENGTH: usize = 2 * 1024 * 1024 + 8193;

fn pattern(offset: usize) -> u8 {
    ((offset.wrapping_mul(37) + offset / 251) % 256) as u8
}

fn resize(fd: u64, length: usize) {
    let result = unsafe { os::raw_syscall(os::FD_TRUNCATE, fd, length as u64, 0, 0) };
    check(result == 0, "v5 fd resize");
}

fn v5(mode: &str) {
    let baseline = resources();
    if matches!(mode, "fs-v5-cut-shrink" | "fs-v5-cut-free") {
        let fd = get(os::open("/data/old", os::OPEN_WRITE));
        resize(fd, if mode == "fs-v5-cut-free" { 0 } else { 100 });
        get(os::close(fd));
        return;
    }
    if mode == "fs-v5-dac" {
        get(os::create("/data/dac-guard", true));
        get(os::create("/data/dac-guard/file", false));
        get(ctl::chmod("/data/dac-guard", 0o700));
        check(
            get(os::wait(get(os::spawn("probe fs-v5-dac-child")))) == 0,
            "v5 DAC child",
        );
        get(os::unlink("/data/dac-guard/file"));
        get(os::unlink("/data/dac-guard"));
        check(resources() == baseline, "v5 DAC resource baseline");
        os::println!("probe: v5 persistent ancestor/read/create/unlink/rename/cwd DAC OK");
        return;
    }
    if mode == "fs-v5-boundary" {
        let fd = get(os::open(
            "/data/boundary",
            os::OPEN_CREATE | os::OPEN_READ | os::OPEN_WRITE,
        ));
        let capacity = get(os::file_limit("/data/boundary"));
        get(os::seek(fd, capacity as i64 - 3, 0));
        check(
            get(os::write_fd(fd, b"end!")) == 3,
            "v5 capacity short write",
        );
        check(
            os::write_fd(fd, b"x") == Err(os::TOO_LARGE),
            "v5 write beyond capacity",
        );
        check(
            os::seek(fd, 1, 1) == Err(os::TOO_LARGE),
            "v5 seek beyond capacity",
        );
        check(
            unsafe { os::raw_syscall(os::FD_TRUNCATE, fd, capacity as u64 + 1, 0, 0) }
                == os::TOO_LARGE,
            "v5 resize beyond capacity",
        );
        get(os::seek(fd, -8, 2));
        let mut bytes = [0; 8];
        check(
            get(os::read(fd, &mut bytes)) == 8 && &bytes == b"\0\0\0\0\0end",
            "v5 capacity gap contents",
        );
        let second = get(os::open("/data/second", os::OPEN_CREATE | os::OPEN_WRITE));
        check(
            os::write_fd(second, b"x") == Err(os::DISK_FULL),
            "v5 actual free-block exhaustion",
        );
        get(os::close(fd));
        get(os::unlink("/data/boundary"));
        get(os::write_all(second, b"reused"));
        get(os::close(second));
        check(resources() == baseline, "v5 disk-full resource baseline");
        os::println!(
            "probe: v5 capacity short write, disk-full, validated resize bounds and reuse OK"
        );
        return;
    }
    let mut buffer = [0; 4096];
    let writing = mode == "fs-v5-write";
    if writing {
        for i in 0..40 {
            let mut path = *b"/data/n00";
            path[7] = b'0' + i / 10;
            path[8] = b'0' + i % 10;
            get(os::create(core::str::from_utf8(&path).unwrap(), false));
        }
    }
    let fd = get(os::open(
        "/data/large",
        if writing {
            os::OPEN_CREATE | os::OPEN_WRITE
        } else if mode == "fs-v5-resize" {
            os::OPEN_READ | os::OPEN_WRITE
        } else {
            os::OPEN_READ
        },
    ));
    if mode == "fs-v5-resize" {
        resize(fd, 123);
        resize(fd, 8193);
        get(os::seek(fd, 0, 0));
        let mut offset = 0;
        while offset < 8193 {
            let count = buffer.len().min(8193 - offset);
            check(
                get(os::read(fd, &mut buffer[..count])) == count,
                "resize read",
            );
            check(
                buffer[..count].iter().enumerate().all(|(i, b)| {
                    *b == if offset + i < 123 {
                        pattern(offset + i)
                    } else {
                        0
                    }
                }),
                "shrink/grow never exposes freed contents",
            );
            offset += count;
        }
        get(os::close(fd));
        get(os::unlink("/data/large"));
        let fd = get(os::open(
            "/data/reused",
            os::OPEN_CREATE | os::OPEN_READ | os::OPEN_WRITE,
        ));
        get(os::write_all(fd, b"reused-block"));
        get(os::close(fd));
        os::println!("probe: v5 shrink/grow/delete/reuse exact zero contents OK");
    } else {
        for offset in (0..V5_LENGTH).step_by(buffer.len()) {
            let count = buffer.len().min(V5_LENGTH - offset);
            if writing {
                for (i, b) in buffer[..count].iter_mut().enumerate() {
                    *b = pattern(offset + i);
                }
                get(os::write_all(fd, &buffer[..count]));
            } else {
                check(
                    get(os::read(fd, &mut buffer[..count])) == count,
                    "v5 large read count",
                );
                check(
                    buffer[..count]
                        .iter()
                        .enumerate()
                        .all(|(i, b)| *b == pattern(offset + i)),
                    "v5 exact >2MiB contents",
                );
            }
        }
        if writing {
            get(os::seek(fd, (V5_LENGTH + 5000) as i64, 0));
            get(os::write_all(fd, b"END"));
        } else {
            let mut remaining = 5000;
            while remaining != 0 {
                let count = buffer.len().min(remaining);
                check(
                    get(os::read(fd, &mut buffer[..count])) == count,
                    "v5 gap count",
                );
                check(
                    buffer[..count].iter().all(|&b| b == 0),
                    "v5 zero-filled growth",
                );
                remaining -= count;
            }
            check(
                get(os::read(fd, &mut buffer[..3])) == 3 && &buffer[..3] == b"END",
                "v5 gap suffix",
            );
            check(get(os::read(fd, &mut buffer)) == 0, "v5 EOF");
        }
        get(os::close(fd));
        check(
            get(ctl::stat("/data/large")).size == (V5_LENGTH + 5003) as u64,
            "v5 >2MiB stat",
        );
        os::println!("probe: v5 40 nodes, 2105345 patterned bytes + 5000 zeros + END OK");
    }
    check(
        resources() == baseline,
        "v5 streaming memory/resource baseline",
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
        Some("fs-no-replace-child") => {
            let source = args.split_whitespace().nth(2).expect("contender source");
            check(source == "nr-a" || source == "nr-b", "known contender");
            get(os::create(if source == "nr-a" { "nr-a-ready" } else { "nr-b-ready" }, false));
            await_name("nr-go");
            return match os::rename_no_replace(source, "nr-winner") {
                Ok(()) => 0,
                Err(os::EXISTS) => 1,
                Err(error) => get(Err(error)),
            };
        }
        Some("fs-no-replace-jail") => {
            let baseline = resources();
            get(os::create("/tmp/nr-jail", true));
            get(ctl::chmod("/tmp/nr-jail", 0o777));
            let child = get(os::spawn("probe fs-no-replace-jailed"));
            check(get(os::wait(child)) == 0, "no-replace jailed child");
            get(os::unlink("/tmp/nr-jail"));
            check(resources() == baseline, "no-replace jail resource baseline");
            os::println!("probe: no-replace jail bounds/retirement OK");
            return 0;
        }
        Some("fs-no-replace-jailed") => {
            get(os::jail_enter("/tmp/nr-jail", 1001, 77));
            get(os::create("/source", false));
            get(os::rename_no_replace("/source", "../target"));
            get(os::create("/source", false));
            check(os::rename_no_replace("/source", "/target") == Err(os::EXISTS),
                  "jailed no-replace collision");
            check(os::rename_no_replace("/", "/escape") == Err(os::BUSY),
                  "jailed no-replace source root");
            check(os::rename_no_replace("/source", "/") == Err(os::BUSY),
                  "jailed no-replace destination root");
            get(os::unlink("/source"));
            get(os::unlink("/target"));
            return 0;
        }
        Some("fs-rename-no-replace") => {
            get(os::rename_no_replace("/data/old", "/data/no-replace-target"));
            return 0;
        }
        Some("fs-no-replace-unsupported") => {
            let readonly = args.split_whitespace().nth(2) == Some("readonly");
            let source = if readonly { "/data/ack" } else { "/data/old" };
            check(
                os::rename_no_replace(source, "/data/nr-new")
                    == Err(if readonly { os::READ_ONLY } else { os::FS_VERSION }),
                "no-replace unsupported/readonly error",
            );
            check(get(ctl::stat(source)).kind == 0, "unsupported source retained");
            check(ctl::stat("/data/nr-new").err() == Some(os::NOT_FOUND),
                  "unsupported destination absent");
            os::println!("probe: no-replace unsupported/readonly unchanged OK");
            return 0;
        }
        Some("fs-v5-dac-child") => {
            get(os::chdir("/data"));
            get(ctl::set_identity(1000, 1000));
            check(
                ctl::stat("dac-guard/file").err() == Some(os::PERMISSION),
                "v5 stat ancestor DAC",
            );
            check(
                os::read_file("dac-guard/file", &mut [0; 1]) == Err(os::PERMISSION),
                "v5 read DAC",
            );
            check(
                os::create("dac-guard/new", false) == Err(os::PERMISSION),
                "v5 create DAC",
            );
            check(
                os::unlink("dac-guard/file") == Err(os::PERMISSION),
                "v5 unlink DAC",
            );
            check(
                os::rename("dac-guard/file", "/data/stolen") == Err(os::PERMISSION),
                "v5 rename DAC",
            );
            check(os::chdir("dac-guard") == Err(os::PERMISSION), "v5 cwd DAC");
            check(
                os::chdir("dac-guard/..") == Err(os::PERMISSION),
                "v5 dotdot ancestor DAC",
            );
            return 0;
        }
        Some(mode) if mode.starts_with("fs-v5-") => {
            v5(mode);
            return 0;
        }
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
            check(
                os::rename_no_replace("guard/secret", "guard/target") == Err(os::PERMISSION),
                "no-replace parent DAC",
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
    no_replace();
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
