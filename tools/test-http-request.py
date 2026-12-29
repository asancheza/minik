#!/usr/bin/env python3
"""Test actual request serialization and body progress without guest syscalls."""
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent


def main():
    (ROOT / "build").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="http-request-", dir=ROOT / "build") as directory:
        source = Path(directory) / "checks.rs"
        source.write_text(
            "#![allow(dead_code)]\n"
            f'#[path = "{ROOT / "user/src/buffer.rs"}"] mod buffer;\n'
            f'mod http {{ include!("{ROOT / "user/src/http.rs"}");\n'
            """
#[cfg(test)]
mod body_progress_tests {
 use super::*;
 fn transfer(wire:&[u8], length:Option<usize>, chunked:bool, reject:usize)
     ->(Result<usize>,Vec<u8>,usize) {
  crate::request::take_received();
  let socket=crate::Socket::fixture(wire);
  let mut tls=None;
  let mut reader=Reader {socket:&socket,tls:&mut tls,buffer:[0;1024],
   offset:0,length:0,received:0,reads:0,receive_limit:16384};
  let head=Head {status:200,length,chunked,location:None,no_referrer:false,persistent:false};
  let mut accepted=Vec::new();
  let result=transfer_body(&mut reader,&head,8192,|part| {
   if accepted.len()>=reject {return Err(Error::Limit);}
   accepted.extend_from_slice(part); Ok(())
  });
  (result,accepted,crate::request::take_received())
 }
 #[test]
 fn actual_transfer_counts_accepted_payload_not_chunk_framing() {
  for (wire,length,chunked) in [
   (&b"hello"[..],Some(5),false),
   (&b"2\\r\\nhe\\r\\n3\\r\\nllo\\r\\n0\\r\\n\\r\\n"[..],None,true),
   (&b"hello"[..],None,false),
  ] {
   let (result,accepted,progress)=transfer(wire,length,chunked,usize::MAX);
   assert_eq!(result.unwrap(),5); assert_eq!(accepted,b"hello"); assert_eq!(progress,5);
  }
  let wire=vec![b'a';6000];
  let (result,accepted,progress)=transfer(&wire,None,false,usize::MAX);
  assert_eq!(result.unwrap(),6000); assert_eq!(accepted,wire); assert_eq!(progress,6000);
 }
 #[test]
 fn rejected_sink_and_incomplete_body_never_report_unaccepted_bytes() {
  let wire=vec![b'a';6000];
  for (length,reject,expected) in [
   (Some(6000),0,0), (Some(6000),4096,4096), (Some(7000),usize::MAX,4096)
  ] {
   let (result,accepted,progress)=transfer(&wire,length,false,reject);
   assert!(result.is_err()); assert_eq!(accepted.len(),expected); assert_eq!(progress,expected);
  }
 }
}
}
"""
            # Only explicitly constructed in-memory body fixtures can receive.
            """
pub const PAGE_SIZE:usize=4096; pub const TCP:u64=1;
pub fn error_message(_:i64)->&'static str { panic!("guest-only error service") }
pub fn allocate_pages(_:usize)->Result<*mut u8,i64> {panic!("guest-only memory")}
pub struct SocketAddress;
impl SocketAddress {pub fn new(_:[u8;4],_:u16)->Self {panic!("guest-only peer")}}
pub struct Socket {body:Vec<u8>,offset:core::cell::Cell<usize>}
impl Socket {
 fn fixture(body:&[u8])->Self {Self {body:body.to_vec(),offset:core::cell::Cell::new(0)}}
 pub fn new(_:u64)->Result<Self,i64>{panic!("guest-only socket")}
 pub fn connect(&self,_:SocketAddress,_:u64)->Result<(),i64>{panic!("guest-only connect")}
 pub fn handle(&self)->u64{panic!("guest-only handle")}
 pub fn recv(&self,out:&mut[u8],_:u64)->Result<usize,i64>{
  let start=self.offset.get(); let length=out.len().min(self.body.len()-start);
  out[..length].copy_from_slice(&self.body[start..start+length]);
  self.offset.set(start+length); Ok(length)
 }
 pub fn send_all(&self,_:&[u8],_:u64)->Result<(),i64>{panic!("guest-only send")}
 pub fn close(&self)->Result<(),i64>{panic!("guest-only close")}
}
mod dns {
 pub fn resolve(_:&str)->Result<([u8;4],u32),i64>{panic!("guest-only DNS")}
}
mod request {
 std::thread_local! {static RECEIVED:core::cell::Cell<usize>=const {core::cell::Cell::new(0)};}
 pub fn stage(_:u8,_:&str)->Result<(),i64>{panic!("guest-only request stage")}
 pub fn check()->Result<(),i64>{panic!("guest-only request check")}
 pub fn response(_:u16,_:Option<usize>){panic!("guest-only response progress")}
 pub fn received(bytes:usize){RECEIVED.with(|value|value.set(value.get()+bytes));}
 pub fn take_received()->usize{RECEIVED.with(|value|value.replace(0))}
}
mod tls {
 pub fn preallocate_workspace()->Result<(),crate::http::Error>{panic!("guest-only TLS")}
 pub fn with_idle_workspace<R>(_:usize,_:impl FnOnce(&mut[u8])->R)->Result<Option<R>,crate::http::Error>{panic!("guest-only TLS")}
 pub struct Tls;
 impl Tls {
  pub fn open(_:u64,_:&str,_:usize)->Result<Self,crate::http::Error>{panic!("guest-only TLS")}
  pub fn read(&mut self,_:&mut[u8])->Result<usize,crate::http::Error>{panic!("guest-only TLS read")}
  pub fn send_all(&mut self,_:&[u8])->Result<(),crate::http::Error>{panic!("guest-only TLS send")}
  pub fn send_next_request_head(&mut self,_:&[u8])->Result<(),crate::http::Error>{panic!("guest-only TLS reuse")}
  pub fn close(&mut self)->Result<(),crate::http::Error>{panic!("guest-only TLS close")}
 }
}
""")
        binary = Path(directory) / "checks"
        subprocess.run(["rustc", "--test", "--edition=2021", str(source),
                        "-o", str(binary)], cwd=ROOT, check=True)
        subprocess.run([str(binary)], check=True)
        subprocess.run(["rustc", "--test", "--edition=2021",
                        str(ROOT / "tools/http-keepalive-host.rs"),
                        "-o", str(binary)], cwd=ROOT, check=True)
        subprocess.run([str(binary), "--nocapture"], check=True)


if __name__ == "__main__":
    main()
