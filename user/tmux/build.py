#!/usr/bin/env python3
"""Build pinned upstream dependencies; never run a host tmux server."""
import argparse
import os
from pathlib import Path
import shlex
import subprocess

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "build/tmux"
RUNE_SOURCES = (
    "isalnumrune", "isalpharune", "isblankrune", "iscntrlrune", "isdigitrune",
    "isgraphrune", "isprintrune", "ispunctrune", "isspacerune", "isxdigitrune",
    "lowerrune", "upperrune", "runetype",
)


def command(args, directory, env, log):
    with log.open("a") as stream:
        stream.write("+ " + shlex.join(map(str, args)) + "\n")
        stream.flush()
        result = subprocess.run(args, cwd=directory, env=env, stdout=stream,
                                stderr=subprocess.STDOUT, check=False)
    if result.returncode:
        print("\n".join(log.read_text(errors="replace").splitlines()[-25:]), flush=True)
        raise RuntimeError(f"upstream command failed ({result.returncode}); full log: {log}")


def build(name, options, env, mode, install=True):
    versions = {"libevent": "libevent-2.1.12-stable",
                "ncurses": "ncurses-6.5", "tmux": "tmux-3.5a"}
    source = OUT / versions[name]
    directory = OUT / mode / name
    directory.mkdir(parents=True, exist_ok=True)
    log = OUT / mode / (name + ".log")
    log.write_text("")
    command([source / "configure", *options], directory, env, log)
    if mode == "native" and name == "libevent":
        command(["make", "include/event2/event-config.h"], directory, env, log)
        command(["make", "-j2", "libevent_core.la", "LIBS=", "LDFLAGS="], directory, env, log)
        libdir = OUT / mode / "prefix/lib"
        libdir.mkdir(parents=True, exist_ok=True)
        command(["./libtool", "--mode=install", "install", "-c",
                 "libevent_core.la", libdir], directory, env, log)
        command(["make", "install-includeHEADERS", "install-include_event2HEADERS",
                 "install-nodist_include_event2HEADERS"], directory, env, log)
        pcdir = libdir / "pkgconfig"
        pcdir.mkdir(exist_ok=True)
        command(["install", "-m", "644", "libevent_core.pc", pcdir], directory, env, log)
        print(f"PASS native upstream libevent_core: {log}", flush=True)
        return directory
    if mode == "native" and name == "ncurses":
        command(["make", "-C", "include", "-j2"], directory, env, log)
        command(["make", "-C", "ncurses", "-j2", "../lib/libtinfow.a"], directory, env, log)
        command(["make", "-C", "ncurses", "install.tinfow"], directory, env, log)
        command(["make", "-C", "include", "install"], directory, env, log)
        print(f"PASS native upstream libtinfow: {log}", flush=True)
        return directory
    make = ["make", "-j2"]
    if mode == "native" and name == "tmux":
        inputs = shlex.split(env["LDFLAGS"]) + shlex.split(env.get("LIBS", ""))
        make.append("EXTRA_tmux_DEPENDENCIES=" +
                    " ".join(path for path in inputs if path.endswith((".o", ".a"))))
    command(make, directory, env, log)
    if install:
        command(["make", "install"], directory, env, log)
    print(f"PASS {mode} upstream {name}: {log}", flush=True)
    return directory


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--native", action="store_true")
    group.add_argument("--host", action="store_true")
    group.add_argument("--terminfo", action="store_true")
    parser.add_argument("--cc", default="x86_64-linux-gnu-gcc")
    args = parser.parse_args()
    mode = "native" if args.native else "host"
    prefix = OUT / mode / "prefix"
    env = dict(os.environ, LC_ALL="C")
    env["YACC"] = "bison -y"
    env["PKG_CONFIG_LIBDIR"] = str(prefix / "lib/pkgconfig")
    env["PKG_CONFIG_PATH"] = ""
    env["CPPFLAGS"] = f"-I{prefix}/include -I{prefix}/include/ncursesw"
    env["LDFLAGS"] = f"-L{prefix}/lib"
    host = []
    if args.native:
        env["CC"] = args.cc
        env["AR"] = "x86_64-linux-gnu-ar"
        env["RANLIB"] = "x86_64-linux-gnu-ranlib"
        compiler_include = subprocess.check_output(
            [args.cc, "-print-file-name=include"], text=True).strip()
        env["CPP"] = args.cc + " -E"
        env["CPPFLAGS"] += (
            f" -ffreestanding -nostdinc -U__linux__ -DMINIK "
            "-Dgettimeofday=minik_utc_snapshot -Dlocaltime=gmtime -Dlocaltime_r=gmtime_r "
            "-Dctime=minik_utc_ctime -Dctime_r=minik_utc_ctime_r "
            "-Daccess=minik_tmux_access -Disatty=minik_tmux_isatty "
            "-D_PATH_BSHELL='\"/bin/sh\"' "
            f"-I{ROOT}/user/tmux/include -I{ROOT}/user/c/include "
            f"-isystem {compiler_include}")
        env["CFLAGS"] = (
            f"-std=gnu11 -Os -ffreestanding -fno-builtin -fno-pie "
            f"-fno-stack-protector -mno-red-zone -march=x86-64 -mno-avx -mno-avx2 "
            f"-ffunction-sections -fdata-sections")
        env["LDFLAGS"] += (
            f" -nostdlib -static -no-pie -Wl,--gc-sections,--build-id=none,-T,{ROOT}/user/linker.ld "
            f"{ROOT}/build/c/crt0.o")
        env["LIBS"] = str(ROOT / "build/c/libminikc.a")
        native_object = OUT / mode / "native.o"
        native_object.parent.mkdir(parents=True, exist_ok=True)
        command([args.cc, *shlex.split(env["CPPFLAGS"]), *shlex.split(env["CFLAGS"]),
                 "-Wall", "-Wextra", "-Werror", "-c", ROOT / "user/tmux/native.c",
                 "-o", native_object], ROOT, env, OUT / mode / "adapter.log")
        utf8_object = OUT / mode / "utf8.o"
        command([args.cc, *shlex.split(env["CPPFLAGS"]), *shlex.split(env["CFLAGS"]),
                 "-Wall", "-Wextra", "-Werror", "-c", ROOT / "user/tmux/utf8.c",
                 "-o", utf8_object], ROOT, env, OUT / mode / "adapter.log")
        scan_object = OUT / mode / "scan.o"
        command([args.cc, *shlex.split(env["CPPFLAGS"]), *shlex.split(env["CFLAGS"]),
                 "-Wall", "-Wextra", "-Werror", "-c", ROOT / "user/tmux/scan.c",
                 "-o", scan_object], ROOT, env, OUT / mode / "adapter.log")
        width_object = OUT / mode / "width.o"
        command([args.cc, *shlex.split(env["CPPFLAGS"]), *shlex.split(env["CFLAGS"]),
                 "-Dwcwidth=minik_unicode_width", "-c",
                 ROOT / "user/tmux/upstream/musl-width/wcwidth.c", "-o", width_object],
                ROOT, env, OUT / mode / "adapter.log")
        ipc_object = OUT / mode / "ipc.o"
        command([args.cc, *shlex.split(env["CPPFLAGS"]), *shlex.split(env["CFLAGS"]),
                 "-Wall", "-Wextra", "-Werror", "-c", ROOT / "user/tmux/ipc.c",
                 "-o", ipc_object], ROOT, env, OUT / mode / "adapter.log")
        objects = [native_object, utf8_object, scan_object, width_object, ipc_object]
        extra = [("process", ROOT / "user/tmux/process.c"),
                 ("portable", ROOT / "user/tmux/portable.c"),
                 ("unicode", ROOT / "user/tmux/unicode.c"),
                 ("fnmatch", ROOT / "user/tmux/upstream/musl-width/fnmatch.c")]
        extra += [(name, ROOT / f"user/c/upstream/sbase/libutf/{name}.c") for name in RUNE_SOURCES]
        for name, source in extra:
            obj = OUT / mode / f"{name}.o"
            warnings = ["-Wall", "-Werror"]
            if source.parent == ROOT / "user/tmux":
                warnings.append("-Wextra")
            command([args.cc, *shlex.split(env["CPPFLAGS"]), *shlex.split(env["CFLAGS"]),
                     *warnings, "-c", source, "-o", obj],
                    ROOT, env, OUT / mode / "adapter.log")
            objects.append(obj)
        env["LDFLAGS"] += " " + " ".join(map(str, objects))
        host = ["--host=x86_64-unknown-none"]
    else:
        env["CC"] = "gcc"
        env["CFLAGS"] = "-Os"

    common = [f"--prefix={prefix}", *host]
    failures = []
    dependencies = [
        ("libevent", [*common, "--disable-shared", "--enable-static",
                      "--disable-openssl", "--disable-thread-support",
                      "--disable-libevent-regress", "--disable-samples"]),
        ("ncurses", [*common, "--without-shared", "--without-debug",
                     "--without-cxx", "--without-cxx-binding", "--without-ada",
                     "--without-manpages", "--without-tests", "--enable-widec",
                     "--with-termlib=tinfow", "--enable-pc-files", "--enable-mixed-case",
                     *(["--without-progs"] if args.native else [])]),
    ]
    for name, options in dependencies:
        if args.terminfo and name != "ncurses":
            continue
        try:
            build(name, options, env, mode)
        except RuntimeError as error:
            failures.append(str(error))
    if failures:
        raise SystemExit("\n".join(failures))
    if args.terminfo:
        names = ("xterm", "xterm-256color", "screen", "screen-256color",
                 "tmux", "tmux-256color")
        destination = OUT / "terminfo-native"
        destination.mkdir(exist_ok=True)
        for name in names:
            for leaf in (name[0], f"{ord(name[0]):02x}"):
                previous = destination / leaf / name
                if previous.exists():
                    previous.unlink()
        command([OUT / "host/ncurses/progs/tic", "-x", "-e", ",".join(names),
                 "-o", destination, OUT / "ncurses-6.5/misc/terminfo.src"],
                ROOT, env, OUT / "terminfo-native.log")
        entries = [path for path in destination.rglob("*") if path.is_file()]
        if {path.name for path in entries} != set(names):
            raise ValueError("selected terminfo entries are missing or unexpected")
        for path in sorted(entries):
            data = path.read_bytes()
            if (path.parent.name != path.name[0] or path.is_symlink() or len(data) < 12
                    or int.from_bytes(data[:2], "little") not in (282, 542)):
                raise ValueError(f"invalid regular compiled terminfo entry: {path}")
            print(f"PASS genuine terminfo {path.name}: {len(data)} bytes")
        return
    if args.native:
        env["LIBS"] = (
            f"-Wl,--start-group {ROOT}/build/c/libminikc.a "
            "-ltinfow -levent_core -Wl,--end-group")
        env["LIBTINFO_CFLAGS"] = f"-I{prefix}/include -I{prefix}/include/ncursesw"
        env["LIBTINFO_LIBS"] = f"-L{prefix}/lib -ltinfow"
        env["CFLAGS"] += " -Werror=implicit-function-declaration"
    command(["autoreconf", "-fi"], OUT / "tmux-3.5a", env,
            OUT / mode / "autoconf.log")
    directory = build("tmux", [*common, "--enable-static", "--disable-utf8proc",
                              "--disable-sixel", "--disable-utempter",
                              "--disable-systemd"], env, mode, install=False)
    if args.native:
        command(["x86_64-linux-gnu-readelf", "-lW", directory / "tmux"],
                directory, env, OUT / mode / "elf.log")
    else:
        # Version only: this does not create a session or start a host server.
        command([directory / "tmux", "-V"], directory, env, OUT / mode / "version.log")
        print((OUT / mode / "version.log").read_text().strip())


if __name__ == "__main__":
    main()
