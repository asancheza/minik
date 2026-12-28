#!/usr/bin/env python3
"""Test the actual URL/request serializer without executing guest syscalls."""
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
            f'#[path = "{ROOT / "user/src/http.rs"}"] mod http;\n'
            # Transport signatures only: accidentally exercising one fails the test.
            """
pub const PAGE_SIZE:usize=4096; pub const TCP:u64=1;
pub fn error_message(_:i64)->&'static str { panic!("guest-only error service") }
pub fn allocate_pages(_:usize)->Result<*mut u8,i64> {panic!("guest-only memory")}
pub struct SocketAddress;
impl SocketAddress {pub fn new(_:[u8;4],_:u16)->Self {panic!("guest-only peer")}}
pub struct Socket;
impl Socket {
 pub fn new(_:u64)->Result<Self,i64>{panic!("guest-only socket")}
 pub fn connect(&self,_:SocketAddress,_:u64)->Result<(),i64>{panic!("guest-only connect")}
 pub fn handle(&self)->u64{panic!("guest-only handle")}
 pub fn recv(&self,_:&mut[u8],_:u64)->Result<usize,i64>{panic!("guest-only receive")}
 pub fn send_all(&self,_:&[u8],_:u64)->Result<(),i64>{panic!("guest-only send")}
 pub fn close(&self)->Result<(),i64>{panic!("guest-only close")}
}
mod dns {
 pub fn resolve(_:&str)->Result<([u8;4],u32),i64>{panic!("guest-only DNS")}
}
mod request {
 pub fn stage(_:u8,_:&str)->Result<(),i64>{panic!("guest-only request stage")}
}
mod tls {
 pub fn preallocate_workspace()->Result<(),crate::http::Error>{panic!("guest-only TLS")}
 pub fn with_idle_workspace<R>(_:usize,_:impl FnOnce(&mut[u8])->R)->Result<Option<R>,crate::http::Error>{panic!("guest-only TLS")}
 pub struct Tls;
 impl Tls {
  pub fn open(_:u64,_:&str,_:usize)->Result<Self,crate::http::Error>{panic!("guest-only TLS")}
  pub fn read(&mut self,_:&mut[u8])->Result<usize,crate::http::Error>{panic!("guest-only TLS read")}
  pub fn send_all(&mut self,_:&[u8])->Result<(),crate::http::Error>{panic!("guest-only TLS send")}
  pub fn close(&mut self)->Result<(),crate::http::Error>{panic!("guest-only TLS close")}
 }
}
""")
        binary = Path(directory) / "checks"
        subprocess.run(["rustc", "--test", "--edition=2021", str(source),
                        "-o", str(binary)], cwd=ROOT, check=True)
        subprocess.run([str(binary)], check=True)


if __name__ == "__main__":
    main()
