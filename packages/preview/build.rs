use std::{env,path::PathBuf,process::Command};
fn main() {
    let native = env::var("CARGO_CFG_TARGET_OS").unwrap() == "none";
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let cc = env::var("MINIK_CC").unwrap_or_else(|_| if native { "x86_64-linux-gnu-gcc" } else { "cc" }.into());
    let mut command = Command::new(cc);
    command.args(["-std=c11","-Os","-ffunction-sections","-fdata-sections","-fno-strict-aliasing",
        "-Wall","-Wextra","-c","../../apps/image/decoder.c","-o"]);
    command.arg(out.join("image.o"));
    if native { command.args(["-ffreestanding","-fno-builtin","-fno-stack-protector",
        "-fno-pie","-mno-red-zone","-mno-avx","-I../../user/c/include"]); }
    assert!(command.status().expect("compile shared image decoder").success());
    let ar = env::var("MINIK_AR").unwrap_or_else(|_| if native { "x86_64-linux-gnu-ar" } else { "ar" }.into());
    assert!(Command::new(ar).arg("crs").arg(out.join("libpreview_image.a"))
        .arg(out.join("image.o")).status().expect("archive shared image decoder").success());
    println!("cargo:rustc-link-search=native={}",out.display());
    println!("cargo:rustc-link-lib=static=preview_image");
    println!("cargo:rerun-if-changed=../../apps/image");
}
