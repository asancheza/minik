#!/usr/bin/env python3
"""HOST-only tests of actual lazy-mapping quota admission, with syscall boundaries replaced."""
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent


def main():
    (ROOT / "build").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="memory-admission-", dir=ROOT / "build") as directory:
        work = Path(directory)
        library = work / "libminik_abi.rlib"
        subprocess.run(["rustc", "--edition=2021", "--crate-type=rlib",
                        "--crate-name=minik_abi", ROOT / "abi/src/lib.rs", "-o", library],
                       check=True, cwd=ROOT)
        source = work / "checks.rs"
        source.write_text(
            "#![allow(dead_code)]\npub use minik_abi::*;\npub use std::eprintln;\n"
            f'#[path = "{ROOT / "user/src/memory.rs"}"] mod memory;\n' + r"""
use std::sync::atomic::{AtomicU64, AtomicI64, Ordering};
pub type Result<T> = core::result::Result<T, i64>;
fn result(value:i64)->Result<usize> {
 if value<0 {Err(value)} else {Ok(value as usize)}
}
static OWNED: AtomicU64 = AtomicU64::new(0);
static PID: AtomicI64 = AtomicI64::new(7);
static PROCESS_ERROR: AtomicI64 = AtomicI64::new(0);
static LOCAL_LIMIT: AtomicU64 = AtomicU64::new(0);
static PARENT_LIMIT: AtomicU64 = AtomicU64::new(0);
static CYCLE: AtomicU64 = AtomicU64::new(0);
static RESERVES: AtomicU64 = AtomicU64::new(0);
pub unsafe fn raw_syscall(op:u64,_:u64,_:u64,_:u64,_:u64)->i64 {
 match op {
  SELF_PID => PID.load(Ordering::Relaxed),
  VM_LIMIT => 0,
  VM_RESERVE => { RESERVES.fetch_add(1,Ordering::Relaxed); 0x40000000 },
  _ => panic!("unexpected syscall {op}"),
 }
}
pub mod runtime {
 pub struct Process { pub pid:u64, pub owned_frames:u64 }
 pub fn process_info(index:usize)->super::Result<Option<Process>> {
  let e=super::PROCESS_ERROR.load(super::Ordering::Relaxed);
  if e!=0 { return Err(e) }
  Ok((index==0).then(||Process{pid:7,owned_frames:super::OWNED.load(super::Ordering::Relaxed)}))
 }
}
pub mod control {
 pub struct Limits { pub pages:u64 }
 pub struct Group { pub parent:u64, pub limits:Limits, pub pages:u64 }
 pub fn group_info(id:u64)->super::Result<Group> {
  Ok(Group{
   parent:if id==0 || super::CYCLE.load(super::Ordering::Relaxed)!=0 {9} else {0},
   limits:Limits{pages:if id==0 {super::LOCAL_LIMIT.load(super::Ordering::Relaxed)}
                 else {super::PARENT_LIMIT.load(super::Ordering::Relaxed)}},
   pages:50,
  })
 }
}
fn reset() {
 memory::limit(512).unwrap();
 OWNED.store(502,Ordering::Relaxed); PID.store(7,Ordering::Relaxed);
 PROCESS_ERROR.store(0,Ordering::Relaxed); LOCAL_LIMIT.store(0,Ordering::Relaxed);
 PARENT_LIMIT.store(0,Ordering::Relaxed); CYCLE.store(0,Ordering::Relaxed);
 RESERVES.store(0,Ordering::Relaxed);
}
#[test] fn exact_self_headroom_and_no_mapping_before_admission() {
 reset();
 assert_eq!(memory::admit(10),Ok(()));
 assert_eq!(memory::admit(11),Err(NO_MEMORY));
 OWNED.store(513,Ordering::Relaxed);
 assert_eq!(memory::admit(1),Err(NO_MEMORY));
 assert_eq!(RESERVES.load(Ordering::Relaxed),0);
}
#[test] fn self_and_ancestor_limits_are_independent() {
 reset(); LOCAL_LIMIT.store(60,Ordering::Relaxed); PARENT_LIMIT.store(59,Ordering::Relaxed);
 assert_eq!(memory::admit(10),Err(QUOTA));
 PARENT_LIMIT.store(60,Ordering::Relaxed);
 assert_eq!(memory::admit(10),Ok(()));
 LOCAL_LIMIT.store(59,Ordering::Relaxed); PARENT_LIMIT.store(0,Ordering::Relaxed);
 assert_eq!(memory::admit(10),Err(QUOTA));
 assert_eq!(RESERVES.load(Ordering::Relaxed),0);
}
#[test] fn accounting_failures_and_bounded_ancestry_never_admit() {
 reset(); PID.store(8,Ordering::Relaxed);
 assert_eq!(memory::admit(1),Err(NOT_FOUND));
 PID.store(0,Ordering::Relaxed);
 assert_eq!(memory::admit(1),Err(INVALID));
 PID.store(7,Ordering::Relaxed); PROCESS_ERROR.store(UNAVAILABLE,Ordering::Relaxed);
 assert_eq!(memory::admit(1),Err(UNAVAILABLE));
 PROCESS_ERROR.store(0,Ordering::Relaxed); CYCLE.store(1,Ordering::Relaxed);
 assert_eq!(memory::admit(1),Err(INVALID));
 assert_eq!(RESERVES.load(Ordering::Relaxed),0);
}
""")
        binary = work / "checks"
        subprocess.run(["rustc", "--test", "--edition=2021", source,
                        "--extern", f"minik_abi={library}", "-o", binary], check=True, cwd=ROOT)
        subprocess.run([binary, "--test-threads=1"], check=True, cwd=ROOT, timeout=30)


if __name__ == "__main__":
    main()
