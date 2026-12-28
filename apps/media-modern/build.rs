use std::{env, path::Path, process::Command};

pub fn build(out: &Path, native: bool) {
    let cc = env::var("MINIK_CC")
        .unwrap_or_else(|_| if native { "x86_64-linux-gnu-gcc" } else { "cc" }.into());
    let ar = env::var("MINIK_AR")
        .unwrap_or_else(|_| if native { "x86_64-linux-gnu-ar" } else { "ar" }.into());
    let mut objects = Vec::new();
    for (index, source) in include_str!("sources.txt")
        .lines()
        .map(|name| format!("media-modern/vendor/{name}"))
        .chain(["media-modern/decoder.c".into()])
        .enumerate()
    {
        let object = out.join(format!("modern-{index}.o"));
        let mut command = Command::new(&cc);
        command.args([
            "-std=c11",
            "-D_POSIX_C_SOURCE=200809L",
            "-O2",
            "-fno-strict-aliasing",
            "-fno-builtin",
            "-fno-stack-protector",
            "-ffunction-sections",
            "-fdata-sections",
            "-fstack-usage",
            "-DNDEBUG",
            "-DOVERRIDE_celt_fatal",
            "-Dmalloc=minik_modern_malloc",
            "-Dcalloc=minik_modern_calloc",
            "-Drealloc=minik_modern_realloc",
            "-Dfree=minik_modern_free",
            "-Dqsort=minik_modern_qsort",
            "-Dvsnprintf=minik_modern_vsnprintf",
            "-Dabs=minik_modern_abs",
            "-Dstrtod=minik_modern_nan",
            "-Imedia-modern/include",
            "-Imedia-modern/vendor/vpx",
            "-Imedia-modern/vendor/opus",
            "-Imedia-modern/vendor/opus/include",
            "-Imedia-modern/vendor/opus/celt",
            "-Imedia-modern/vendor/opus/silk",
            "-Imedia-modern/vendor/opus/silk/fixed",
            "-Imedia-modern/vendor/opus/dnn",
            "-Imedia-modern/vendor/nestegg/include",
        ]);
        if source.contains("/opus/") {
            command.args([
                "-DHAVE_CONFIG_H",
                "-include",
                "media-modern/vendor/opus/config.h",
            ]);
        }
        if native {
            command.args([
                "-ffreestanding",
                "-fno-pie",
                "-mno-red-zone",
                "-mno-avx",
                "-I../user/c/include",
            ]);
        }
        if env::var_os("MINIK_MODERN_STACK_PROFILE").is_some() {
            command.args(["-finstrument-functions", "-DMINIK_MODERN_STACK_PROFILE=1"]);
        }
        assert!(
            command
                .args(["-c", &source, "-o"])
                .arg(&object)
                .status()
                .expect("compile modern media")
                .success(),
            "{source}"
        );
        objects.push(object);
    }
    assert!(Command::new(ar)
        .arg("crs")
        .arg(out.join("libminik_modern.a"))
        .args(objects)
        .status()
        .expect("archive modern media")
        .success());
    println!("cargo:rustc-link-lib=static=minik_modern");
    println!("cargo:rerun-if-changed=media-modern");
    println!("cargo:rerun-if-env-changed=MINIK_MODERN_STACK_PROFILE");
}
