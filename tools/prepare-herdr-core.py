#!/usr/bin/env python3
"""Stage pinned original core for diagnostic local-only Minik compilation."""
import argparse
import hashlib
import io
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tarfile
import tomllib

ROOT = Path(__file__).resolve().parent.parent
CORE = "b7a5ad18f4c96ed49d1242d7aa43dc07abfde70e"
REMOTE = (
    "aws-lc-rs", "http-body-util", "hyper", "hyper-util", "iroh", "iroh-relay",
    "noq", "n0-future", "netwatch", "qrcode", "rustls", "socket2",
    "tokio-rustls", "webpki-roots",
)


def native_lifecycle_dispatch(source):
    start = source.index("fn run(cmd: Option<Cmd>, json: bool, asked: bool)")
    end = source.index("\n/// A request as the JSON the API takes.", start)
    original = source[start:end]
    match_start = original.index("    Ok(Some(match cmd {")
    match_end = original.rindex("    }))")
    prefix = original[:match_start]
    arms = original[match_start + len("    Ok(Some(match cmd {\n"):match_end]
    matches = list(re.finditer(
        r"(?m)^(?P<attributes>(?:        #\[[^\n]+\]\n)*)"
        r"        Cmd::(?P<variant>\w+)\s*(?P<shape>\(|\{|=>).*",
        arms,
    ))
    if not matches or matches[0].start() != 0:
        raise RuntimeError("pinned CLI match-arm layout changed")
    groups = {}
    for index, match in enumerate(matches):
        chunk_end = matches[index + 1].start() if index + 1 < len(matches) else len(arms)
        chunk = arms[match.start():chunk_end]
        if len(re.findall(r"\bCmd::\w+", chunk[:chunk.index("=>")])) != 1:
            raise RuntimeError("pinned CLI gained a multi-variant pattern")
        groups.setdefault(match["variant"], []).append((match["attributes"], match["shape"], chunk))
    wrapper = '''
#[cfg(target_os = "minik")]
#[inline(never)]
fn run(cmd: Option<Cmd>, json: bool, asked: bool) -> Result<Option<Out>, RpcError> {
    match cmd {
'''
    helpers = []
    for variant, cases in groups.items():
        attributes = {case[0] for case in cases}
        guard = next(iter(attributes)).replace("        ", "    ") if len(attributes) == 1 else ""
        shape = cases[0][1]
        pattern = f"Cmd::{variant}" + {"(": "(..)", "{": " { .. }", "=>": ""}[shape]
        helper = f"native_dispatch_{variant.lower()}"
        wrapper += guard + f"        Some(cmd @ {pattern}) => {helper}(Some(cmd), json, asked),\n"
        helpers.append(
            '\n#[cfg(target_os = "minik")]\n#[inline(never)]\n'
            + prefix.replace("fn run(", f"fn {helper}(", 1)
            + "    Ok(Some(match cmd {\n" + "".join(case[2] for case in cases)
            + '        _ => unreachable!("command reached the wrong private dispatch"),\n'
              "    }))\n}\n"
        )
    wrapper += "        None => native_dispatch_bare(None, json, asked),\n    }\n}\n"
    bare = (
        '\n#[cfg(target_os = "minik")]\n#[inline(never)]\n'
        + prefix.replace("fn run(", "fn native_dispatch_bare(", 1)
        + '    unreachable!("nonempty command reached bare dispatch");\n}\n'
    )
    replacement = '#[cfg(not(target_os = "minik"))]\n' + original + wrapper + "".join(helpers) + bare
    return source[:start] + replacement + source[end:]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, required=True)
    parser.add_argument("--stage", type=Path, default=ROOT / "build/herdr-core-local-source")
    parser.add_argument("--native-platform", action="store_true",
                        help="wire the implemented native IPC/PTY exports into original core")
    parser.add_argument("--local-gates", action="store_true",
                        help="apply the original core's separately verified local feature gates")
    parser.add_argument("--ghostty-sections", action="store_true",
                        help="consume the separately staged native-only Ghostty section optimization")
    args = parser.parse_args()
    source = args.source.resolve()
    actual = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=source, text=True).strip()
    if actual != CORE:
        raise RuntimeError(f"core revision mismatch: {actual}")
    for options in ([], ["--cached"]):
        subprocess.run(["git", "diff", *options, "--exit-code", "--",
                        "Cargo.toml", "Cargo.lock", "LICENSE", "crates/herdr-core"],
                       cwd=source, check=True)
    ghostty = ROOT / ("build/herdr-ghostty-sections-source" if args.ghostty_sections else "build/herdr-ghostty-source")
    if (ghostty / ".minik-ghostty-stage").read_text() != CORE:
        raise RuntimeError("first stage the matching native Ghostty binding")
    stage = args.stage.resolve()
    if not stage.is_relative_to(ROOT / "build"):
        raise ValueError("staged core must stay in this worktree's build directory")
    if stage.exists() or stage.is_symlink():
        raise FileExistsError(f"refusing to overwrite staged core: {stage}")
    archive = subprocess.check_output(["git", "archive", CORE], cwd=source)
    stage.mkdir(parents=True)
    with tarfile.open(fileobj=io.BytesIO(archive)) as files:
        files.extractall(stage, filter="data")
    workspace = stage / "Cargo.toml"
    workspace_text = workspace.read_text()
    if workspace_text.count('members = ["crates/*"]') != 1:
        raise RuntimeError("pinned workspace membership seam changed")
    workspace.write_text(workspace_text.replace('members = ["crates/*"]',
                                                'members = ["crates/herdr-core"]'))
    crate = stage / "crates/herdr-core"
    manifest = crate / "Cargo.toml"
    original = manifest.read_text()
    parsed = tomllib.loads(original)
    if "features" in parsed:
        raise RuntimeError("pinned core feature seam changed")
    lines = []
    in_dependencies = False
    found = set()
    for line in original.splitlines():
        if line.startswith("["):
            in_dependencies = line == "[dependencies]"
        if in_dependencies and " = " in line:
            name, declaration = line.split(" = ", 1)
            if name in REMOTE:
                if declaration.startswith("{") and declaration.endswith("}"):
                    line = line[:-1].rstrip() + ", optional = true }"
                elif declaration.startswith('"'):
                    line = f"{name} = {{ version = {declaration}, optional = true }}"
                else:
                    raise RuntimeError(f"pinned dependency seam changed: {name}")
                found.add(name)
            elif name == "tokio":
                line = line.replace('"net", ', "").replace('"process", ', "").replace(', "signal"', "")
            elif name == "ghostty-vt":
                line = f'ghostty-vt = {{ path = {json.dumps(str(ghostty / "crates/ghostty-vt"))} }}'
        lines.append(line)
    if found != set(REMOTE):
        raise RuntimeError(f"pinned remote dependency seam changed: {found}")
    text = "\n".join(lines) + "\n"
    features = (
        '[features]\ndefault = ["remote"]\nminik-local = []\n'
        f'remote = {json.dumps([f"dep:{name}" for name in REMOTE])}\n\n'
    )
    text = text.replace("[[bin]]", features + "[[bin]]", 1)
    text += (
        '\n[target.\'cfg(not(target_os = "minik"))\'.dependencies]\n'
        'tokio = { version = "1", features = ["net", "process", "signal"] }\n'
    )
    if args.native_platform:
        text += '\n[target.\'cfg(target_os = "minik")\'.dependencies]\n'
        text += f'minik-abi = {{ path = {json.dumps(str(ROOT / "abi"))} }}\n'
        text += 'getrandom = "=0.4.4"\n'
        text += 'sha2 = "=0.10.9"\n'
    result = tomllib.loads(text)
    if result["features"]["default"] != ["remote"]:
        raise RuntimeError("staging changed the default remote dependency set")
    manifest.write_text(text)
    digest = hashlib.sha256()
    for path in sorted((crate / "src").rglob("*")):
        if path.is_file():
            digest.update(str(path.relative_to(crate)).encode() + b"\0" + path.read_bytes())
    if args.native_platform:
        platform = crate / "src/platform"
        native_platform = platform / "minik"
        native_platform.mkdir()
        for name in ["native.rs", "pty.rs", "reactor.rs", "ipc.rs", "console.rs", "random.rs", "files.rs",
                     "process.rs", "async_process.rs", "endpoint.rs", "env_codec.rs", "observation.rs", "scope.rs"]:
            shutil.copyfile(ROOT / "ports/herdr-native" / name, native_platform / name)
        shutil.copyfile(ROOT / "ports/herdr-native/platform.rs", native_platform / "mod.rs")
        module = platform / "mod.rs"
        module_text = module.read_text()
        for old, new in [
            ('    cfg!(unix)\n}\n\n/// Run before threads or runtime setup:',
             '    cfg!(any(unix, target_os = "minik"))\n}\n\n/// Run before threads or runtime setup:'),
            ('    #[cfg(windows)]\n    false\n}\n\npub(crate) fn dump_login_environment',
             '    #[cfg(any(windows, target_os = "minik"))]\n    false\n}\n\npub(crate) fn dump_login_environment'),
            ('    #[cfg(windows)]\n    None\n}\n\n/// Build the new core',
             '    #[cfg(any(windows, target_os = "minik"))]\n    None\n}\n\n/// Build the new core'),
            ('    implicit\n}\n\n#[cfg(target_os = "macos")]\nmod macos_appkit;',
             '    #[cfg(target_os = "minik")]\n    { false }\n'
             '    #[cfg(not(target_os = "minik"))]\n    { implicit }\n}\n\n'
             '#[cfg(target_os = "macos")]\nmod macos_appkit;'),
        ]:
            if module_text.count(old) != 1:
                raise RuntimeError("pinned login environment seam changed")
            module_text = module_text.replace(old, new)
        module.write_text(module_text + '\n#[cfg(target_os = "minik")]\n'
                          '#[path = "minik/mod.rs"]\nmod minik;\n'
                          '#[cfg(target_os = "minik")]\npub use minik::*;\n')
        shutil.copyfile(ROOT / "LICENSE", stage / "MINIK-LICENSE")
        library = crate / "src/lib.rs"
        library.write_text('#![cfg_attr(target_os = "minik", feature(minik_process))]\n'
                           + library.read_text())
        entry = crate / "src/main.rs"
        if entry.read_text() != 'fn main() {\n    std::process::exit(herdr_core::cli::main());\n}\n':
            raise RuntimeError("pinned original CLI entry seam changed")
        entry.write_text('#![cfg_attr(target_os = "minik", no_main)]\n'
                         + entry.read_text() + '''

#[cfg(target_os = "minik")]
#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    main();
    unreachable!("original core CLI entry unexpectedly returned")
}
''')
        cli = crate / "src/cli.rs"
        command_seam = '#[derive(Subcommand)]\nenum Cmd {'
        if cli.read_text().count(command_seam) != 1:
            raise RuntimeError("pinned CLI subcommand builder seam changed")
        cli.write_text(cli.read_text().replace(
            command_seam,
            '#[derive(Subcommand)]\n'
            '#[cfg_attr(target_os = "minik", command(defer = true))]\nenum Cmd {',
        ))
        notice_seam = '            print!("{}", include_str!("../THIRD-PARTY-NOTICES"));\n            return 0;'
        if cli.read_text().count(notice_seam) != 1:
            raise RuntimeError("pinned third-party notice output seam changed")
        cli.write_text(cli.read_text().replace(
            notice_seam,
            '            #[cfg(target_os = "minik")]\n'
            '            {\n'
            '                let output = || -> std::io::Result<()> {\n'
            '                    let path = std::env::current_exe()?.with_file_name("hc.notices");\n'
            '                    let mut file = std::fs::File::open(path)?;\n'
            '                    std::io::copy(&mut file, &mut std::io::stdout().lock())?;\n'
            '                    Ok(())\n'
            '                };\n'
            '                return match output() {\n'
            '                    Ok(()) => 0,\n'
            '                    Err(error) => { eprintln!("hc: cannot read third-party notices: {error}"); 1 }\n'
            '                };\n'
            '            }\n'
            '            #[cfg(not(target_os = "minik"))]\n'
            '            {\n' + notice_seam + '\n            }',
        ))
        update = crate / "src/cli/update.rs"
        update_text = update.read_text()
        for seam in [
            'fn find_installed_other_than(paths: &Paths, exclude: &std::path::Path)',
            'pub(super) fn update(paths: &Paths, from: &std::path::Path, force: bool)',
        ]:
            if update_text.count(seam) != 1:
                raise RuntimeError("pinned updater backend seam changed")
            update_text = update_text.replace(seam, '#[cfg(not(target_os = "minik"))]\n' + seam)
        update.write_text(update_text + '''

#[cfg(target_os = "minik")]
pub(super) fn update(_paths: &Paths, _from: &std::path::Path, _force: bool) -> Result<Out, RpcError> {
    Err(RpcError::new("unsupported", "native binary updater is not ported",
        "updater needs authorized other-PID loaded-ELF observation and native installation preflight"))
}
''')
        client = crate / "src/client.rs"
        client_text = client.read_text()
        self_spawn = "    let mut cmd = Command::new(exe);\n"
        if client_text.count(self_spawn) != 1:
            raise RuntimeError("pinned original self-spawn command seam changed")
        client_text = client_text.replace(
            self_spawn, self_spawn
            + '    #[cfg(target_os = "minik")]\n'
              '    cmd.large_native(true);\n', 1,
        )
        seam = 'pub(crate) fn installed_by_path(exe: &std::path::Path) -> Option<&\'static str> {'
        if client_text.count(seam) != 1:
            raise RuntimeError("pinned installed-manager metadata seam changed")
        client.write_text(client_text.replace(seam, '#[cfg(not(target_os = "minik"))]\n' + seam) + '''

#[cfg(target_os = "minik")]
pub(crate) fn installed_by_path(_exe: &std::path::Path) -> Option<&'static str> {
    None // Minik has no supported package-manager metadata backend.
}
''')
        resume = crate / "src/resume.rs"
        resume_text = resume.read_text()
        seam = '    let unavailable = platform::secure_state_dir(state)'
        if resume_text.count(seam) != 1:
            raise RuntimeError("pinned resume-state backend seam changed")
        resume_text = resume_text.replace(
            seam,
            '    #[cfg(target_os = "minik")]\n'
            '    let unavailable = Some(io::Error::new(io::ErrorKind::Unsupported,\n'
            '        "native OSC7577 replay requires in-place exec; backend is unavailable"));\n'
            '    #[cfg(not(target_os = "minik"))]\n' + seam,
        )
        seam = '    pub(crate) fn new(state: &std::path::Path) -> Option<Self> {'
        if resume_text.count(seam) != 1:
            raise RuntimeError("pinned resume constructor backend seam changed")
        resume.write_text(resume_text.replace(
            seam,
            '    #[cfg(target_os = "minik")]\n'
            '    pub(crate) fn new(_state: &std::path::Path) -> Option<Self> {\n'
            '        eprintln!("native OSC7577 replay disabled: in-place exec backend is unavailable");\n'
            '        None\n'
            '    }\n\n    #[cfg(not(target_os = "minik"))]\n' + seam,
        ))
        execution = crate / "src/exec.rs"
        execution_text = execution.read_text()
        if execution_text.count('#[cfg(unix)]\n    cmd.args(&argv[1..]);') != 1:
            raise RuntimeError("pinned exec arguments seam changed")
        execution_text = execution_text.replace(
            '#[cfg(unix)]\n    cmd.args(&argv[1..]);',
            '#[cfg(any(unix, target_os = "minik"))]\n    cmd.args(&argv[1..]);',
        ).replace("tokio::process::", "native_process::")
        execution_text = execution_text.replace(
            "use crate::api::{ExecParams, ExecResult};",
            '#[cfg(target_os = "minik")]\nuse crate::platform::async_process as native_process;\n'
            '#[cfg(not(target_os = "minik"))]\nuse tokio::process as native_process;\n'
            'use crate::api::{ExecParams, ExecResult};',
        )
        execution.write_text(execution_text)
        paths = crate / "src/paths.rs"
        path_seam = '        let (run, prefix) = crate::platform::endpoints(&state);'
        if paths.read_text().count(path_seam) != 1:
            raise RuntimeError("pinned runtime endpoint selection seam changed")
        paths.write_text(paths.read_text().replace(
            path_seam,
            '        #[cfg(target_os = "minik")]\n'
            '        let (run, prefix) = crate::platform::endpoints(&state).map_err(|error| '
            'RpcError::new("io", error.to_string(), "check runtime directory access"))?;\n'
            '        #[cfg(not(target_os = "minik"))]\n' + path_seam,
        ))
        holder = crate / "src/holder.rs"
        holder_text = holder.read_text()
        for old, new in [
            ('                        pty.resize(size.cols, size.rows);',
             '                        #[cfg(target_os = "minik")]\n'
             '                        if let Err(error) = pty.resize(size.cols, size.rows) {\n'
             '                            eprintln!("holder: native resize failed: {error}");\n'
             '                        }\n                        #[cfg(not(target_os = "minik"))]\n'
             '                        pty.resize(size.cols, size.rows);'),
            ('                        pty.signal(pid, sig.signal);',
             '                        #[cfg(target_os = "minik")]\n'
             '                        if let Err(error) = pty.signal(pid, sig.signal) {\n'
             '                            eprintln!("holder: native signal failed: {error}");\n'
             '                        }\n                        #[cfg(not(target_os = "minik"))]\n'
             '                        pty.signal(pid, sig.signal);'),
            ('                    let pgid = st.terms.get(&id).filter(|t| t.exit.is_none()).map_or(-1, |t| t.pty.foreground());',
             '                    #[cfg(target_os = "minik")]\n'
             '                    let pgid = match st.terms.get(&id).filter(|t| t.exit.is_none()) {\n'
             '                        Some(t) => t.pty.foreground()?,\n'
             '                        None => -1,\n'
             '                    };\n                    #[cfg(not(target_os = "minik"))]\n'
             '                    let pgid = st.terms.get(&id).filter(|t| t.exit.is_none()).map_or(-1, |t| t.pty.foreground());'),
            ('                        t.pty.hang_up(t.pid, !t.reader_done);',
             '                        #[cfg(target_os = "minik")]\n'
             '                        if let Err(error) = t.pty.hang_up(t.pid, !t.reader_done) {\n'
             '                            eprintln!("holder: native hangup failed: {error}");\n'
             '                        }\n                        #[cfg(not(target_os = "minik"))]\n'
             '                        t.pty.hang_up(t.pid, !t.reader_done);'),
            ('                            t.pty.signal(t.pid, platform::signal::KILL);',
             '                            #[cfg(target_os = "minik")]\n'
             '                            if let Err(error) = t.pty.signal(t.pid, platform::signal::KILL) {\n'
             '                                eprintln!("holder: native shutdown signal failed: {error}");\n'
             '                            }\n                            #[cfg(not(target_os = "minik"))]\n'
             '                            t.pty.signal(t.pid, platform::signal::KILL);'),
        ]:
            if holder_text.count(old) != 1:
                raise RuntimeError("pinned holder terminal result seam changed")
            holder_text = holder_text.replace(old, new)
        holder.write_text(holder_text)
        restart = crate / "src/restart.rs"
        environment_seam = '    vars: Vec<(OsString, OsString)>,'
        if restart.read_text().count(environment_seam) != 1:
            raise RuntimeError("pinned restart environment field seam changed")
        restart.write_text(restart.read_text().replace(
            environment_seam,
            '    #[cfg_attr(target_os = "minik", serde(with = "crate::platform::env_codec"))]\n'
            + environment_seam,
        ))
        launch = crate / "src/resume/launch.rs"
        launch_seam = '        if !platform::private_launch_file(&file.metadata()?) {'
        if launch.read_text().count(launch_seam) != 1:
            raise RuntimeError("pinned private launch validation seam changed")
        launch.write_text(launch.read_text().replace(
            launch_seam,
            '        #[cfg(target_os = "minik")]\n'
            '        let private = platform::private_launch_file(&file, &claimed)?;\n'
            '        #[cfg(not(target_os = "minik"))]\n'
            '        let private = platform::private_launch_file(&file.metadata()?);\n'
            '        if !private {',
        ))
        releases = crate / "src/releases.rs"
        release_seam = '#[cfg(windows)]\nfn sha256(file: &Path) -> Option<String> {'
        if releases.read_text().count(release_seam) != 1:
            raise RuntimeError("pinned release hashing seam changed")
        releases.write_text(releases.read_text().replace(
            release_seam,
            '#[cfg(target_os = "minik")]\nfn sha256(file: &Path) -> Option<String> {\n'
            '    match crate::platform::sha256_file(file) {\n'
            '        Ok(hash) => Some(hash),\n'
            '        Err(error) => { eprintln!("native release hashing failed: {error}"); None }\n'
            '    }\n}\n\n' + release_seam,
        ))
        foreground = crate / "src/foreground.rs"
        foreground.write_text(foreground.read_text() + '''

#[cfg(target_os = "minik")]
fn native_observe(pid: i32, info: &mut minik_abi::ProcessSnapshot) -> Option<()> {
    let pid = u32::try_from(pid).ok()?;
    match crate::platform::observation::snapshot_pid(pid, info) {
        Ok(()) => Some(()),
        Err(error) if error.raw_os_error() == Some(minik_abi::NO_PROCESS as i32) => None,
        Err(error) => { eprintln!("native foreground observation failed: {error}"); None }
    }
}

#[cfg(target_os = "minik")]
fn about(pid: i32, _reported_cwd: impl FnOnce() -> Option<String>) -> Option<Foreground> {
    let mut info = minik_abi::ProcessSnapshot::default();
    native_observe(pid, &mut info)?;
    let end = info.name.iter().position(|&byte| byte == 0).unwrap_or(info.name.len());
    let cwd = crate::platform::observation::cwd(&info).expect("validated native cwd");
    Some(Foreground {
        pid, name: String::from_utf8_lossy(&info.name[..end]).into_owned(),
        argv: info.argv.iter().map(str::to_owned).collect(), cwd,
    })
}

#[cfg(target_os = "minik")]
pub(crate) fn process_cwd(pid: i32) -> Option<String> {
    let mut info = minik_abi::ProcessSnapshot::default();
    native_observe(pid, &mut info)?;
    Some(crate::platform::observation::cwd(&info).expect("validated native cwd"))
}
''')
        sweep = crate / "src/sweep.rs"
        sweep.write_text(sweep.read_text() + '''

#[cfg(target_os = "minik")]
fn now() -> u64 {
    crate::platform::observation::monotonic_ms().expect("native monotonic clock unavailable")
}

#[cfg(target_os = "minik")]
pub fn sweep(tokens: &[String]) {
    if let Err(error) = crate::platform::scope::sweep(tokens) {
        eprintln!("native scope cleanup failed: {error}");
    }
}
''')
        client = crate / "src/client.rs"
        fallback = (
            '            let exe = EXE.get().cloned().or_else(|| std::env::current_exe().ok());\n'
            '            exe.and_then(|e| std::fs::metadata(e).ok()).map(|m| platform::file_identity(&m)).unwrap_or_default()'
        )
        if client.read_text().count(fallback) != 1:
            raise RuntimeError("pinned loaded executable identity seam changed")
        client.write_text(client.read_text().replace(
            fallback,
            '            #[cfg(target_os = "minik")]\n'
            '            { platform::loaded_build_id().expect("native loaded executable identity unavailable") }\n'
            '            #[cfg(not(target_os = "minik"))]\n            {\n' + fallback + '\n            }',
        ))
    identity = {"core": CORE, "original_manifest_sha256": hashlib.sha256(original.encode()).hexdigest(),
                "staged_manifest_sha256": hashlib.sha256(text.encode()).hexdigest(),
                "unchanged_core_sources_sha256": digest.hexdigest(),
                "native_platform_exports": args.native_platform,
                "stage": str(stage), "status": "diagnostic staging, not a working core backend"}
    if args.native_platform:
        native_digest = hashlib.sha256()
        for path in sorted(native_platform.glob("*.rs")):
            native_digest.update(path.name.encode() + b"\0" + path.read_bytes())
        identity["native_platform_sha256"] = native_digest.hexdigest()
        staged_sources = hashlib.sha256()
        for path in sorted((crate / "src").rglob("*")):
            if path.is_file():
                staged_sources.update(str(path.relative_to(crate)).encode() + b"\0" + path.read_bytes())
        identity["native_core_sources_sha256"] = staged_sources.hexdigest()
    (stage / ".minik-core-stage.json").write_text(json.dumps(identity, indent=2) + "\n")
    if args.local_gates:
        subprocess.run([sys.executable, str(ROOT / "tools/apply-herdr-local-gates.py"),
                        "--stage", str(stage)], cwd=ROOT, check=True)
    if args.native_platform:
        cli = crate / "src/cli.rs"
        cli.write_text(native_lifecycle_dispatch(cli.read_text()))
        rpc = crate / "src/rpc.rs"
        handler = (
            "                    let params: $params = $crate::rpc::parse_params(params)?;\n"
            "                    let result: $result = $handler(ctx, params).await?;\n"
            "                    serde_json::to_value(result)\n"
            "                        .map_err(|e| $crate::rpc::RpcError::internal(e.to_string()))"
        )
        if rpc.read_text().count(handler) != 1:
            raise RuntimeError("pinned RPC handler dispatch seam changed")
        rpc.write_text(rpc.read_text().replace(
            handler,
            '                    #[cfg(target_os = "minik")]\n'
            '                    {\n'
            '                        #[inline(never)]\n'
            '                        async fn invoke(ctx: $ctx, params: serde_json::Value)\n'
            '                            -> Result<serde_json::Value, $crate::rpc::RpcError> {\n'
            + handler + '\n                        }\n'
            '                        Box::pin(invoke(ctx, params)).await\n'
            '                    }\n'
            '                    #[cfg(not(target_os = "minik"))]\n'
            '                    {\n' + handler + '\n                    }',
        ))
        identity = json.loads((stage / ".minik-core-stage.json").read_text())
        identity["native_lifecycle_dispatch"] = True
        identity["native_boxed_rpc_handlers"] = True
        staged_sources = hashlib.sha256()
        for path in sorted((crate / "src").rglob("*")):
            if path.is_file():
                staged_sources.update(str(path.relative_to(crate)).encode() + b"\0" + path.read_bytes())
        identity["native_core_sources_sha256"] = staged_sources.hexdigest()
        (stage / ".minik-core-stage.json").write_text(json.dumps(identity, indent=2) + "\n")
    print(json.dumps(identity))


if __name__ == "__main__":
    main()
