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
        ("\"size\":100", "\"size\":1048577"),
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

#[test]
fn streamed_headers_use_the_same_large_artifact_layout_checks() {
    let mut data = elf();
    data.resize(700288, 0);
    assert!(validate_elf(&data).is_ok());
    assert!(validate_elf_headers(&data[..64], &data[64..120], data.len()).is_ok());
    for (offset, bytes) in [
        (64, 3u32.to_le_bytes().to_vec()),
        (68, 7u32.to_le_bytes().to_vec()),
        (72, 700288u64.to_le_bytes().to_vec()),
        (104, (481u64 * 4096).to_le_bytes().to_vec()),
    ] {
        let mut bad = data.clone();
        bad[offset..offset + bytes.len()].copy_from_slice(&bytes);
        assert!(validate_elf(&bad).is_err());
        assert!(validate_elf_headers(&bad[..64], &bad[64..120], bad.len()).is_err());
    }
    assert!(validate_elf_headers(&data[..64], &data[64..119], data.len()).is_err());
    assert!(validate_elf_headers(&data[..64], &data[64..120], MAX_ARTIFACT + 1).is_err());
}

fn dependent(name: &str, requirements: &[(&str, &str)]) -> String {
    let dependencies = requirements
        .iter()
        .map(|(name, version)| format!(r#"{{"name":"{name}","version":"{version}"}}"#))
        .collect::<Vec<_>>()
        .join(",");
    let entry = package(name);
    format!(
        "{},\"depends\":[{dependencies}]}}",
        &entry[..entry.len() - 1]
    )
}

fn format2(entries: &[String]) -> String {
    catalog(&entries.join(",")).replacen("\"format\":1", "\"format\":2", 1)
}

#[test]
fn dependency_graph_is_exact_bounded_and_deterministic() {
    let input = format2(&[
        dependent("root", &[("left", "1.0.0"), ("right", "1.0.0")]),
        dependent("left", &[("base", "1.0.0")]),
        dependent("right", &[("base", "1.0.0")]),
        dependent("base", &[]),
    ]);
    let mut tokens = [Token::EMPTY; TOKEN_COUNT];
    let parsed = Catalog::parse(&input, &mut tokens, 1000).unwrap();
    let plan = parsed.resolve(&[0, 0]).unwrap();
    assert_eq!(&plan.indices[..plan.count], &[3, 1, 2, 0]);
    for (entries, expected) in [
        (
            vec![dependent("root", &[("absent", "1.0.0")])],
            Error::UnknownDependency,
        ),
        (
            vec![
                dependent("root", &[("base", "2.0.0")]),
                dependent("base", &[]),
            ],
            Error::VersionConflict,
        ),
        (
            vec![
                dependent("root", &[("base", "1.0.0")]),
                dependent("base", &[("root", "1.0.0")]),
            ],
            Error::Cycle,
        ),
    ] {
        let input = format2(&entries);
        let parsed = Catalog::parse(&input, &mut tokens, 1000).unwrap();
        assert_eq!(parsed.resolve(&[0]).err(), Some(expected));
    }
    let input = format2(
        &(0..16)
            .map(|i| {
                if i == 15 {
                    dependent(&format!("p{i}"), &[])
                } else {
                    dependent(&format!("p{i}"), &[(&format!("p{}", i + 1), "1.0.0")])
                }
            })
            .collect::<Vec<_>>(),
    );
    let parsed = Catalog::parse(&input, &mut tokens, 1000).unwrap();
    assert_eq!(parsed.resolve(&[0]).unwrap().count, 16);
    assert!(parse(&format2(&[dependent("root", &[("a", "1.0.0"); 5])])).is_err());
    assert!(parse(&format2(&[dependent(
        "root",
        &[("a", "1.0.0"), ("a", "1.0.0")]
    )]))
    .is_err());
    assert_eq!(
        compare_versions("1.10.0", "1.9.999"),
        Ok(core::cmp::Ordering::Greater)
    );
}

#[test]
fn installed_requirements_and_transaction_difference_are_preserved() {
    let record = |name, deps| format!("R {name} 1.0.0 100 {} {deps}\n", "a".repeat(64));
    let before = format!(
        "{SNAPSHOT_MAGIC}{}{}",
        record("root", "base@1.0.0"),
        record("base", "-")
    );
    State::parse(&before).unwrap().check_dependencies().unwrap();
    let missing = format!("{SNAPSHOT_MAGIC}{}", record("root", "base@1.0.0"));
    assert_eq!(
        State::parse(&missing).unwrap().check_dependencies(),
        Err(Error::UnknownDependency)
    );
    let after = format!("{SNAPSHOT_MAGIC}{}", record("base", "-"));
    let journal = format!("{TRANSACTION_MAGIC}root\n{before}\n{after}");
    let parsed = Transaction::parse(&journal).unwrap();
    assert_eq!(parsed.before, before);
    assert_eq!(parsed.after, after);
    assert_eq!(parsed.old.unwrap().depends[0].name, "base");
    assert!(parsed.new.is_none());
    for bad in [
        journal.trim_end().to_owned(),
        journal.replace("\nroot\n", "\nunknown\n"),
        format!("{TRANSACTION_MAGIC}root\n{before}\n{SNAPSHOT_MAGIC}"),
        format!("{TRANSACTION_MAGIC}root\n{before}\n{before}"),
    ] {
        assert!(Transaction::parse(&bad).is_err());
    }
    let legacy = format!(
        "{STATE_MAGIC}P base 1.0.0 100 {}\nI base 1.0.0 100 {}\n",
        "a".repeat(64),
        "a".repeat(64)
    );
    let journal = format!("{TRANSACTION_MAGIC}base\n{legacy}\n{SNAPSHOT_MAGIC}");
    assert!(Transaction::parse(&journal).is_ok());
}

#[test]
fn original_public_format1_catalog_still_parses_unchanged() {
    let input = include_str!("../../../docs/pkg/catalog.json");
    let mut tokens = [Token::EMPTY; TOKEN_COUNT];
    let document = minik_json::Document::parse(
        input,
        &mut tokens,
        minik_json::Limits {
            depth: 6,
            tokens: TOKEN_COUNT,
            string_bytes: 96,
        },
    )
    .unwrap();
    let expires = document
        .root()
        .member("expires")
        .unwrap()
        .unwrap()
        .u64()
        .unwrap();
    let catalog = Catalog::parse(input, &mut tokens, expires - 1).unwrap();
    assert_eq!(catalog.count, 11);
    for package in &catalog.packages[..catalog.count] {
        assert_eq!(package.version, "0.1.0");
        assert_eq!(package.dependency_count, 0);
    }
}
