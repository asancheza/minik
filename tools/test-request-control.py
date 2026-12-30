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
            "#![allow(dead_code)]\nextern crate self as minik_user;\npub use std::{println,eprintln};\n"
            f'#[path = "{ROOT / "user/src/request.rs"}"] mod request;\n' +
            f'#[path = "{ROOT / "user/src/requestprobe.rs"}"] mod guest_probe;\n' +
            r"""
use std::sync::atomic::{AtomicU64, AtomicI64, Ordering};
pub type Result<T> = core::result::Result<T, i64>;
pub const UNAVAILABLE:i64=-23; pub const TIMED_OUT:i64=-13; pub const WOULD_BLOCK:i64=-11;
pub const SOCKET_RECV:u64=19;
static NOW:AtomicU64=AtomicU64::new(0);
static CALLS:AtomicU64=AtomicU64::new(0);
static RESULT:AtomicI64=AtomicI64::new(1);
static LAST_WAIT:AtomicU64=AtomicU64::new(0);
static CLOCK_ERROR:AtomicI64=AtomicI64::new(0);
static REAL_CLOCK:std::sync::atomic::AtomicBool=std::sync::atomic::AtomicBool::new(false);
pub fn monotonic_ms()->Result<u64>{
 let e=CLOCK_ERROR.load(Ordering::Relaxed);
 if e!=0 {return Err(e)}
 if REAL_CLOCK.load(Ordering::Relaxed) {
  static START:std::sync::OnceLock<std::time::Instant>=std::sync::OnceLock::new();
  return Ok(START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64)
 }
 Ok(NOW.load(Ordering::Relaxed))
}
fn check(condition:bool,message:&str){
 if !condition {eprintln!("HOST guest-probe contract failure: {message}");std::process::exit(1)}
}
pub fn require<T>(value:Result<T>,message:&str)->T{
 value.unwrap_or_else(|e|{eprintln!("HOST guest-probe {message}: {e}");std::process::exit(1)})
}
pub struct SocketIo {pub timeout_ms:u64}
pub mod thread {
 pub fn sleep_ms(ms:u64)->super::Result<()>{
  if super::REAL_CLOCK.load(super::Ordering::Relaxed) {
   std::thread::sleep(std::time::Duration::from_millis(ms));return Ok(())
  }
  super::NOW.fetch_add(ms,super::Ordering::Relaxed);Ok(())
 }
 pub fn id()->u64 {
  identity(std::thread::current().id())
 }
 fn identity(id:std::thread::ThreadId)->u64 {
  use std::hash::{Hash,Hasher};
  let mut h=std::collections::hash_map::DefaultHasher::new();
  id.hash(&mut h); h.finish().max(1)
 }
 pub struct Thread(std::thread::JoinHandle<i64>);
 impl Thread {
  pub fn spawn(entry:extern "C" fn(usize)->i64,arg:usize)->super::Result<Self>{
   std::thread::Builder::new().spawn(move||entry(arg)).map(Self).map_err(|_|super::UNAVAILABLE)
  }
  pub fn id(&self)->u64 {identity(self.0.thread().id())}
  pub fn join(self)->super::Result<i64>{self.0.join().map_err(|_|super::UNAVAILABLE)}
 }
}
pub unsafe fn raw_syscall(_:u64,_:u64,p:u64,_:u64,_:u64)->i64 {
 CALLS.fetch_add(1,Ordering::Relaxed);
 let wait=unsafe{(*(p as *const SocketIo)).timeout_ms};
 LAST_WAIT.store(wait,Ordering::Relaxed);
 NOW.fetch_add(wait.max(1),Ordering::Relaxed);
 RESULT.load(Ordering::Relaxed)
}
fn reset(){REAL_CLOCK.store(false,Ordering::Relaxed);NOW.store(100,Ordering::Relaxed);CALLS.store(0,Ordering::Relaxed);CLOCK_ERROR.store(0,Ordering::Relaxed);}
#[test] fn guest_probe_source_checks_real_host_control_before_native_qualification(){
 reset();REAL_CLOCK.store(true,Ordering::Relaxed);
 assert_eq!(guest_probe::run(),0);
 REAL_CLOCK.store(false,Ordering::Relaxed);
}
#[test] fn cancellation_is_owner_scoped_and_scope_drop_releases_it() {
 reset();let c=request::Control::new();let scope=c.enter(1000).unwrap();
 let competing=request::Control::new();assert!(competing.enter(1000).is_err());
 c.cancel();assert_eq!(request::check(),Err(UNAVAILABLE));
 std::thread::spawn(||assert_eq!(request::check(),Ok(()))).join().unwrap();
 drop(scope);assert_eq!(request::check(),Ok(()));
 let next=request::Control::new();assert!(next.enter(100).is_ok());
}
#[test] fn admitted_workers_share_deadline_cancel_and_progress_but_never_extend_the_budget() {
 for error in [UNAVAILABLE,TIMED_OUT] {
  reset();let c=request::Control::new();let scope=c.enter(1000).unwrap();
  let first=scope.worker().unwrap();let second=scope.worker().unwrap();
  assert!(matches!(scope.worker(),Err(WOULD_BLOCK)));
  let mut ran=false;
  assert_eq!(request::cpu_only(||ran=true),Err(WOULD_BLOCK));assert!(!ran);
  let ready=std::sync::Barrier::new(3);
  let finish=std::sync::Barrier::new(3);
  std::thread::scope(|threads|{
   for (permit,bytes) in [(first,10),(second,20)] {
    let (ready,finish)=(&ready,&finish);
    threads.spawn(move||{
     let attached=permit.attach().unwrap();
     assert_eq!(request::timeout(3000),Ok(1000));
     request::stage(1,"worker.test").unwrap();request::received(bytes);
     ready.wait();finish.wait();
     assert_eq!(request::check(),Err(error));
     drop(attached);
     assert_eq!(request::check(),Ok(()),"retired task inherited stale admission");
    });
   }
   ready.wait();
   let progress=c.progress(100);
   assert_eq!((progress.resources,progress.bytes),(2,30));
   NOW.store(150,Ordering::Relaxed);
   assert_eq!(request::timeout(3000),Ok(950));
   if error==UNAVAILABLE {c.cancel()} else {NOW.store(1100,Ordering::Relaxed);}
   finish.wait();
  });
  assert_eq!(request::check(),Err(error));
  drop(scope);
  let next=request::Control::new();let _next=next.enter(1000).unwrap();
  assert_eq!(request::cpu_only(||7),Ok(7));
 }
}
#[test] fn worker_permits_retire_on_failed_spawn_cancelled_attach_and_duplicate_attachment() {
 reset();let c=request::Control::new();let scope=c.enter(1000).unwrap();
 assert!(matches!(scope.worker().unwrap().attach(),Err(WOULD_BLOCK)),
  "owner task cannot attach as its own worker");
 let unused=scope.worker().unwrap();drop(unused);
 let first=scope.worker().unwrap();let second=scope.worker().unwrap();
 std::thread::scope(|threads|{
  threads.spawn(move||{
   let attached=first.attach().unwrap();
   assert!(matches!(second.attach(),Err(WOULD_BLOCK)));
   assert_eq!(request::check(),Ok(()));
   drop(attached);
  }).join().unwrap();
 });
 let pending=scope.worker().unwrap();c.cancel();
 std::thread::scope(|threads|{
  threads.spawn(move||assert!(matches!(pending.attach(),Err(UNAVAILABLE)))).join().unwrap();
 });
 drop(scope);
 let next=request::Control::new();let scope=next.enter(1000).unwrap();
 let a=scope.worker().unwrap();let b=scope.worker().unwrap();drop((a,b));
 assert_eq!(request::cpu_only(||9),Ok(9));
}
#[test] fn cpu_only_scope_cannot_admit_workers_or_silently_run_their_cpu_work() {
 reset();let c=request::Control::new();let scope=c.enter(1000).unwrap();
 request::cpu_only(||assert!(matches!(scope.worker(),Err(WOULD_BLOCK)))).unwrap();
 let worker=scope.worker().unwrap();
 std::thread::scope(|threads|{
  threads.spawn(move||{
   let _attached=worker.attach().unwrap();
   let mut ran=false;
   assert_eq!(request::cpu_only(||ran=true),Err(WOULD_BLOCK));assert!(!ran);
   assert_eq!(request::check_work(),Ok(()));
  }).join().unwrap();
 });
 assert_eq!(request::timeout(3000),Ok(1000));
}
#[test] fn total_deadline_is_not_reset_by_progress() {
 reset();let c=request::Control::new();let _scope=c.enter(100).unwrap();
 assert_eq!(request::timeout(3000),Ok(100));
 NOW.store(150,Ordering::Relaxed);assert_eq!(request::timeout(3000),Ok(50));
 NOW.store(200,Ordering::Relaxed);assert_eq!(request::check(),Err(TIMED_OUT));
}
#[test] fn completion_reservation_keeps_total_deadline_and_cancellation() {
 reset();let c=request::Control::new();let scope=c.enter(30_000).unwrap();
 scope.reserve_completion(5000,||{
  assert_eq!(request::timeout(30_000),Ok(25_000));
  NOW.store(25_100,Ordering::Relaxed);
  assert_eq!(request::check(),Err(TIMED_OUT));
 });
 assert_eq!(request::timeout(30_000),Ok(5000));
 NOW.store(30_100,Ordering::Relaxed);assert_eq!(request::check(),Err(TIMED_OUT));
 drop(scope);reset();let c=request::Control::new();let scope=c.enter(30_000).unwrap();
 scope.reserve_completion(5000,||{c.cancel();assert_eq!(request::check(),Err(UNAVAILABLE));});
 assert_eq!(request::check(),Err(UNAVAILABLE));
}
#[test] fn reservation_restores_only_its_deadline_on_unwind_and_never_resets_progress() {
 reset();let c=request::Control::new();let scope=c.enter(30_000).unwrap();
 request::received(20);
 let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||{
  scope.reserve_completion(5000,||{
   request::received(7);
   scope.reserve_completion(40_000,||assert_eq!(request::check(),Err(TIMED_OUT)));
   assert_eq!(request::timeout(30_000),Ok(25_000));
   panic!("HOST completion unwind");
  });
 }));
 assert!(result.is_err());assert_eq!(request::timeout(30_000),Ok(30_000));
 assert_eq!(c.progress(150).bytes,27);
}
#[test] fn body_progress_and_cpu_phases_are_owner_scoped_without_extending_budget() {
 reset();let c=request::Control::new();let _scope=c.enter(1000).unwrap();
 request::stage(1,"example.test").unwrap();
 request::response(200,Some(9000));request::received(4096);
 NOW.store(125,Ordering::Relaxed);request::phase(10);
 let p=c.progress(125);
 assert_eq!((p.elapsed_ms,p.bytes,p.resources,p.status,p.expected),(25,4096,1,200,9000));
 assert_eq!(c.stage(),"CSS CASCADE / LAYOUT");
 std::thread::spawn(||{request::received(900);request::response(500,Some(1));}).join().unwrap();
 assert_eq!(c.progress(125).bytes,4096);
 assert_eq!(c.progress(125).status,200);
 request::stage(1,"second.test").unwrap();
 let p=c.progress(125);
 assert_eq!((p.bytes,p.resources,p.status,p.expected),(4096,2,0,0));
 request::received(22);assert_eq!(c.progress(125).bytes,4118);
 NOW.store(1100,Ordering::Relaxed);assert_eq!(request::check(),Err(TIMED_OUT));
}
#[test] fn bounded_cpu_work_preserves_resource_time_and_cannot_admit_network() {
 reset();let c=request::Control::new();let scope=c.enter(1000).unwrap();
 scope.reserve_completion(200,||{
  NOW.store(300,Ordering::Relaxed);
  request::cpu_only(||{
   assert_eq!(request::check(),Err(WOULD_BLOCK));
   let mut io=SocketIo{timeout_ms:3000};
   assert_eq!(request::socket_io(SOCKET_RECV,0,&mut io),WOULD_BLOCK);
   assert_eq!(CALLS.load(Ordering::Relaxed),0);
   assert_eq!(request::check_work(),Ok(()));
   NOW.store(1300,Ordering::Relaxed);
   request::cpu_only(||{
    NOW.store(2300,Ordering::Relaxed);
    assert_eq!(request::check_work(),Ok(()));
   }).unwrap();
  }).unwrap();
  assert_eq!(request::timeout(30_000),Ok(600));
 });
 assert_eq!(request::timeout(30_000),Ok(800));
 assert_eq!(c.progress(2300).elapsed_ms,2200);
 NOW.store(3100,Ordering::Relaxed);assert_eq!(request::check(),Err(TIMED_OUT));
}
#[test] fn expired_resources_can_finish_cpu_layout_but_are_never_revived() {
 reset();let c=request::Control::new();let _scope=c.enter(1000).unwrap();
 NOW.store(1200,Ordering::Relaxed);assert_eq!(request::check_work(),Err(TIMED_OUT));
 request::cpu_only(||{
  NOW.store(5000,Ordering::Relaxed);
  assert_eq!(request::check_work(),Ok(()));
  assert_eq!(request::check(),Err(WOULD_BLOCK));
 }).unwrap();
 assert_eq!(request::check(),Err(TIMED_OUT));
 assert_eq!(request::check_work(),Err(TIMED_OUT));
 c.cancel();
 let mut ran=false;
 assert_eq!(request::cpu_only(||ran=true),Err(UNAVAILABLE));assert!(!ran);
}
#[test] fn cpu_cancellation_and_unwind_restore_owner_scoped_admission() {
 reset();let c=request::Control::new();let scope=c.enter(1000).unwrap();
 let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||{
  request::cpu_only(||{
   std::thread::spawn(||{
    assert_eq!(request::check(),Ok(()));
    assert_eq!(request::check_work(),Ok(()));
   }).join().unwrap();
   panic!("HOST CPU unwind");
  }).unwrap();
 }));
 assert!(result.is_err());assert_eq!(request::timeout(1000),Ok(1000));
 request::cpu_only(||{
  c.cancel();assert_eq!(request::check_work(),Err(UNAVAILABLE));
  assert_eq!(request::check(),Err(UNAVAILABLE));
 }).unwrap();
 assert_eq!(request::check(),Err(UNAVAILABLE));
 drop(scope);assert_eq!(request::cpu_only(||17),Ok(17));
}
#[test] fn cpu_clock_errors_propagate_and_never_leave_network_admission_disabled() {
 reset();let c=request::Control::new();let _scope=c.enter(1000).unwrap();
 CLOCK_ERROR.store(-99,Ordering::Relaxed);
 let mut ran=false;
 assert_eq!(request::cpu_only(||ran=true),Err(-99));assert!(!ran);
 CLOCK_ERROR.store(0,Ordering::Relaxed);
 assert_eq!(request::timeout(1000),Ok(1000));
 assert_eq!(request::cpu_only(||CLOCK_ERROR.store(-99,Ordering::Relaxed)),Err(-99));
 CLOCK_ERROR.store(0,Ordering::Relaxed);
 assert_eq!(request::timeout(1000),Ok(1000));
}
#[test] fn progress_can_start_at_boot_zero_and_reenter_without_stale_counts() {
 reset();NOW.store(0,Ordering::Relaxed);let c=request::Control::new();
 assert_eq!(c.progress(50).elapsed_ms,0);
 let scope=c.enter(1000).unwrap();
 request::stage(1,"example.test").unwrap();request::received(20);
 assert_eq!(c.progress(50).elapsed_ms,50);
 drop(scope);NOW.store(100,Ordering::Relaxed);
 let _scope=c.enter(1000).unwrap();
 let p=c.progress(150);assert_eq!((p.elapsed_ms,p.bytes,p.resources),(50,0,0));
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
