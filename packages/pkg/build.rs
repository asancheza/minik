use std::{env, fs, path::PathBuf};

fn main() {
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let test_key = env::var_os("MINIK_PKG_TEST_KEY");
    let test_url = env::var("MINIK_PKG_TEST_URL").ok();
    let testing = test_key.is_some() || test_url.is_some();
    if testing {
        assert_eq!(
            env::var("MINIK_PKG_TESTING").as_deref(),
            Ok("1"),
            "test package trust requires explicit MINIK_PKG_TESTING=1"
        );
        assert!(
            env::var_os("MINIK_TLS_TEST_CA").is_some(),
            "test package trust requires isolated TLS test build"
        );
    }
    let key = test_key
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("trust/publisher.der"));
    let der = fs::read(&key)
        .expect("provision the pinned PUBLIC P-256 publisher.der before building pkg");
    let prefix = [
        0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08,
        0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00, 0x04,
    ];
    assert!(
        der.len() == 91 && der.starts_with(&prefix),
        "publisher must be P-256 SPKI DER"
    );
    fs::write(output.join("publisher.der"), der).unwrap();
    let url = test_url
        .as_deref()
        .unwrap_or("https://alejandrosanchezacosta.com/minik/pkg/");
    assert!(url.starts_with("https://") && url.ends_with('/') && url.len() < 512);
    fs::write(
        output.join("config.rs"),
        format!("pub const REPOSITORY: &str = {url:?};\npub const TESTING: bool = {testing};\n"),
    )
    .unwrap();
    println!("cargo:rerun-if-changed={}", key.display());
    for name in [
        "MINIK_PKG_TEST_KEY",
        "MINIK_PKG_TEST_URL",
        "MINIK_PKG_TESTING",
        "MINIK_TLS_TEST_CA",
    ] {
        println!("cargo:rerun-if-env-changed={name}");
    }
}
