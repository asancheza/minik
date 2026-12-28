use super::*;

fn plan() -> Plan {
    Plan {
        entry: 0x400000,
        offset: 64,
        headers: 1,
        segments: [EMPTY; CAPACITY],
        count: 0,
    }
}

fn segment(address: u64, memory: u64) -> [u8; 56] {
    let mut bytes = [0; 56];
    bytes[..4].copy_from_slice(&1u32.to_le_bytes());
    bytes[4..8].copy_from_slice(&5u32.to_le_bytes());
    bytes[16..24].copy_from_slice(&address.to_le_bytes());
    bytes[40..48].copy_from_slice(&memory.to_le_bytes());
    bytes[48..56].copy_from_slice(&4096u64.to_le_bytes());
    bytes
}

#[test]
fn image_stack_page_tables_records_and_heap_are_charged() {
    let mut p = plan();
    p.push(&segment(0x400000, 4096), 4096).unwrap();
    assert_eq!(p.required_pages(0), Ok(24));
    assert_eq!(p.required_pages(64), Ok(89));
    p.push(&segment(0x401000, 4096), 4096).unwrap();
    assert_eq!(p.required_pages(0), Ok(25));
}

#[test]
fn bss_is_counted_even_with_no_file_backing() {
    let mut p = plan();
    p.push(&segment(0x400000, 3 * 1024 * 1024), 4096).unwrap();
    assert_eq!(p.validate_budget(Profile::LIGHT), Err(NO_MEMORY));
    assert!(p.validate_budget(Profile::LARGE).unwrap() > 768 + 64);
    assert!(p.validate_budget(Profile::LARGE).unwrap() < 2048);
}

#[test]
fn quota_includes_heap_headroom_and_metadata_boundary() {
    let mut p = plan();
    p.push(&segment(0x400000, 486 * 4096), 4096).unwrap();
    let required = p.required_pages(0).unwrap();
    assert!(required > 486 + 16);
    assert_eq!(
        p.validate_budget(Profile {
            pages: required - 1,
            ..Profile::LIGHT
        }),
        Err(NO_MEMORY)
    );
    assert_eq!(
        p.validate_budget(Profile {
            pages: required,
            ..Profile::LIGHT
        }),
        Ok(required)
    );
    assert_eq!(
        p.validate_budget(Profile {
            pages: required,
            heap_pages: 64,
            ..Profile::LIGHT
        }),
        Err(NO_MEMORY)
    );
}

#[test]
fn unordered_segments_are_sorted_but_rounded_overlap_is_rejected() {
    let mut p = plan();
    p.push(&segment(0x600000, 4096), 4096).unwrap();
    p.push(&segment(0x400000, 4096), 4096).unwrap();
    assert_eq!(p.required_pages(0), Ok(26));
    assert_eq!(p.push(&segment(0x400001, 1), 4096), Err(INVALID));
}

#[test]
fn malformed_segments_and_missing_executable_entry_reject() {
    let mut p = plan();
    assert_eq!(p.push(&segment(0x400000, u64::MAX), 4096), Err(INVALID));
    assert_eq!(p.push(&segment(0x1000000, 1), 4096), Err(INVALID));
    let mut bytes = segment(0x400000, 4096);
    bytes[4..8].copy_from_slice(&7u32.to_le_bytes());
    assert_eq!(p.push(&bytes, 4096), Err(INVALID));
    p.push(&segment(0x500000, 4096), 4096).unwrap();
    assert_eq!(p.validate_budget(Profile::LARGE), Err(INVALID));
}

#[test]
fn large_file_cap_does_not_change_legacy_debug_file_policy() {
    let header = [0; 64];
    assert!(matches!(
        Plan::new(&header, 4 * 1024 * 1024 + 1, Profile::LARGE),
        Err(TOO_LARGE)
    ));
    assert!(matches!(
        Plan::new(&header, 4 * 1024 * 1024 + 1, Profile::LIGHT),
        Err(INVALID)
    ));
}

#[test]
fn private_admission_counts_the_entire_address_space() {
    let mut p = plan();
    for (address, bytes) in [(0x400000, 7207372), (0xae0000, 2072217), (0xcda000, 45480)] {
        p.push(&segment(address, bytes), 10 * 1024 * 1024).unwrap();
    }
    assert_eq!(p.validate_budget(Profile::LARGE), Err(NO_MEMORY));
    assert_eq!(p.validate_budget(Profile::PRIVATE), Ok(2374));
    assert_eq!(
        p.validate_budget(Profile {
            pages: 2373,
            ..Profile::PRIVATE
        }),
        Err(NO_MEMORY)
    );
    assert!(matches!(
        Plan::new(&[0; 64], 10 * 1024 * 1024 + 1, Profile::PRIVATE),
        Err(TOO_LARGE)
    ));
    assert!(matches!(
        Plan::new(&[0; 64], 10 * 1024 * 1024, Profile::PRIVATE),
        Err(INVALID)
    ));
}
