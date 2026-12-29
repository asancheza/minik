#!/usr/bin/env python3
"""Rust-only x86_64-unknown-none metadata check; NOT linking, an ISO or execution."""
from pathlib import Path
import json
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
TARGET = "x86_64-unknown-none"
OUT = ROOT / "target/recorder-native"


def run(*args):
    subprocess.run(args, cwd=ROOT, check=True)


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    deps = OUT / "deps"
    with tempfile.TemporaryDirectory(prefix="minik-recorder-check-") as directory:
        manifest = Path(directory)
        (manifest / "src").mkdir()
        (manifest / "Cargo.toml").write_text(
            '[package]\nname="minik-recorder-check"\nversion="0.0.0"\nedition="2021"\n'
            '[workspace]\n[dependencies]\n'
            f'minik-json={{path={json.dumps(str(ROOT / "packages/json"))}}}\n'
            f'minik-pkg={{path={json.dumps(str(ROOT / "packages/pkg"))}}}\n'
            'libm="=0.2.16"\n'
            'ttf-parser={version="=0.25.1",default-features=false,features=["no-std-float","variable-fonts"]}\n')
        (manifest / "src/lib.rs").write_text("#![no_std]\n")
        run("cargo", "check", "--offline", "--manifest-path", str(manifest / "Cargo.toml"),
            "--target", TARGET, "--target-dir", str(deps))
    depdir = deps / TARGET / "debug/deps"

    def dependency(name):
        found = list(depdir.glob(f"lib{name}-*.rmeta"))
        assert len(found) == 1, (name, found)
        return str(found[0])

    def check(name, path, externs=(), features=(), binary=False):
        command = ["rustc", "--edition=2021", "--target", TARGET, "-C", "panic=abort",
                   "--crate-name", name, "--crate-type", "bin" if binary else "rlib",
                   path, "--emit=metadata", "-o", str(OUT / f"lib{name}.rmeta"),
                   "-L", f"dependency={OUT}", "-L", f"dependency={depdir}"]
        for crate, artifact in externs:
            command.extend(["--extern", f"{crate}={artifact}"])
        for feature in features:
            command.extend(["--cfg", f'feature="{feature}"'])
        run(*command)

    abi = ("minik_abi", str(OUT / "libminik_abi.rmeta"))
    user = ("minik_user", str(OUT / "libminik_user.rmeta"))
    gui = ("minik_gui", str(OUT / "libminik_gui.rmeta"))
    mail = ("minik_mail", str(OUT / "libminik_mail.rmeta"))
    common = [(name, dependency(name)) for name in ("minik_json", "minik_pkg", "libm", "ttf_parser")]
    check("minik_abi", "abi/src/lib.rs")
    check("minik_user", "user/src/lib.rs", [abi])
    check("minik_gui", "packages/gui/src/lib.rs", [user], ["native"])
    check("minik_mail", "packages/mail/src/lib.rs", [user, common[0]], ["native"])
    check("minik_apps", "apps/src/lib.rs", common + [user, gui, mail])
    check("minikwm", "apps/src/bin/minikwm.rs",
          common + [user, gui, mail, ("minik_apps", str(OUT / "libminik_apps.rmeta"))], binary=True)
    print("PASS Rust metadata: real native ABI/user/gui/mail/apps/minikwm; no C link, ISO or runtime qualification")


if __name__ == "__main__":
    main()
