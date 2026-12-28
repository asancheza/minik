#!/usr/bin/env python3
"""Test portable adapters with explicit host-only syscall record fixtures."""
from pathlib import Path
import argparse
import subprocess
from build import RUNE_SOURCES

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "build/tmux/tests"

def ncurses():
    OUT.mkdir(parents=True, exist_ok=True)
    source = ROOT / "build/tmux/ncurses-6.5"
    host = ROOT / "build/tmux/host/ncurses"
    flags = ["-O2", "-DHAVE_CONFIG_H", "-DMINIK",
             "-I" + str(host / "include"), "-I" + str(source / "include"),
             "-I" + str(source / "ncurses")]
    reader = OUT / "read-entry.o"
    subprocess.run(["gcc", *flags, "-Dmalloc=tmux_ncurses_malloc",
                    "-Dfree=tmux_ncurses_free", "-c",
                    source / "ncurses/tinfo/read_entry.c", "-o", reader], check=True)
    subprocess.run(["gcc", *flags, ROOT / "user/tmux/test-ncurses.c", reader,
                    host / "lib/libtinfow.a", "-o", OUT / "test-ncurses"], check=True)
    subprocess.run([OUT / "test-ncurses",
                    ROOT / "build/tmux/terminfo-native/x/xterm"], check=True)


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    symbols = [
        "errno", "poll", "ioctl", "tcgetattr", "tcsetattr", "tcflush", "tcdrain",
        "cfgetospeed", "cfgetispeed", "cfsetospeed", "cfsetispeed",
        "dup", "getdtablesize", "getdtablecount", "getuid", "geteuid", "getgid",
        "getegid", "getpeereid", "clock_gettime", "clock_getres", "sscanf", "vsscanf",
        "mbrtowc", "mbrlen", "mbsinit", "wcrtomb", "wcwidth", "wcswidth",
        "wcslen", "wcscmp", "wcscpy", "wcsncpy", "wmemcpy", "wmemmove", "wmemset",
        "mbstowcs", "wcstombs", "btowc", "wctob", "strtod", "strtoll", "strtoull",
        "socketpair", "sendmsg", "recvmsg", "readv", "writev", "read", "write", "close",
        "sigaction", "sigemptyset", "sigfillset", "sigaddset", "sigdelset", "sigismember",
        "sigprocmask", "signal", "kill", "killpg", "raise", "setsid", "setpgid", "getppid",
        "tcgetpgrp", "tcsetpgrp", "strsignal", "mbtowc", "wctomb", "wctype", "iswctype",
        "towlower", "towupper", "fnmatch", "shutdown",
        "time", "difftime", "gettimeofday", "gmtime_r", "gmtime", "localtime_r",
        "localtime", "mktime", "tzset", "strftime", "getentropy",
    ]
    flags = ["-std=c11", "-O2", "-fno-builtin", "-Wall", "-Wextra", "-Werror",
             "-I" + str(ROOT / "user/tmux/include"), "-I" + str(ROOT / "user/c/include")]
    flags += [f"-D{name}=tmux_test_{name}" for name in symbols]
    width = OUT / "width.o"
    subprocess.run(["gcc", "-std=c11", "-I" + str(ROOT / "user/tmux/include"),
                    "-I" + str(ROOT / "user/c/include"), "-Dwcwidth=minik_unicode_width",
                    "-c", ROOT / "user/tmux/upstream/musl-width/wcwidth.c", "-o", width], check=True)
    sources = ["native.c", "utf8.c", "scan.c", "ipc.c", "process.c", "unicode.c",
               "portable.c", "test-port.c"]
    matcher = OUT / "fnmatch.o"
    subprocess.run(["gcc", *[flag for flag in flags if flag != "-Wextra"],
                    "-c", ROOT / "user/tmux/upstream/musl-width/fnmatch.c", "-o", matcher], check=True)
    subprocess.run(["gcc", *flags, *[str(ROOT / "user/tmux" / name) for name in sources],
                    matcher,
                    *[str(ROOT / f"user/c/upstream/sbase/libutf/{name}.c") for name in RUNE_SOURCES],
                    ROOT / "user/c/convert.c", ROOT / "user/c/time.c",
                    width, "-lm", "-o", OUT / "test-port"], check=True)
    subprocess.run([OUT / "test-port"], check=True)
    env_flags = [*flags, *[f"-D{name}=tmux_test_{name}"
                          for name in ["getenv", "setenv", "unsetenv", "environ"]]]
    subprocess.run(["gcc", *env_flags, ROOT / "user/tmux/test-env.c",
                    ROOT / "user/c/environment.c", "-o", OUT / "test-env"], check=True)
    subprocess.run([OUT / "test-env"], check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ncurses", action="store_true")
    if parser.parse_args().ncurses:
        ncurses()
    else:
        main()
