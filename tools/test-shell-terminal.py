#!/usr/bin/env python3
"""Host checks of actual vector parser and bounded cooked input state."""
import json
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent


def main():
    (ROOT / "build").mkdir(exist_ok=True)
    built = subprocess.run(
        ["cargo", "build", "--offline", "-p", "minik-abi",
         "--config", 'profile.dev.panic="unwind"', "--message-format=json"],
        cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True)
    artifacts = [
        Path(name) for line in built.stdout.splitlines()
        for message in [json.loads(line)]
        if message.get("reason") == "compiler-artifact"
        and message["target"]["name"] == "minik_abi"
        for name in message["filenames"] if name.endswith(".rlib")]
    assert len(artifacts) == 1, artifacts
    with tempfile.TemporaryDirectory(prefix="shell-terminal-", dir=ROOT / "build") as directory:
        source = Path(directory) / "checks.rs"
        source.write_text(
            "#![allow(dead_code)]\npub use minik_abi::*;\n"
            "pub type Result<T> = core::result::Result<T, i64>;\n"
            "fn result(_: i64) -> Result<usize> { panic!(\"guest-only\") }\n"
            "unsafe fn raw_syscall(_: u64, _: u64, _: u64, _: u64, _: u64) -> i64 { panic!(\"guest-only\") }\n"
            "mod serial { pub fn write(_: &[u8]) {} }\n"
            f'#[path = "{ROOT / "user/src/arguments.rs"}"] mod arguments;\n'
            f'#[path = "{ROOT / "user/src/shellinput.rs"}"] mod shellinput;\n'
            f'#[path = "{ROOT / "kernel/src/console.rs"}"] mod console;\n'
            r"""
#[test] fn quoted_empty_escaped_and_utf8() {
    let argv = arguments::parse(r#"probe "a b" '' c\ d 'x"y' "z'w" a""b é"#).unwrap();
    assert_eq!(argv.iter().collect::<Vec<_>>(), ["probe", "a b", "", "c d", "x\"y", "z'w", "ab", "é"]);
    for text in ["", "'' x", "probe 'x", "probe \"x", "probe x\\", "probe \0"] {
        assert!(arguments::parse(text).is_err(), "{text}");
    }
}
#[test] fn maximum_arguments_and_bytes() {
    let text = "a ".repeat(128);
    let argv = arguments::parse(&text).unwrap();
    assert_eq!(argv.count, 128);
    assert_eq!(arguments::parse(&"a".repeat(257)).err(), Some(INVALID));
    let argv = arguments::parse(&"x".repeat(256)).unwrap();
    assert_eq!(argv.iter().next().unwrap().len(), 256);
}
""")
        binary = Path(directory) / "checks"
        subprocess.run(["rustc", "--test", "--edition=2021", str(source),
                        "--extern", f"minik_abi={artifacts[0]}", "-o", str(binary)],
                       cwd=ROOT, check=True)
        subprocess.run([str(binary)], check=True)


if __name__ == "__main__":
    main()
