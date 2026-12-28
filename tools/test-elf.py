#!/usr/bin/env python3
"""Run the actual pure kernel ELF budget planner on the native host target."""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path,
                        help="inspect an ELF with the actual native budget planner")
    parser.add_argument("--profile", choices=["light", "large", "private"], default="large",
                        help="admission profile for --image (default: large)")
    args = parser.parse_args()
    built = subprocess.run(
        ["cargo", "build", "--offline", "-p", "minik-abi",
         "--config", 'profile.dev.panic="unwind"', "--message-format=json"],
        cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True)
    libraries = [
        Path(name)
        for line in built.stdout.splitlines()
        for record in [json.loads(line)]
        if record.get("reason") == "compiler-artifact" and record["target"]["name"] == "minik_abi"
        for name in record["filenames"] if name.endswith(".rlib")
    ]
    if len(libraries) != 1:
        raise RuntimeError(f"expected exactly one ABI library: {libraries}")
    (ROOT / "build").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="elf-tests-", dir=ROOT / "build") as directory:
        binary = Path(directory) / "tests"
        if args.image:
            source = Path(directory) / "inspect.rs"
            source.write_text(
                f'#[path = {json.dumps(str(ROOT / "kernel/src/elf.rs"))}] mod elf;\n'
                f'fn main() {{\n    let profile = elf::Profile::{args.profile.upper()};\n'
                r'''
    let path = std::env::args_os().nth(1).expect("image argument");
    let data = std::fs::read(path).expect("read original ELF");
    let mut plan = elf::Plan::new(&data[..data.len().min(64)], data.len(), profile)
        .expect("native ELF header");
    for index in 0..plan.headers {
        let offset = plan.offset + index * 56;
        plan.push(&data[offset..offset + 56], data.len()).expect("ELF segment");
    }
    let image = plan.required_pages(0).expect("image ownership");
    let heap = plan.validate_budget(profile).expect("native admission");
    println!("{{\"required_image_pages\":{},\"required_with_heap_pages\":{},\"quota\":{},\"file_limit_bytes\":{}}}",
        image, heap, profile.pages, profile.file_bytes);
}
'''
            )
            subprocess.run(["rustc", "--edition=2021", source,
                            "--extern", f"minik_abi={libraries[0]}", "-o", binary],
                           check=True, cwd=ROOT)
            print(subprocess.check_output([binary, args.image.resolve()], text=True), end="")
            return
        subprocess.run(["rustc", "--test", "--edition=2021", ROOT / "kernel/src/elf.rs",
                        "--extern", f"minik_abi={libraries[0]}", "-o", binary],
                       check=True, cwd=ROOT)
        subprocess.run([binary], check=True, cwd=ROOT)


if __name__ == "__main__":
    main()
