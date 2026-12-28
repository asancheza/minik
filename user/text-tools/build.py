#!/usr/bin/env python3
"""Offline pinned source preparation and independent native/host builds."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile

PORT = Path("user/text-tools")
BUILD = Path("build/text-tools")
MAWK = BUILD / "mawk-1.3.4-20250131"
SBASE = BUILD / "sbase"
MUSL = BUILD / "musl-1.2.5"


def run(args):
    subprocess.run([str(x) for x in args], check=True)


def replace(path, old, new):
    text = path.read_text()
    if text.count(old) != 1:
        raise RuntimeError(f"{path}: expected exactly one patch context")
    path.write_text(text.replace(old, new))


def prepare():
    BUILD.mkdir(parents=True, exist_ok=True)
    for source in json.loads((PORT / "sources.json").read_text())["sources"]:
        archive = PORT / "upstream" / source["file"]
        if hashlib.sha256(archive.read_bytes()).hexdigest() != source["sha256"]:
            raise RuntimeError(f"checksum mismatch: {archive}")
        with tarfile.open(archive) as tar:
            for member in tar.getmembers():
                parts = Path(member.name).parts
                if not parts or parts[0] != source["root"] or ".." in parts:
                    raise RuntimeError(f"unsafe source path: {member.name}")
                if member.issym() or member.islnk():
                    raise RuntimeError(f"unexpected source link: {member.name}")
            members = tar.getmembers()
            if source["root"] == "musl-1.2.5":
                members = [m for m in members if
                           m.name.startswith(("musl-1.2.5/src/regex/",
                                              "musl-1.2.5/src/setjmp/x86_64/")) or
                           m.name in ("musl-1.2.5/include/regex.h",
                                      "musl-1.2.5/COPYRIGHT")]
            elif source["root"] == "sbase":
                members = [m for m in members if
                           m.name.startswith(("sbase/libutf/", "sbase/libutil/")) or
                           (len(Path(m.name).parts) == 2 and
                            (m.name.endswith(".h") or
                             m.name in ("sbase/sed.c", "sbase/LICENSE")))]
            tar.extractall(BUILD, members=members)
    regex = (MUSL / "include/regex.h").read_text()
    regex = regex.replace("#include <features.h>", "#include <stddef.h>")
    regex = regex.replace("#include <bits/alltypes.h>", "typedef long regoff_t;")
    (BUILD / "include").mkdir(exist_ok=True)
    (BUILD / "include/regex.h").write_text(regex)
    # No silent -1 success-shaped result for an unavailable shell.
    replace(MAWK / "bi_funct.c", "    ret_val = -1;",
            '    rt_error("system() is not supported on Minik (no fork/exec)");\n'
            "    ret_val = -1;")
    # Minik stdio supplies checked setvbuf, not the void setbuf convenience API.
    replace(MAWK / "files.c", "\t    setbuf(retval, (char *) 0);",
            '\t    if (setvbuf(retval, NULL, _IONBF, 0))\n'
            '\t\trt_error("cannot configure terminal stream");')
    replace(MAWK / "init.c", "\tsetbuf(stdout, (char *) 0);",
            '\tif (setvbuf(stdout, NULL, _IONBF, 0))\n'
            '\t    rt_error("cannot configure stdout");')
    shutil.copyfile(PORT / "config.h", MAWK / "config.h")
    replace(MAWK / "fin.c", "#define JUMPSZ (BUFFSZ * 64)",
            "/* Keep the initial buffer below Minik's 64-page allocation ABI. */\n"
            "#define JUMPSZ BUFFSZ")
    replace(MAWK / "zmalloc.c", "out_of_mem(void)", "out_of_mem(size_t request)")
    replace(MAWK / "zmalloc.c", 'rt_error("%s", out);',
            'rt_error("%s (request=%zu bytes, errno=%d)", out, request, errno);')
    replace(MAWK / "zmalloc.c", 'compile_error("%s", out);',
            'compile_error("%s (request=%zu bytes, errno=%d)", out, request, errno);')
    text = (MAWK / "zmalloc.c").read_text()
    assert text.count("out_of_mem();") == 3
    text = text.replace("out_of_mem();", "out_of_mem(bytes);", 2)
    text = text.replace("out_of_mem();", "out_of_mem(new_size);")
    (MAWK / "zmalloc.c").write_text(text)
    replace(SBASE / "sed.c", "static void\ncompile(char *s, int isfile)",
            """static int
read_script_line(char **input, String *line)
{
	size_t len;
	if (!**input)
		return EOF;
	len = strcspn(*input, "\\n");
	if (line->cap < len + 1)
		resize((void **)&line->str, &line->cap, 1, len + 1, NULL);
	memcpy(line->str, *input, len);
	line->str[len] = '\\0';
	*input += len;
	if (**input == '\\n')
		++*input;
	return 0;
}

static void
compile(char *s, int isfile)""")
    replace(SBASE / "sed.c", "compile(char *s, int isfile)\n{\n\tFILE *f;",
            "compile(char *s, int isfile)\n{\n\tFILE *f = NULL;\n\tchar *script = s;")
    replace(SBASE / "sed.c",
            '\t\tf = fmemopen(s, strlen(s), "r");\n'
            '\t\tif (!f)\n\t\t\teprintf("fmemopen:");',
            "\t\t/* String scripts need no descriptor or temporary file. */")
    replace(SBASE / "sed.c", "while (read_line(f, &genbuf) != EOF)",
            "while ((isfile ? read_line(f, &genbuf) :\n"
            "\t        read_script_line(&script, &genbuf)) != EOF)")
    replace(SBASE / "sed.c", "!isascii(*s)", "(unsigned char)*s >= 128")
    replace(SBASE / "sed.c", "isascii(*p)", "(unsigned char)*p < 128")
    replace(SBASE / "sed.c", "\tfshut(f, s);", "\tif (f)\n\t\tfshut(f, s);")
    path = SBASE / "libutil/reallocarray.c"
    text = path.read_text()
    start = text.index("void *\nreallocarray(")
    end = text.index("void *\nereallocarray(", start)
    replace(path, text[start:end],
            "/* reallocarray is provided by the target C runtime. */\n\n")


def build(host):
    mode = "host" if host else "native"
    out = BUILD / mode
    out.mkdir(exist_ok=True)
    cc = os.environ.get("HOST_CC", "gcc") if host else os.environ.get(
        "MINIK_CC", "x86_64-linux-gnu-gcc")
    common = ["-std=c11", "-Os", "-ffunction-sections", "-fdata-sections",
              "-Werror=implicit-function-declaration",
              "-Werror=incompatible-pointer-types", "-Dhidden=",
              "-I" + str(BUILD / "include"), "-I" + str(PORT / "include")]
    if host:
        common += ["-D_GNU_SOURCE"]
    else:
        includes = subprocess.check_output(
            [cc, "-print-file-name=include"], text=True).strip()
        common += ["-ffreestanding", "-fno-builtin", "-fno-stack-protector",
                   "-fno-pie", "-mno-red-zone", "-march=x86-64",
                   "-mno-avx", "-mno-avx2", "-fno-asynchronous-unwind-tables",
                   "-fno-unwind-tables", "-nostdinc",
                   "-I" + str(PORT / "native-include"), "-Iuser/c/include",
                   "-isystem", includes, "-include", str(PORT / "native.h")]

    def compile(source, extra=(), tag=""):
        name = str(source).replace("/", "_")
        obj = out / (name + tag + ".o")
        run([cc, *common, *extra, "-c", source, "-o", obj])
        return obj

    regex_objects = [
        compile(MUSL / f"src/regex/{name}.c")
        for name in ("regcomp", "regexec", "regerror", "tre-mem")
    ] + [compile(PORT / "byte-locale.c")]
    sed_objects = [compile(SBASE / "sed.c")]
    sed_objects += [
        compile(SBASE / f"libutil/{name}.c")
        for name in ("ealloc", "eprintf", "eregcomp", "fshut", "reallocarray", "strlcat")
    ]
    sed_objects += [compile(source) for source in sorted((SBASE / "libutf").glob("*.c"))]
    mawk_flags = ["-I" + str(MAWK), "-DHAVE_CONFIG_H"]
    for helper, target in (("makebits", "makebits.h"), ("makescan", "scancode.c")):
        generator = out / helper
        run([os.environ.get("HOST_CC", "gcc"), "-I" + str(MAWK),
             "-DHAVE_CONFIG_H", MAWK / (helper + ".c"), "-o", generator])
        with (MAWK / target).open("w") as dest:
            subprocess.run([str(generator)], stdout=dest, check=True)
    names = ("parse scan memory main hash execute code da error init bi_vars cast "
             "print bi_funct kw jmp array field split re_cmpl regexp zmalloc fin "
             "files scancode matherr fcall version").split()
    mawk_objects = [compile(MAWK / (name + ".c"), mawk_flags) for name in names]
    if not host:
        mawk_objects += [compile(MUSL / f"src/setjmp/x86_64/{name}.s")
                         for name in ("setjmp", "longjmp")]
    for name, objects in (("sed", sed_objects + regex_objects), ("awk", mawk_objects)):
        flags = ["-Wl,--gc-sections"]
        if host:
            flags += ["-lm"]
        else:
            flags += ["-nostdlib", "-static", "-no-pie", "-Wl,-z,noexecstack",
                      "-Wl,--build-id=none,-T,user/linker.ld"]
            objects = [Path("build/c/crt0.o"), *objects, Path("build/c/libminikc.a")]
        run([cc, *objects, *flags, "-o", out / name])
        if not host:
            dist = BUILD / "dist"
            dist.mkdir(exist_ok=True)
            run(["x86_64-linux-gnu-strip", "-o", dist / name, out / name])
    if host:
        run([cc, compile(PORT / "regex-test.c"), *regex_objects,
             "-o", out / "regex-test"])
        heap_flags = ["-D" + name + "=minik_test_" + name for name in
                      ("malloc", "calloc", "realloc", "reallocarray", "free")]
        heap_runtime = [compile(Path("user/c/memory.c"), heap_flags, ".heap"),
                        compile(PORT / "test-minik-heap.c")]
        heap_objects = [compile(MAWK / (name + ".c"),
                                [*mawk_flags, *heap_flags], ".heap")
                        for name in names]
        run([cc, *heap_objects, *heap_runtime, "-Wl,--gc-sections", "-lm",
             "-o", out / "awk-minik-heap"])
        baseline = out / "fin-baseline.c"
        baseline.write_text((MAWK / "fin.c").read_text().replace(
            "#define JUMPSZ BUFFSZ", "#define JUMPSZ (BUFFSZ * 64)"))
        baseline_fin = compile(baseline, [*mawk_flags, *heap_flags])
        baseline_objects = [baseline_fin if name == "fin" else obj
                            for name, obj in zip(names, heap_objects)]
        run([cc, *baseline_objects, *heap_runtime, "-Wl,--gc-sections", "-lm",
             "-o", out / "awk-minik-heap-baseline"])
        run([cc, compile(PORT / "heap-contract-test.c"), *heap_runtime,
             "-o", out / "heap-contract-test"])
    licenses = BUILD / "licenses"
    licenses.mkdir(exist_ok=True)
    for source, name in ((MAWK / "COPYING", "MAWK-COPYING"),
                         (SBASE / "LICENSE", "SBASE-LICENSE"),
                         (MUSL / "COPYRIGHT", "MUSL-COPYRIGHT"),
                         (MUSL / "src/regex/regcomp.c", "TRE-NOTICE")):
        if name == "TRE-NOTICE":
            notice = source.read_text().split("*/", 1)[0] + "*/\n"
            (licenses / name).write_text(notice)
        else:
            shutil.copyfile(source, licenses / name)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--host", action="store_true")
    args = parser.parse_args()
    prepare()
    build(args.host)
