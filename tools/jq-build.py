#!/usr/bin/env python3
"""Build real upstream jq/Oniguruma against Minik libc, never the host libc."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("stage_user", ROOT / "tools/stage_user.py")
stage = importlib.util.module_from_spec(spec)
spec.loader.exec_module(stage)
spec = importlib.util.spec_from_file_location("jq_sources", ROOT / "tools/jq-sources.py")
sources = importlib.util.module_from_spec(spec)
spec.loader.exec_module(sources)


def run(command, **kwargs):
    kwargs.setdefault("cwd", ROOT)
    return subprocess.run(command, check=True, **kwargs)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def extract(source, destination, downloads):
    archive_path = downloads / source["url"].rsplit("/", 1)[1]
    if digest(archive_path) != source["sha256"]:
        raise ValueError(f"checksum mismatch: {archive_path}")
    with tarfile.open(archive_path, "r:gz") as archive:
        sources.extract_verified(archive, destination, source["root"])
    return destination / source["root"]


def build(args):
    manifest = json.loads((ROOT / "user/jq/sources.json").read_text())
    config = json.loads((ROOT / "user/jq/build.json").read_text())
    output = ROOT / "build/ports-jq"
    output.mkdir(parents=True, exist_ok=True)
    library = ROOT / "build/c/libminikc.a"
    startup = ROOT / "build/c/crt0.o"
    run(["make", "-j2", "c-library", f"MINIK_CC={args.cc}", f"MINIK_AR={args.ar}"])
    symbols = set(run([args.nm, "--defined-only", str(library)],
                      capture_output=True, text=True).stdout.split())
    gcc_include = run([args.cc, "-print-file-name=include"],
                      capture_output=True, text=True).stdout.strip()
    flags = config["cflags"] + ["-Iuser/c/include", "-isystem", gcc_include]
    with tempfile.TemporaryDirectory(prefix="compile-", dir=output) as directory:
        work = Path(directory)
        trees = {source["name"]: extract(source, work, output / "downloads")
                 for source in manifest["sources"]}
        jq, onig = trees["jq"], trees["oniguruma"]
        run(["git", "apply", "--recount", str(ROOT / "user/jq/minik.patch")],
            cwd=jq, env={**os.environ, "GIT_CEILING_DIRECTORIES": str(ROOT)})
        generated = work / "config"
        generated.mkdir()
        common = {
            "MINIK": 1, "IEEE_8087": 1, "USE_DECNUM": 1, "HAVE_LIBONIG": 1,
            "HAVE_STDINT_H": 1, "HAVE_STDIO_H": 1, "HAVE_STDLIB_H": 1,
            "HAVE_STRING_H": 1, "HAVE_SYS_STAT_H": 1, "HAVE_SYS_TYPES_H": 1,
            "HAVE_UNISTD_H": 1, "HAVE_INTTYPES_H": 1,
            "SIZEOF_INT": 4, "SIZEOF_LONG": 8, "SIZEOF_LONG_LONG": 8, "SIZEOF_VOIDP": 8,
            "PACKAGE": '"jq"', "PACKAGE_VERSION": '"1.8.2"'
        }
        # Optional libm builtins keep upstream's explicit unavailable-function errors.
        math_names = set()
        for line in (jq / "src/libm.h").read_text().splitlines():
            if line.startswith("LIBM_") and "_NO(" not in line:
                math_names.add(line.split("(")[1].split(",")[0].rstrip(")"))
        for name in math_names | {"memmem", "isatty", "atexit", "getentropy"}:
            if name in symbols:
                common["HAVE_" + name.upper()] = 1
        header = generated / "config.h"
        header.write_text("".join(f"#define {key} {value}\n" for key, value in sorted(common.items())))
        (jq / "src/version.h").write_text('#define JQ_VERSION "1.8.2"\n')
        (jq / "src/config_opts.inc").write_text(
            '#define JQ_CONFIG "Minik static; Oniguruma 6.9.10; decNumber; single-thread; SSE2"\n')
        (jq / "src/builtin.inc").write_text(
            ",".join(str(byte) for byte in (jq / "src/builtin.jq").read_bytes()) + "\n")
        check = generated / "abi.c"
        check.write_text(
            '_Static_assert(sizeof(int)==4 && sizeof(long)==8 && sizeof(void*)==8, "LP64");\n'
            '#if __BYTE_ORDER__ != __ORDER_LITTLE_ENDIAN__\n#error Minik requires LE\n#endif\n')
        run([args.cc, *flags, "-c", str(check), "-o", str(generated / "abi.o")])
        include = ["-I" + str(generated), "-include", str(header),
                   "-I" + str(jq), "-I" + str(jq / "src"), "-I" + str(jq / "vendor"),
                   "-I" + str(onig / "src")]
        flags += [f"-ffile-prefix-map={work}=upstream", f"-ffile-prefix-map={ROOT}=."]
        units = [jq / name for name in config["jq_sources"]]
        units += [onig / "src" / name for name in config["oniguruma_sources"]]
        units += [ROOT / "user/jq/dtoa-context.c", jq / "src/lexer.c", jq / "src/parser.c"]
        objects = [work / f"unit-{index}.o" for index in range(len(units))]

        def compile_unit(item):
            source, obj = item
            run([args.cc, *flags, *include, "-c", str(source), "-o", str(obj)])

        with ThreadPoolExecutor(max_workers=2) as pool:
            list(pool.map(compile_unit, zip(units, objects)))
        if "getentropy" not in symbols:
            raise ValueError("Minik libc prerequisite missing: getentropy (no fake hash entropy)")
        executable = work / "jq.debug"
        run([args.cc, *config["ldflags"], str(startup), *map(str, objects),
             str(library), "-lgcc", "-Wl,-Map," + str(output / "jq.map"),
             "-o", str(executable)])
        stripped = work / "jq"
        run([args.strip, "--strip-all", "-o", str(stripped), str(executable)])
        stage.verify(executable.read_bytes(), stripped.read_bytes())
        _, segments = stage.load_image(stripped.read_bytes())
        pages = set()
        for address, _, _, memsz, _, _, _ in segments:
            pages.update(range(address // 4096, (address + memsz + 4095) // 4096))
        report = {
            "target": config["target"], "stripped_bytes": stripped.stat().st_size,
            "elf_loaded_pages": len(pages), "elf_loaded_bytes": len(pages) * 4096,
            "runtime_allocations": None, "native_tests": "not run",
            "sources": manifest["sources"], "build_manifest_sha256": digest(ROOT / "user/jq/build.json"),
            "patch_sha256": digest(ROOT / "user/jq/minik.patch"),
            "libminikc_sha256": digest(library), "crt0_sha256": digest(startup),
            "compiler": run([args.cc, "--version"], capture_output=True, text=True).stdout.splitlines()[0],
            "enabled_features": common
        }
        for name in ("COPYING",):
            (output / f"jq-{name}").write_bytes((jq / name).read_bytes())
            (output / f"oniguruma-{name}").write_bytes((onig / name).read_bytes())
        executable.replace(output / "jq.debug")
        stripped.replace(output / "jq")
        report["artifact_sha256"] = digest(output / "jq")
        (output / "measurement.json").write_text(json.dumps(report, indent=2) + "\n")
        print(json.dumps(report, indent=2))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("cc", "ar", "nm", "strip"):
        suffix = "gcc" if name == "cc" else name
        parser.add_argument("--" + name, default="x86_64-linux-gnu-" + suffix)
    build(parser.parse_args())


if __name__ == "__main__":
    main()
