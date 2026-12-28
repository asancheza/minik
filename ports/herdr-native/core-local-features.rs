#![cfg(not(feature = "remote"))]

use serde_json::Value;
use std::process::Command;

#[test]
fn local_build_preserves_the_original_openrpc_schema() {
    let generated = serde_json::to_string_pretty(&herdr_core::api::openrpc()).unwrap() + "\n";
    assert_eq!(generated, include_str!("../../../schema/hc.openrpc.json"));
}

#[test]
fn absent_remote_operations_fail_without_autostarting_a_core() {
    let socket = std::env::temp_dir().join(format!("hc-local-gates-{}.sock", std::process::id()));
    assert!(!socket.exists());
    for args in [["--json", "network", "status"].as_slice(), ["--json", "login"].as_slice()] {
        let output = Command::new(env!("CARGO_BIN_EXE_herdr-core"))
            .args(args)
            .env("HC_SOCKET", &socket)
            .env("HC_SESSION", "local-gates")
            .output()
            .unwrap();
        assert!(!output.status.success());
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["error"]["kind"], "unavailable", "{error}");
        assert_eq!(error["error"]["message"], "remote backend is not compiled");
        assert!(!socket.exists(), "an absent remote operation must not start a daemon");
    }
}
