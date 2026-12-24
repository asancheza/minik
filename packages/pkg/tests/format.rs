use minik_json::Token;
use minik_pkg::*;

fn catalog(entries: &str) -> String {
    format!(
        r#"{{"format":1,"arch":"x86_64","abi":1,"serial":7,"expires":1001,"packages":[{entries}]}}"#
    )
}

fn package(name: &str) -> String {
    format!(
        r#"{{"name":"{name}","version":"1.0.0","path":"{name}-1.0.0.elf","size":100,"sha256":"{}"}}"#,
        "a".repeat(64)
    )
}

fn parse(input: &str) -> core::result::Result<(), Error> {
    let mut tokens = [Token::EMPTY; TOKEN_COUNT];
    Catalog::parse(input, &mut tokens, 1000).map(|_| ())
}

#[test]
fn accepts_only_strict_compatible_catalogs() {
    let original = catalog(&package("calc"));
    assert!(parse(&original).is_ok());
    for (before, after) in [
        ("x86_64", "aarch64"),
        ("\"abi\":1", "\"abi\":2"),
        ("\"format\":1", "\"format\":2"),
        ("\"size\":100", "\"size\":262145"),
        ("\"size\":100", "\"size\":-1"),
        ("\"size\":100", "\"size\":1e2"),
        ("\"expires\":1001", "\"expires\":999"),
        ("\"serial\":7", "\"serial\":0"),
        ("calc-1.0.0.elf", "../calc.elf"),
        ("calc-1.0.0.elf", "calc-2.0.0.elf"),
        ("\"name\":\"calc\"", "\"name\":\"../calc\""),
        ("\"name\":\"calc\"", "\"name\":\"Calc\""),
        ("1.0.0", "01.0.0"),
        ("\"arch\":", "\"extra\":0,\"arch\":"),
        (
            "\"arch\":\"x86_64\"",
            "\"arch\":\"x86_64\",\"arch\":\"x86_64\"",
        ),
    ] {
        assert!(parse(&original.replace(before, after)).is_err(), "{after}");
    }
    assert!(parse(&catalog(&format!(
        "{},{}",
        package("calc"),
        package("calc")
    )))
    .is_err());
    assert!(parse(&catalog(
        &(0..17)
            .map(|i| package(&format!("app{i}")))
            .collect::<Vec<_>>()
            .join(",")
    ))
    .is_err());
}

#[test]
fn journal_never_treats_partial_or_conflicting_entries_as_installed() {
    let pending = format!("P calc 1.0.0 100 {}\n", "a".repeat(64));
    let installed = pending.replacen('P', "I", 1);
    let state = format!("{STATE_MAGIC}{pending}");
    assert!(!State::parse(&state).unwrap().receipts[0].unwrap().installed);
    let complete = format!("{state}{installed}");
    assert!(
        State::parse(&complete).unwrap().receipts[0]
            .unwrap()
            .installed
    );
    for bad in [
        format!("{STATE_MAGIC}{installed}"),
        format!("{state}{pending}"),
        format!("{complete}{installed}"),
        format!("{state}{}", installed.replace("1.0.0", "2.0.0")),
        complete.trim_end().to_owned(),
        format!("{state}I calc"),
    ] {
        assert!(State::parse(&bad).is_err());
    }
}

fn elf() -> Vec<u8> {
    let mut data = vec![0; 128];
    data[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    data[16..18].copy_from_slice(&2u16.to_le_bytes());
    data[18..20].copy_from_slice(&62u16.to_le_bytes());
    data[20..24].copy_from_slice(&1u32.to_le_bytes());
    data[24..32].copy_from_slice(&0x400000u64.to_le_bytes());
    data[32..40].copy_from_slice(&64u64.to_le_bytes());
    data[52..54].copy_from_slice(&64u16.to_le_bytes());
    data[54..56].copy_from_slice(&56u16.to_le_bytes());
    data[56..58].copy_from_slice(&1u16.to_le_bytes());
    data[64..68].copy_from_slice(&1u32.to_le_bytes());
    data[68..72].copy_from_slice(&5u32.to_le_bytes());
    data[72..80].copy_from_slice(&120u64.to_le_bytes());
    data[80..88].copy_from_slice(&0x400000u64.to_le_bytes());
    data[96..104].copy_from_slice(&8u64.to_le_bytes());
    data[104..112].copy_from_slice(&8u64.to_le_bytes());
    data[112..120].copy_from_slice(&1u64.to_le_bytes());
    data
}

#[test]
fn rejects_non_native_or_unbounded_executables() {
    let original = elf();
    assert!(validate_elf(&original).is_ok());
    for (offset, bytes) in [
        (0, vec![0]),
        (16, 3u16.to_le_bytes().to_vec()),
        (18, 183u16.to_le_bytes().to_vec()),
        (56, 17u16.to_le_bytes().to_vec()),
        (64, 3u32.to_le_bytes().to_vec()),
        (68, 7u32.to_le_bytes().to_vec()),
        (72, 128u64.to_le_bytes().to_vec()),
        (80, 0x300000u64.to_le_bytes().to_vec()),
        (104, (481u64 * 4096).to_le_bytes().to_vec()),
        (24, 0x400010u64.to_le_bytes().to_vec()),
        (112, 4096u64.to_le_bytes().to_vec()),
    ] {
        let mut data = original.clone();
        data[offset..offset + bytes.len()].copy_from_slice(&bytes);
        assert!(validate_elf(&data).is_err(), "offset {offset}");
    }
    assert!(validate_elf(&original[..127]).is_err());
}
