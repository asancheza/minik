#!/usr/bin/env python3
"""Compile real Browser/Page constructors with real Engine/VM and explicit HOST shims."""
import argparse
from pathlib import Path
import re
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent


def block(text, anchor):
    start = text.index(anchor)
    end = text.index("{", start)
    depth = 1
    while depth:
        end += 1
        depth += (text[end] == "{") - (text[end] == "}")
    return text[start:end + 1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source-root", type=Path, default=ROOT)
    args = parser.parse_args()
    root = args.source_root.resolve()
    native = (root / "apps/src/bin/minikwm.rs").read_text()
    page = (root / "apps/src/bin/minikwm/browser.rs").read_text()
    worker = (root / "apps/src/bin/minikwm/browser_worker.rs").read_text()
    models = native[native.index("struct NativeModel<T>"):native.index("impl Drop for Content")]
    arenas = page[page.index("struct Arenas<"):page.index("pub fn metrics()")]
    constructors = block(page, "pub fn new(profile: bool, device_scale: i32)")
    constructors += block(page, "fn from_arenas<")
    page_fields = block(page, "pub(super) struct Page {")
    initialized = re.findall(r"addr_of_mut!\(\(\*pointer\)\.(\w+)\)", constructors)
    if initialized:
        fields = re.findall(r"^    (?:pub )?(\w+):", page_fields, re.M)
        assert len(initialized) == len(fields) and set(initialized) == set(fields)
        assert initialized[-1] == "_arenas"
    # Test-only shortened arena exercises real Storage validation without mocking Engine/VM.
    assert constructors.count("&mut arenas.objects,") == 1
    constructors = constructors.replace("&mut arenas.objects,", "&mut arenas.objects[..host_storage_len()],")
    wrapper = block(worker, "pub struct Browser {")
    wrapper += "\nimpl Browser {\n" + block(worker, "pub fn new(profile: bool, scale: i32)") + "\n}"
    source = r'''
#![allow(dead_code)]
use minik_apps::wm::Rect;
#[macro_export] macro_rules! host_log { ($($t:tt)*) => { eprintln!($($t)*) }; }
mod os {
    pub use crate::host_log as eprintln;
    pub const PAGE_SIZE:usize=4096;
    pub const VM_READ:u64=1;
    pub const VM_WRITE:u64=2;
    pub const NO_MEMORY:i64=-12;
    pub const INVALID:i64=-22;
    pub type Result<T>=core::result::Result<T,i64>;
    pub fn error_message(_:i64)->&'static str {"HOST injected failure"}
    #[path="BUFFER_PATH"] pub mod buffer;
    pub mod memory {
        use std::{alloc::{alloc_zeroed,dealloc,Layout},sync::Mutex};
        #[derive(Default)]
        pub struct State {
            pub calls:usize, pub fail:usize, pub stage:&'static str,
            pub live:Vec<(u64,usize)>, pub allocated:usize, pub unmapped:usize,
            pub snapshots:usize, pub client_drops:usize,
        }
        pub static STATE:Mutex<State>=Mutex::new(State {
            calls:0,fail:0,stage:"",live:Vec::new(),allocated:0,unmapped:0,
            snapshots:0,client_drops:0,
        });
        pub fn reserve(pages:usize,_:u64)->super::Result<u64> {
            let mut s=STATE.lock().unwrap();
            s.calls+=1;
            if s.calls==s.fail {return Err(super::NO_MEMORY)}
            let p=unsafe {alloc_zeroed(Layout::from_size_align(pages*4096,4096).unwrap())};
            assert!(!p.is_null());
            s.live.push((p as u64,pages));s.allocated+=pages;
            Ok(p as u64)
        }
        pub fn unmap(address:u64,pages:usize)->super::Result<()> {
            let mut s=STATE.lock().unwrap();
            let i=s.live.iter().position(|&(a,n)|a==address && n==pages).expect("exact live mapping");
            s.live.remove(i);s.unmapped+=pages;
            unsafe {dealloc(address as *mut u8,Layout::from_size_align(pages*4096,4096).unwrap())}
            Ok(())
        }
        pub fn contains(address:u64)->bool {
            STATE.lock().unwrap().live.iter().any(|&(a,n)|address>=a && address<a+(n*4096) as u64)
        }
        pub fn fail_stage(stage:&str)->super::Result<()> {
            if STATE.lock().unwrap().stage==stage {Err(super::INVALID)} else {Ok(())}
        }
        pub fn reset(fail:usize,stage:&'static str) {
            let mut s=STATE.lock().unwrap();
            assert!(s.live.is_empty());assert_eq!(s.allocated,s.unmapped);
            *s=State{fail,stage,..State::default()};
        }
    }
    pub mod http {
        pub const HEADER_LIMIT:usize=16384;
        pub const BODY_LIMIT:usize=1024*1024;
        #[derive(Debug,Clone,Copy,PartialEq,Eq)]
        pub enum Error {System(i64),Limit}
        impl From<i64> for Error {fn from(e:i64)->Self {Self::System(e)}}
        impl From<core::fmt::Error> for Error {fn from(_:core::fmt::Error)->Self {Self::Limit}}
        pub struct Client {headers:&'static mut [u8],body:&'static mut [u8],tls:Option<u64>}
        impl Client {
            pub fn with_bounded_buffers(headers:&'static mut [u8],body:&'static mut [u8])->Result<Self,Error> {
                super::memory::fail_stage("client")?;
                Ok(Self{headers,body,tls:None})
            }
            pub fn preallocate_tls_workspace(&mut self)->Result<(),Error> {
                super::memory::fail_stage("tls")?;
                self.tls=Some(super::memory::reserve(2,3)?);Ok(())
            }
        }
        impl Drop for Client {
            fn drop(&mut self) {
                assert!(super::memory::contains(self.headers.as_ptr() as u64),"headers backing dropped before client");
                assert!(super::memory::contains(self.body.as_ptr() as u64),"body backing dropped before client");
                if let Some(a)=self.tls.take(){super::memory::unmap(a,2).unwrap()}
                super::memory::STATE.lock().unwrap().client_drops+=1;
            }
        }
    }
}
''' .replace("BUFFER_PATH", str(root / "user/src/buffer.rs")) + models + r'''
mod browser {
    use super::{NativeModel,os};
    use core::fmt::Write;
    use minik_apps::{browser::{HISTORY,LINKS,URL},engine::{self,Engine,NONE}};
    use os::buffer::Buffer;
    const DESKTOP_DOM:usize=8192;
    const DESKTOP_RULES:usize=6144;
    const DESKTOP_STRINGS:usize=1024*1024;
    const DESKTOP_LINKS:usize=512;
    const DESKTOP_ATTRIBUTES:usize=8192;
    const BASIC_BODY:usize=96*1024;
    struct IntrinsicStore;
    #[derive(Clone,Copy)] enum ScriptLoadError {}
    mod images {
        use super::os;
        pub struct Cache {pub profile:bool}
        impl Cache {
            pub fn new(profile:bool)->Result<&'static mut Self,os::http::Error> {
                os::memory::fail_stage("images")?;
                let p=os::memory::reserve(1,3)? as *mut Self;
                unsafe {p.write(Self{profile});Ok(&mut *p)}
            }
        }
    }
    mod fonts {
        use super::os;
        pub struct Cache {pub profile:bool,pub scale:i32}
        impl Cache {
            pub fn new(profile:bool,scale:i32)->Result<&'static mut Self,os::http::Error> {
                os::memory::fail_stage("fonts")?;
                let p=os::memory::reserve(1,3)? as *mut Self;
                unsafe {p.write(Self{profile,scale});Ok(&mut *p)}
            }
            pub fn scale(&mut self,scale:i32) {self.scale=scale.clamp(1,4)}
        }
    }
    fn host_storage_len()->usize {
        if os::memory::STATE.lock().unwrap().stage=="storage" {0} else {engine::js::OBJECTS}
    }
''' + arenas + page_fields + "\nimpl Page {\n" + constructors + r'''
    fn memory_snapshot(&mut self) {
        assert!(os::memory::contains(self as *const Self as u64),
            "Page constructor must initialize its model mapping, not a by-value stack Page");
        os::memory::STATE.lock().unwrap().snapshots+=1;
    }
}
mod worker {
    use super::{Page,NativeModel,os,Buffer,URL};
    use crate::Rect;
    use minik_apps::browser::Preview;
    struct Shared;
    enum Command {Url(Buffer<URL>),Key(u64,[u8;8],usize),Click(i32,i32,Rect),Viewport(Rect),Tick(u64)}
    pub(super) struct PreviewSink;
''' + wrapper + r'''
    pub(super) fn page(b:&Browser)->&Page {b.page.as_ref().unwrap()}
}
pub use worker::Browser;
#[test]
fn mapped_constructor_defaults_reopen_and_drop_last() {
    for profile in [false,true] {
        if cfg!(feature="web-fonts") && !profile {continue}
        for scale in [-1,2,7] {
            os::memory::reset(0,"");
            let b=crate::create_browser(profile,scale).unwrap();
            let p=worker::page(&b);
            assert!(os::memory::contains(p as *const Page as u64));
            assert!(p.editing && p.referrer_allowed && !p.image_limited);
            assert_eq!(p.device_scale,scale.clamp(1,4) as u32);
            assert_eq!(p.fonts.borrow().scale,scale.clamp(1,4));
            assert_eq!(p.images.profile,profile);
            assert_eq!(p.fonts.borrow().profile,profile);
            assert_eq!(p.engine.nodes.len(),if profile {DESKTOP_DOM} else {engine::NODES});
            assert_eq!(p.status.text(),"TYPE HTTP[S] URL THEN ENTER; CTRL-L: NEW URL");
            assert!(p.current.text().is_empty() && p.address.text().is_empty());
            assert!(p.page_error.is_none() && p.preview_sink.is_none() && p.intrinsic.is_none());
            assert!(p.stylesheet_error.is_none() && p.stylesheet_http_error.is_none());
            assert!(p.script_load_error.is_none() && p.depth==0 && p.code==0 && p.links==0);
            assert!(p.lengths.iter().all(|n|*n==0) && p.selections.iter().all(|n|*n==0));
            assert!(p.scrolls.iter().all(|n|*n==0) && p.horizontal_scrolls.iter().all(|n|*n==0));
            {
                let s=os::memory::STATE.lock().unwrap();
                assert_eq!(s.calls,if profile {6} else {5});
                assert_eq!(s.snapshots,1);
                assert_eq!(s.live.iter().filter(|&&(a,_)|a==p as *const Page as u64).count(),1);
            }
            drop(b);
            let s=os::memory::STATE.lock().unwrap();
            assert!(s.live.is_empty());assert_eq!(s.allocated,s.unmapped);assert_eq!(s.client_drops,1);
        }
    }
}
#[test]
fn every_fallible_acquisition_reclaims_and_propagates() {
    for fail in 1..=6 {
        os::memory::reset(fail,"");
        assert!(matches!(crate::create_browser(true,2),Err(os::http::Error::System(os::NO_MEMORY))));
        let s=os::memory::STATE.lock().unwrap();
        assert!(s.live.is_empty());assert_eq!(s.allocated,s.unmapped);
        assert_eq!(s.calls,fail);
    }
    for stage in ["client","images","fonts","tls"] {
        os::memory::reset(0,stage);
        assert!(matches!(crate::create_browser(true,2),Err(os::http::Error::System(os::INVALID))));
        let s=os::memory::STATE.lock().unwrap();
        assert!(s.live.is_empty());assert_eq!(s.allocated,s.unmapped);
    }
    os::memory::reset(0,"storage");
    assert!(matches!(crate::create_browser(true,2),Err(os::http::Error::Limit)));
    let s=os::memory::STATE.lock().unwrap();
    assert!(s.live.is_empty());assert_eq!(s.allocated,s.unmapped);assert_eq!(s.client_drops,1);
}
#[test]
fn web_font_profile_rejection_precedes_allocation() {
    if cfg!(feature="web-fonts") {
        os::memory::reset(0,"");
        assert!(matches!(crate::create_browser(false,1),Err(os::http::Error::System(os::INVALID))));
        assert_eq!(os::memory::STATE.lock().unwrap().calls,0);
    }
}
}
''' + block(native, "fn create_browser(profile: bool, scale: i32)")
    with tempfile.TemporaryDirectory(prefix="minik-browser-constructor-") as directory:
        path = Path(directory) / "constructor.rs"
        path.write_text(source)
        for features in ([], ["--cfg", 'feature="web-fonts"']):
            binary = Path(directory) / ("fonts" if features else "basic")
            subprocess.run([
                "rustc", "--edition=2021", "--test", str(path),
                "-L", "dependency=" + str(ROOT / "target/debug/deps"),
                "--extern", "minik_apps=" + str(ROOT / "target/debug/libminik_apps.rlib"),
                *features, "-o", str(binary),
            ], check=True)
            subprocess.run([str(binary), "--test-threads=1"], check=True)


if __name__ == "__main__":
    main()
