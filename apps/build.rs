use std::{env, path::PathBuf, process::Command};

fn main() {
    let native = env::var("CARGO_CFG_TARGET_OS").unwrap() == "none";
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let cc = env::var("MINIK_CC")
        .unwrap_or_else(|_| if native { "x86_64-linux-gnu-gcc" } else { "cc" }.into());
    let mut command = Command::new(cc);
    command.args([
        "-std=c11",
        "-O2",
        "-fno-strict-aliasing",
        "-ffunction-sections",
        "-fdata-sections",
        "-Wall",
        "-Wextra",
        "-c",
        "media/decoder.c",
        "-o",
    ]);
    command.arg(out.join("decoder.o"));
    if native {
        command.args([
            "-ffreestanding",
            "-fno-builtin",
            "-fno-stack-protector",
            "-fno-pie",
            "-mno-red-zone",
            "-mno-avx",
            "-I../user/c/include",
        ]);
    }
    assert!(command.status().expect("compile media decoder").success());
    let ar = env::var("MINIK_AR")
        .unwrap_or_else(|_| if native { "x86_64-linux-gnu-ar" } else { "ar" }.into());
    assert!(Command::new(ar)
        .arg("crs")
        .arg(out.join("libminik_media.a"))
        .arg(out.join("decoder.o"))
        .status()
        .expect("archive media decoder")
        .success());
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=minik_media");
    println!("cargo:rerun-if-changed=media");
    println!("cargo:rerun-if-env-changed=MINIK_CC");
    println!("cargo:rerun-if-env-changed=MINIK_AR");
    let cc = env::var("MINIK_CC")
        .unwrap_or_else(|_| if native { "x86_64-linux-gnu-gcc" } else { "cc" }.into());
    let mut image = Command::new(cc);
    image
        .args([
            "-std=c11",
            "-Os",
            "-fno-strict-aliasing",
            "-ffunction-sections",
            "-fdata-sections",
            "-Wall",
            "-Wextra",
            "-c",
            "image/decoder.c",
            "-o",
        ])
        .arg(out.join("image.o"));
    if native {
        image.args([
            "-ffreestanding",
            "-fno-builtin",
            "-fno-stack-protector",
            "-fno-pie",
            "-mno-red-zone",
            "-mno-avx",
            "-I../user/c/include",
        ]);
    }
    assert!(image.status().expect("compile image decoder").success());
    let ar = env::var("MINIK_AR")
        .unwrap_or_else(|_| if native { "x86_64-linux-gnu-ar" } else { "ar" }.into());
    assert!(Command::new(ar)
        .arg("crs")
        .arg(out.join("libminik_image.a"))
        .arg(out.join("image.o"))
        .status()
        .expect("archive image decoder")
        .success());
    println!("cargo:rustc-link-lib=static=minik_image");
    println!("cargo:rerun-if-changed=image");
}
