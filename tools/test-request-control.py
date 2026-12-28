#!/usr/bin/env python3
"""Host-test actual task-scoped cancellation/deadlines, never real guest I/O."""
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent


def main():
    (ROOT / "build").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="request-control-", dir=ROOT / "build") as directory:
        source = Path(directory) / "checks.rs"
        source.write_text(
            "#![allow(dead_code)]\npub use std::println;\n"
            f'#[path = "{ROOT / "user/src/request.rs"}"] mod request;\n' +
            r"""
use std::sync::atomic::{AtomicU64, AtomicI64, Ordering};
pub type Result<T> = core::result::Result<T, i64>;
pub const UNAVAILABLE:i64=-23; pub const TIMED_OUT:i64=-13; pub const WOULD_BLOCK:i64=-11;
pub const SOCKET_RECV:u64=19;
static NOW:AtomicU64=AtomicU64::new(0);
static CALLS:AtomicU64=AtomicU64::new(0);
static RESULT:AtomicI64=AtomicI64::new(1);
static LAST_WAIT:AtomicU64=AtomicU64::new(0);
pub fn monotonic_ms()->Result<u64>{Ok(NOW.load(Ordering::Relaxed))}
pub struct SocketIo {pub timeout_ms:u64}
pub mod thread {
 pub fn sleep_ms(ms:u64)->super::Result<()>{
  super::NOW.fetch_add(ms,super::Ordering::Relaxed);Ok(())
 }
 pub fn id()->u64 {
  use std::hash::{Hash,Hasher};
  let mut h=std::collections::hash_map::DefaultHasher::new();
  std::thread::current().id().hash(&mut h); h.finish().max(1)
 }
}
pub unsafe fn raw_syscall(_:u64,_:u64,p:u64,_:u64,_:u64)->i64 {
 CALLS.fetch_add(1,Ordering::Relaxed);
 let wait=unsafe{(*(p as *const SocketIo)).timeout_ms};
 LAST_WAIT.store(wait,Ordering::Relaxed);
 NOW.fetch_add(wait.max(1),Ordering::Relaxed);
 RESULT.load(Ordering::Relaxed)
}
fn reset(){NOW.store(100,Ordering::Relaxed);CALLS.store(0,Ordering::Relaxed);}
#[test] fn cancellation_is_owner_scoped_and_scope_drop_releases_it() {
 reset();let c=request::Control::new();let scope=c.enter(1000).unwrap();
 let competing=request::Control::new();assert!(competing.enter(1000).is_err());
 c.cancel();assert_eq!(request::check(),Err(UNAVAILABLE));
 std::thread::spawn(||assert_eq!(request::check(),Ok(()))).join().unwrap();
 drop(scope);assert_eq!(request::check(),Ok(()));
 let next=request::Control::new();assert!(next.enter(100).is_ok());
}
#[test] fn total_deadline_is_not_reset_by_progress() {
 reset();let c=request::Control::new();let _scope=c.enter(100).unwrap();
 assert_eq!(request::timeout(3000),Ok(100));
 NOW.store(150,Ordering::Relaxed);assert_eq!(request::timeout(3000),Ok(50));
 NOW.store(200,Ordering::Relaxed);assert_eq!(request::check(),Err(TIMED_OUT));
}
#[test] fn nonblocking_receives_keep_the_original_operation_deadline() {
 reset();RESULT.store(TIMED_OUT,Ordering::Relaxed);
 let c=request::Control::new();let _scope=c.enter(1000).unwrap();
 let mut io=SocketIo{timeout_ms:120};
 assert_eq!(request::socket_io(SOCKET_RECV,0,&mut io),TIMED_OUT);
 assert!(CALLS.load(Ordering::Relaxed)<=12);
 assert_eq!(LAST_WAIT.load(Ordering::Relaxed),0);
 assert!(NOW.load(Ordering::Relaxed)<=222);
}
#[test] fn tcp_send_timeouts_are_never_retried_or_shortened_to_poll_intervals() {
 reset();RESULT.store(TIMED_OUT,Ordering::Relaxed);
 let c=request::Control::new();let _scope=c.enter(5000).unwrap();
 let mut io=SocketIo{timeout_ms:3000};
 assert_eq!(request::socket_io(0,0,&mut io),TIMED_OUT);
 assert_eq!(CALLS.load(Ordering::Relaxed),1);
 assert_eq!(LAST_WAIT.load(Ordering::Relaxed),3000);
}
#[test] fn eof_and_partial_send_are_not_replayed() {
 reset();let c=request::Control::new();let _scope=c.enter(5000).unwrap();
 RESULT.store(0,Ordering::Relaxed);let mut io=SocketIo{timeout_ms:120};
 assert_eq!(request::socket_io(SOCKET_RECV,0,&mut io),0);
 assert_eq!(CALLS.load(Ordering::Relaxed),1);
 CALLS.store(0,Ordering::Relaxed);RESULT.store(7,Ordering::Relaxed);
 io.timeout_ms=3000;
 assert_eq!(request::socket_io(0,0,&mut io),7);
 assert_eq!(CALLS.load(Ordering::Relaxed),1);
}
#[test] fn ordinary_clients_keep_their_kernel_timeout_and_result() {
 reset();RESULT.store(17,Ordering::Relaxed);
 let mut io=SocketIo{timeout_ms:3000};
 assert_eq!(request::socket_io(0,0,&mut io),17);
 assert_eq!(CALLS.load(Ordering::Relaxed),1);
 assert_eq!(LAST_WAIT.load(Ordering::Relaxed),3000);
}
""")
        binary = Path(directory) / "checks"
        subprocess.run(["rustc", "--test", "--edition=2021", str(source), "-o", str(binary)], check=True)
        subprocess.run([str(binary), "--test-threads=1"], check=True)


if __name__ == "__main__":
    main()
