#!/usr/bin/env python3
"""Verify official Vim source, then create the Minik-specific build tree."""
import hashlib
import inspect
import re
from pathlib import Path
import shutil
import tarfile
import urllib.request

ROOT = Path(__file__).resolve().parents[2]
BUILD = ROOT / "build/vim"
ARCHIVE = BUILD / "vim-v9.1.0000.tar.gz"
SHA256 = "8d2a74e358be9cf260174e15e2e29dba4773f2670718b5bf728db6f54b90e25d"
URL = "https://codeload.github.com/vim/vim/tar.gz/refs/tags/v9.1.0000"


def replace(path, old, new):
    text = path.read_text()
    if text.count(old) != 1:
        raise RuntimeError(f"{path}: expected exactly one patch anchor")
    path.write_text(text.replace(old, new))


def body(path, name, implementation):
    """Gate a complete upstream function, without altering its other ports."""
    text = path.read_text()
    pattern = rf"(\n{name}\([^{{]*\n\{{\n)(.*?)(\n\}})"
    matches = list(re.finditer(pattern, text, re.S))
    if len(matches) != 1:
        raise RuntimeError(f"{path}: expected one {name} function")
    match = matches[0]
    new = (match[1] + "#ifdef MINIK\n" + implementation +
           "\n#else\n" + match[2] + "\n#endif" + match[3])
    path.write_text(text[:match.start()] + new + text[match.end():])


def main():
    BUILD.mkdir(parents=True, exist_ok=True)
    if not ARCHIVE.exists():
        with urllib.request.urlopen(URL, timeout=60) as response:
            ARCHIVE.write_bytes(response.read())
    if hashlib.sha256(ARCHIVE.read_bytes()).hexdigest() != SHA256:
        raise RuntimeError("official Vim archive SHA-256 mismatch")
    source = BUILD / "vim-9.1.0000"
    if source.exists():
        shutil.rmtree(source)
    with tarfile.open(ARCHIVE) as archive:
        for member in archive.getmembers():
            parts = Path(member.name).parts
            if (member.name.startswith("/") or ".." in parts or
                    not parts or parts[0] != "vim-9.1.0000" or
                    not (member.isfile() or member.isdir())):
                raise RuntimeError("unsafe source archive path")
        options = {"filter": "data"} if "filter" in inspect.signature(archive.extractall).parameters else {}
        archive.extractall(BUILD, **options)
    src = source / "src"
    if (source / "LICENSE").read_bytes() != (ROOT / "user/editors/upstream/VIM-LICENSE").read_bytes():
        raise RuntimeError("retained Vim license differs from official source")
    replace(src / "vim.h", '#include "feature.h"',
            '#include "feature.h"\n#ifdef MINIK\n'
            '# undef FEAT_TITLE\n# undef FEAT_MOUSE\n# undef FEAT_WRITEBACKUP\n'
            '# include "os_minik.h"\n#endif')
    replace(src / "proto.h", "# ifdef AMIGA",
            '# ifdef MINIK\n#  include "os_minik.pro"\n# endif\n# ifdef AMIGA')
    replace(src / "errors.h",
            "#if defined(AMIGA) || defined(MACOS_X) || defined(MSWIN)  \\",
            "#if defined(MINIK) || defined(AMIGA) || defined(MACOS_X) || defined(MSWIN)  \\")
    replace(src / "main.c", "vim_ignored = dup(2);",
            "#ifdef MINIK\n    vim_ignored = dup2(2, 0);\n"
            "#else\n    vim_ignored = dup(2);\n#endif")
    replace(src / "memline.c", "mch_get_host_name(b0p->b0_hname, B0_HNAME_SIZE);",
            "#ifndef MINIK\n    mch_get_host_name(b0p->b0_hname, B0_HNAME_SIZE);\n#endif")
    replace(src / "fileio.c", "#define USE_MCH_ACCESS",
            "#ifndef MINIK\n#define USE_MCH_ACCESS\n#endif")
    for feature in ("title", "mouse"):
        replace(src / "version.c", f'"+{feature}",',
                f'#ifdef MINIK\n\t"-{feature}",\n#else\n\t"+{feature}",\n#endif')
    body(src / "option.c", "did_set_swapfile",
         "    if (curbuf->b_p_swf) {\n"
         "        curbuf->b_p_swf = FALSE;\n"
         '        return "Minik: disk swapfiles are unavailable";\n'
         "    }\n"
         "    return NULL;")
    replace(src / "memline.c", "    if (cmdmod.cmod_flags & CMOD_NOSWAPFILE)",
            "#ifdef MINIK\n    buf->b_p_swf = FALSE;\n#endif\n"
            "    if (cmdmod.cmod_flags & CMOD_NOSWAPFILE)")
    replace(src / "optiondefs.h",
            "(char_u *)&p_swf, PV_SWF, did_set_swapfile, NULL,\n"
            "\t\t\t    {(char_u *)TRUE, (char_u *)0L}",
            "(char_u *)&p_swf, PV_SWF, did_set_swapfile, NULL,\n"
            "#ifdef MINIK\n\t\t\t    {(char_u *)FALSE, (char_u *)0L}\n"
            "#else\n\t\t\t    {(char_u *)TRUE, (char_u *)0L}\n#endif\n")
    body(src / "memline.c", "set_b0_fname",
         "    /* No disk swapfile on Minik; retain only the real buffer name. */\n"
         "    if (buf->b_ffname != NULL)\n"
         "        vim_strncpy(b0p->b0_fname, buf->b_ffname, B0_FNAME_SIZE_CRYPT - 1);")
    body(src / "memline.c", "ml_open_file",
         "    buf->b_p_swf = FALSE; /* Disk swap requires atomic exclusive-create. */")
    body(src / "memline.c", "ml_recover",
         '    emsg("Minik: swap recovery is unavailable");')
    body(src / "memline.c", "swapfile_info",
         '    emsg("Minik: swapfile inspection is unavailable");\n    return 0;')
    body(src / "memline.c", "attention_message",
         '    emsg("Minik: swapfiles are unavailable");')
    body(src / "memline.c", "ml_sync_all",
         "    /* All Minik memlines are in memory; normal saves use native fsync. */")
    body(src / "fileio.c", "time_differs",
         '    emsg("Minik: filesystem timestamp comparison is unavailable");\n'
         "    return TRUE;")
    replace(src / "fileio.c", "    buf->b_mtime = (long)st->st_mtime;",
            "#ifndef MINIK\n    buf->b_mtime = (long)st->st_mtime;\n#endif")
    body(src / "fileio.c", "buf_check_timestamp",
         "    stat_T st;\n"
         "    if (buf->b_ffname == NULL || buf->b_ml.ml_mfp == NULL) return 0;\n"
         "    if (mch_stat((char *)buf->b_ffname, &st) < 0) {\n"
         "        if (errno != ENOENT) { emsg(strerror(errno)); return 2; }\n"
         "        return 0;\n"
         "    }\n"
         "    if (st.st_size != buf->b_orig_size) {\n"
         '        emsg("Minik: file size changed outside Vim; use :e! or :w!");\n'
         "        return 2;\n"
         "    }\n"
         "    return 0;")
    body(src / "bufwrite.c", "check_mtime",
         "    if (st->st_size == buf->b_orig_size) return OK;\n"
         '    emsg("Minik: file size changed outside Vim; use :e! or :w!");\n'
         "    return FAIL;")
    replace(src / "bufwrite.c",
            ", perm < 0 ? 0666 : (perm & 0777))) < 0)",
            ",\n#ifdef MINIK\n"
            "                0644 /* Native creation mode; existing mode is preserved. */\n"
            "#else\n                perm < 0 ? 0666 : (perm & 0777)\n"
            "#endif\n                )) < 0)")
    replace(src / "bufwrite.c", "(void)mch_setperm(wfname, perm);",
            "#ifdef MINIK\n"
            "            if (mch_setperm(wfname, perm) == FAIL) {\n"
            '                errmsg = (char_u *)"Minik: cannot preserve file mode";\n'
            "                end = 0;\n"
            "            }\n"
            "#else\n            (void)mch_setperm(wfname, perm);\n#endif")
    shutil.copyfile(ROOT / "user/editors/vim-config.h", src / "auto/config.h")
    shutil.copyfile(ROOT / "user/editors/os_minik.h", src / "os_minik.h")
    (src / "auto/pathdef.c").write_text(
        '#include "vim.h"\n'
        'char_u *default_vim_dir = (char_u *)"/share/vim";\n'
        'char_u *default_vimruntime_dir = (char_u *)"/share/vim";\n'
        'char_u *all_cflags = (char_u *)"Minik native tiny";\n'
        'char_u *all_lflags = (char_u *)"Minik static ABI";\n'
        'char_u *compiled_user = (char_u *)"Minik";\n'
        'char_u *compiled_sys = (char_u *)"Minik";\n')
    prototypes = (src / "proto/os_amiga.pro").read_text()
    prototypes = "\n".join(line for line in prototypes.splitlines()
                           if not line.startswith(("char_u *mch_getenv", "int mch_setenv")))
    (src / "proto/os_minik.pro").write_text(prototypes + "\n")
    basic = (src / "Makefile").read_text().split("BASIC_SRC = ", 1)[1].split("\n\n", 1)[0]
    files = basic.replace("\\", "").split()
    files = [f for f in files if f.endswith(".c") and f != "os_unix.c"]
    (BUILD / "sources.mk").write_text("VIM_SOURCES := " + " ".join(files) + "\n")
    shutil.copyfile(source / "LICENSE", BUILD / "VIM-LICENSE")
    (BUILD / ".sources-ready").touch()


if __name__ == "__main__":
    main()
