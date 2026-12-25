use super::check;
use minik_user as os;

fn get<T>(value: os::Result<T>) -> T {
    os::require(value, "probe: filetools")
}
fn run_command(command: &str, expected: i32) {
    let mut buffer = [0; os::MAX_ARGS];
    let prefix = "/data/bin/";
    buffer[..prefix.len()].copy_from_slice(prefix.as_bytes());
    buffer[prefix.len()..prefix.len() + command.len()].copy_from_slice(command.as_bytes());
    let command =
        get(core::str::from_utf8(&buffer[..prefix.len() + command.len()]).map_err(|_| os::INVALID));
    let child = get(os::spawn(command));
    check(get(os::wait(child)) == expected, "native utility exit code");
}
pub fn run() -> i32 {
    let baseline = get(os::memory_info()).free_pages;
    let mut cwd_buffer = [0; os::MAX_PATH];
    let cwd = get(os::getcwd(&mut cwd_buffer));
    get(os::chdir("/tmp"));
    get(os::create("tool-relative", false));
    run_command("cp tool-relative tool-relative-copy", 0);
    run_command("diff tool-relative tool-relative-copy", 0);
    run_command("mv tool-relative-copy tool-relative-moved", 0);
    run_command("rm tool-relative", 0);
    run_command("rm tool-relative-moved", 0);
    get(os::chdir(cwd));
    get(os::create("/data/tool-source", false));
    get(os::create("/data/tool-target", false));
    let source = get(os::open(
        "/data/tool-source",
        os::OPEN_READ | os::OPEN_WRITE,
    ));
    let target = get(os::open(
        "/data/tool-target",
        os::OPEN_READ | os::OPEN_WRITE,
    ));
    get(os::write_all(source, b"source"));
    get(os::write_all(target, b"target"));
    run_command("mv /data/tool-source /data/tool-target", 0);
    run_command("rm /data/tool-target", 0);
    let mut buffer = [0; 4096];
    get(os::seek(source, 0, 0));
    check(
        get(os::read(source, &mut buffer)) == 6 && &buffer[..6] == b"source",
        "renamed/unlinked source FD",
    );
    get(os::seek(target, 0, 0));
    check(
        get(os::read(target, &mut buffer)) == 6 && &buffer[..6] == b"target",
        "replaced destination FD",
    );
    get(os::close(source));
    get(os::close(target));

    get(os::create("/data/tool-cap", false));
    let fd = get(os::open("/data/tool-cap", os::OPEN_WRITE));
    for (i, b) in buffer.iter_mut().enumerate() {
        *b = i as u8;
    }
    for _ in 0..512 {
        get(os::write_all(fd, &buffer));
    }
    get(os::close(fd));
    run_command("cp /data/tool-cap /data/tool-cap-copy", 0);
    run_command("diff /data/tool-cap /data/tool-cap-copy", 0);
    run_command("tar -cf /data/tool-over.tar /data/tool-cap", 2);
    check(
        matches!(os::control::stat("/data/tool-over.tar"), Err(os::NOT_FOUND)),
        "archive overflow preflight",
    );
    let fd = get(os::open(
        "/data/tool-cap",
        os::OPEN_WRITE | os::OPEN_TRUNCATE,
    ));
    for _ in 0..511 {
        get(os::write_all(fd, &buffer));
    }
    get(os::write_all(fd, &buffer[..2560]));
    get(os::close(fd));
    run_command("tar -cf /data/tool-fit.tar /data/tool-cap", 0);
    check(
        get(os::control::stat("/data/tool-fit.tar")).size == 2 * 1024 * 1024,
        "exact archive capacity",
    );
    run_command("tar -tf /data/tool-fit.tar", 0);
    run_command("rm /data/tool-fit.tar", 0);
    run_command("rm /data/tool-cap", 0);
    run_command("rm /data/tool-cap-copy", 0);
    for count in [32, 33] {
        let fd = get(os::open(
            "/data/tool-members.tar",
            os::OPEN_WRITE | os::OPEN_CREATE | os::OPEN_TRUNCATE,
        ));
        for i in 0..count {
            let name = [b'm', b'0' + (i / 10) as u8, b'0' + (i % 10) as u8];
            let name = get(core::str::from_utf8(&name).map_err(|_| os::INVALID));
            get(os::write_all(fd, &get(os::filetools::header(name, 0))));
        }
        get(os::write_all(fd, &[0; 1024]));
        get(os::close(fd));
        run_command(
            "tar -tf /data/tool-members.tar",
            if count == 32 { 0 } else { 2 },
        );
    }
    run_command("rm /data/tool-members.tar", 0);
    check(
        get(os::memory_info()).free_pages == baseline,
        "tool process reclamation",
    );
    os::println!("probe: native tools open-FD/capacity/resources OK");
    0
}
