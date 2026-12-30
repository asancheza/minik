use std::{env, path::PathBuf, process::Command};

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let status = Command::new("make")
        .args(["-s", "-C", "tls"])
        .arg(format!("OUT={}", out.display()))
        .status()
        .expect("run the freestanding TLS build");
    assert!(status.success(), "freestanding TLS build failed");
    let ssh_out = out.join("ssh");
    let status = Command::new("make")
        .args(["-s", "-C", "ssh"])
        .arg(format!("OUT={}", ssh_out.display()))
        .status()
        .expect("run the freestanding SSH build");
    assert!(
        status.success(),
        "freestanding SSH build failed; rebuild the development image from Dockerfile"
    );
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=minik_tls");
    println!("cargo:rustc-link-search=native={}", ssh_out.display());
    println!("cargo:rustc-link-lib=static=minik_ssh");
    println!("cargo:rerun-if-changed=tls");
    println!("cargo:rerun-if-changed=ssh");
    println!("cargo:rerun-if-changed=/opt/libssh2");
    println!("cargo:rerun-if-env-changed=MINIK_TLS_TEST_CA");
    println!("cargo:rerun-if-changed=/opt/mbedtls/include");
    println!("cargo:rerun-if-changed=/opt/mbedtls/library");
    println!("cargo:rerun-if-changed=/opt/certifi/certifi/cacert.pem");
    if let Some(path) = env::var_os("MINIK_TLS_TEST_CA") {
        println!("cargo:rerun-if-changed={}", PathBuf::from(path).display());
    }
}
