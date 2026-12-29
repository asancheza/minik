#!/usr/bin/env python3
"""Test real Browser/Page construction, partial layout and publication with HOST shims."""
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
    observed_browser = block(native, "if let Some(browser) = &mut c.browser {\n            let changed = display.invalidation")
    page = (root / "apps/src/bin/minikwm/browser.rs").read_text()
    worker = (root / "apps/src/bin/minikwm/browser_worker.rs").read_text()
    models = native[native.index("struct NativeModel<T>"):native.index("impl Drop for Content")]
    arenas = page[page.index("struct Arenas<"):page.index("pub fn metrics()")]
    constructors = block(page, "pub fn new(profile: bool, device_scale: i32)")
    constructors += block(page, "fn from_arenas<")
    page_fields = block(page, "pub(super) struct Page {")
    page_operations = "\n".join(block(page, anchor) for anchor in (
        "fn layout_content(", "fn relayout(", "fn relayout_with_fonts(",
        "fn complete_partial_layout(", "fn finish_load(",
        "fn discard_cancelled(", "fn compatibility(", "pub fn tick(",
    ))
    intrinsic = "\n".join(block(page, anchor) for anchor in (
        "struct IntrinsicStore {", "impl IntrinsicStore {", "impl Drop for IntrinsicStore {",
    ))
    shared = "struct Shared(NonNull<Job>);\n" + "\n".join(block(worker, anchor) for anchor in (
        "enum Command {", "struct Job {", "impl Shared {",
        "impl Drop for Shared {", "fn complete_resources(", 'extern "C" fn run(',
    ))
    initialized = re.findall(r"addr_of_mut!\(\(\*pointer\)\.(\w+)\)", constructors)
    if initialized:
        fields = re.findall(r"^    (?:pub )?(\w+):", page_fields, re.M)
        assert len(initialized) == len(fields) and set(initialized) == set(fields)
        assert initialized[-1] == "_arenas"
    # Test-only shortened arena exercises real Storage validation without mocking Engine/VM.
    assert constructors.count("&mut arenas.objects,") == 1
    constructors = constructors.replace("&mut arenas.objects,", "&mut arenas.objects[..host_storage_len()],")
    wrapper = block(worker, "pub struct Browser {")
    wrapper += "\nimpl Browser {\n" + "\n".join(block(worker, anchor) for anchor in (
        "pub fn new(profile: bool, scale: i32)", "fn script_deadline(",
        "pub fn wake_deadline(", "pub fn tick(", "fn sync_editing(",
    )) + r'''
    fn submit(&mut self,command:Command) {
        match command {
            Command::Tick(now)=>{self.page.as_mut().unwrap().tick(now);}
            _=>panic!("HOST clock tests only submit bounded VM turns"),
        }
    }
    fn viewport(&mut self,_:Rect) {panic!("unexpected HOST viewport submission")}
}
'''
    source = r'''
#![allow(dead_code)]
use minik_apps::wm::{App,Desktop,Rect};
pub use os::{UNAVAILABLE,TIMED_OUT};
pub use std::{println,eprintln};
pub type Result<T,E=i64>=core::result::Result<T,E>;
pub const WOULD_BLOCK:i64=-11;
pub const SOCKET_RECV:u64=19;
pub struct SocketIo {pub timeout_ms:u64}
static NOW:core::sync::atomic::AtomicU64=core::sync::atomic::AtomicU64::new(100);
pub fn monotonic_ms()->Result<u64>{Ok(NOW.load(core::sync::atomic::Ordering::Acquire))}
pub unsafe fn raw_syscall(_:u64,_:u64,_:u64,_:u64,_:u64)->i64 {panic!("unexpected HOST socket I/O")}
pub mod thread {pub fn id()->u64{1} pub fn sleep_ms(_:u64)->super::Result<()>{Ok(())}}
#[path="REQUEST_PATH"] mod native_request;
#[path="CONSOLE_PATH"] mod console;
#[path="UI_PATH"] mod ui;
use console::RgbGrid as Grid;
#[path="INVALIDATION_PATH"] mod invalidation;
#[macro_export] macro_rules! host_log { ($($t:tt)*) => { eprintln!($($t)*) }; }
mod os {
    pub use crate::host_log as eprintln;
    pub use crate::host_log as println;
    pub const PAGE_SIZE:usize=4096;
    pub const VM_READ:u64=1;
    pub const VM_WRITE:u64=2;
    pub const NO_MEMORY:i64=-12;
    pub const INVALID:i64=-22;
    pub const TIMED_OUT:i64=-13;
    pub const UNAVAILABLE:i64=-23;
    pub type Result<T>=core::result::Result<T,i64>;
    pub mod display {
        pub static NOTIFIES:core::sync::atomic::AtomicUsize=core::sync::atomic::AtomicUsize::new(0);
        pub fn notify() {NOTIFIES.fetch_add(1,core::sync::atomic::Ordering::Release);}
    }
    pub mod request {
        pub use crate::native_request::cpu_only;
        static ERROR:core::sync::atomic::AtomicI64=core::sync::atomic::AtomicI64::new(0);
        static ENTER_ERROR:core::sync::atomic::AtomicI64=core::sync::atomic::AtomicI64::new(0);
        static ACTIVE:core::sync::atomic::AtomicBool=core::sync::atomic::AtomicBool::new(false);
        pub struct Control(core::sync::atomic::AtomicBool);
        impl Control {
            pub fn new()->Self {Self(core::sync::atomic::AtomicBool::new(false))}
            pub fn cancel(&self) {self.0.store(true,core::sync::atomic::Ordering::Release)}
            pub fn cancelled(&self)->bool {self.0.load(core::sync::atomic::Ordering::Acquire)}
            pub fn stage(&self)->&'static str {"HOST"}
            pub fn enter(&self,_:u64)->super::Result<Scope<'_>> {
                let error=ENTER_ERROR.load(core::sync::atomic::Ordering::Acquire);
                if error!=0 {return Err(error)}
                assert!(!ACTIVE.swap(true,core::sync::atomic::Ordering::AcqRel));
                Ok(Scope(self))
            }
        }
        pub struct Scope<'a>(&'a Control);
        impl Scope<'_> {
            pub fn reserve_completion<T>(&self,_:u64,work:impl FnOnce()->T)->T {work()}
        }
        impl Drop for Scope<'_> {
            fn drop(&mut self) {ACTIVE.store(false,core::sync::atomic::Ordering::Release)}
        }
        pub fn active()->bool {ACTIVE.load(core::sync::atomic::Ordering::Acquire)}
        pub fn set_enter_error(e:i64) {ENTER_ERROR.store(e,core::sync::atomic::Ordering::Release)}
        pub fn check_work()->super::Result<()> {check()}
        pub fn phase(_:u8) {}
        pub fn check()->super::Result<()> {
            let e=ERROR.load(core::sync::atomic::Ordering::Acquire);
            if e==0 {Ok(())} else {Err(e)}
        }
        pub fn set_error(e:i64) {ERROR.store(e,core::sync::atomic::Ordering::Release)}
    }
    pub mod html {pub fn entity(_: &[u8])->Option<u8>{None}}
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
        impl core::fmt::Display for Error {
            fn fmt(&self,f:&mut core::fmt::Formatter<'_>)->core::fmt::Result {write!(f,"{:?}",self)}
        }
        pub struct Url;
        impl Url {pub fn parse(s:&str)->Result<Self,Error>{
            if s.starts_with("https://") {Ok(Self)} else {Err(Error::Limit)}
        }}
        impl From<i64> for Error {fn from(e:i64)->Self {Self::System(e)}}
        impl From<core::fmt::Error> for Error {fn from(_:core::fmt::Error)->Self {Self::Limit}}
        pub struct Client {
            headers:&'static mut [u8],body:&'static mut [u8],tls:Option<u64>,
            pub idle:bool,pub cleanups:usize,pub cleanup_in_scope:bool,pub fail_cleanup:bool,
        }
        impl Client {
            pub fn set_keep_alive(&mut self,_:bool) {}
            pub fn with_bounded_buffers(headers:&'static mut [u8],body:&'static mut [u8])->Result<Self,Error> {
                super::memory::fail_stage("client")?;
                Ok(Self{headers,body,tls:None,idle:false,cleanups:0,cleanup_in_scope:false,fail_cleanup:false})
            }
            pub fn preallocate_tls_workspace(&mut self)->Result<(),Error> {
                super::memory::fail_stage("tls")?;
                self.tls=Some(super::memory::reserve(2,3)?);Ok(())
            }
            pub fn close_idle_connections(&mut self)->Result<(),Error> {
                self.idle=false;
                self.cleanups+=1;
                self.cleanup_in_scope=super::request::active();
                if self.fail_cleanup {Err(Error::System(super::UNAVAILABLE))} else {Ok(())}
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
''' .replace("BUFFER_PATH", str(root / "user/src/buffer.rs")) \
    .replace("REQUEST_PATH", str(root / "user/src/request.rs")) \
    .replace("CONSOLE_PATH", str(root / "apps/src/console.rs")) \
    .replace("UI_PATH", str(root / "apps/src/ui.rs")) \
    .replace("INVALIDATION_PATH", str(root / "apps/src/bin/minikwm/invalidation.rs")) + models + r'''
mod browser {
    use super::{NativeModel,os};
    use os::http::Error;
    use core::fmt::Write;
    use minik_apps::{browser::{HISTORY,LINKS,URL},engine::{self,Engine,NONE}};
    use os::buffer::Buffer;
    const DESKTOP_DOM:usize=8192;
    const DESKTOP_RULES:usize=6144;
    const DESKTOP_STRINGS:usize=1024*1024;
    const DESKTOP_LINKS:usize=512;
    const DESKTOP_ATTRIBUTES:usize=8192;
    const BASIC_BODY:usize=96*1024;
    #[derive(Clone,Copy)] enum ScriptLoadError {}
    impl core::fmt::Display for ScriptLoadError {
        fn fmt(&self,_:&mut core::fmt::Formatter<'_>)->core::fmt::Result {match *self {}}
    }
    fn metrics()->engine::Metrics<'static> {engine::Metrics::fixed(|_|8,|_|16)}
    mod images {
        use super::os;
        pub const ENTRIES:usize=16;
        pub struct Cache {pub profile:bool,pub loaded:usize,pub failed:usize}
        impl Cache {
            pub fn new(profile:bool)->Result<&'static mut Self,os::http::Error> {
                os::memory::fail_stage("images")?;
                let p=os::memory::reserve(1,3)? as *mut Self;
                unsafe {p.write(Self{profile,loaded:0,failed:0});Ok(&mut *p)}
            }
            pub fn reset(&mut self) {self.loaded=0;self.failed=0;}
        }
    }
    mod fonts {
        use super::os;
        pub struct Cache {
            pub profile:bool,pub scale:i32,pub loaded:usize,pub failed:usize,
            pub fallback:core::cell::Cell<usize>,pub error:Option<minik_apps::font::Error>,
            pub advance:i32,
        }
        impl Cache {
            pub fn new(profile:bool,scale:i32)->Result<&'static mut Self,os::http::Error> {
                os::memory::fail_stage("fonts")?;
                let p=os::memory::reserve(1,3)? as *mut Self;
                unsafe {p.write(Self{profile,scale,loaded:0,failed:0,
                    fallback:core::cell::Cell::new(0),error:None,advance:8});Ok(&mut *p)}
            }
            pub fn scale(&mut self,scale:i32) {self.scale=scale.clamp(1,4)}
            pub fn reset(&mut self) {self.loaded=0;self.failed=0;self.error=None;}
            pub fn invalidate_paints(&mut self) {}
            pub fn has_text_metrics(&self)->bool {false}
        }
        impl minik_apps::engine::TextMetrics for Cache {
            fn advance(&self,_:&str,_:u16,_:u16,_:char)->Result<Option<i32>,minik_apps::font::Error>{
                Ok(Some(self.advance*64))
            }
            fn height(&self,_:&str,_:u16,_:u16)->Result<Option<i32>,minik_apps::font::Error>{
                Ok(Some(16))
            }
        }
    }
    fn host_storage_len()->usize {
        if os::memory::STATE.lock().unwrap().stage=="storage" {0} else {engine::js::OBJECTS}
    }
''' + arenas + intrinsic + page_fields + "\nimpl Page {\n" + constructors + page_operations + r'''
    fn load_visible_fonts(&mut self)->bool {
        let error=FONT_PHASE_ERROR.swap(0,core::sync::atomic::Ordering::AcqRel);
        if error!=0 {os::request::set_error(error)}
        false
    }
    fn report(&mut self,_:Result<(),Error>) {}
    fn refresh_images_with_fonts(&mut self,_:bool) {
        if self.engine.paint_count>0 {self.images.loaded+=1}
        let error=IMAGE_PHASE_ERROR.swap(0,core::sync::atomic::Ordering::AcqRel);
        if error!=0 {os::request::set_error(error)}
    }
    fn refresh_images(&mut self) {self.refresh_images_with_fonts(true)}
    fn navigate(&mut self,url:&str)->Result<(),Error> {
        self.client.idle=true;
        if url.contains("error") {Err(Error::Limit)} else {Ok(())}
    }
    fn key(&mut self,_:u64,_:&[u8]) {self.client.idle=true;}
    fn click(&mut self,_:i32,_:i32,_:crate::Rect) {self.client.idle=true;}
    fn viewport(&mut self,_:crate::Rect) {self.client.idle=true;}
    fn load_scripts(&mut self) {
        SCRIPT_CALLS.fetch_add(1,core::sync::atomic::Ordering::AcqRel);
    }
    fn rebuild_links(&mut self,_:&os::http::Url) {
        self.links=self.engine.nodes[..self.engine.count].iter()
            .filter(|node|node.href.len>0 && node.bounds.h>0).count();
    }
    fn memory_snapshot(&mut self) {
        assert!(os::memory::contains(self as *const Self as u64),
            "Page constructor must initialize its model mapping, not a by-value stack Page");
        os::memory::STATE.lock().unwrap().snapshots+=1;
    }
}
mod worker {
    use super::{Page,NativeModel,os,Buffer,URL};
    use core::{cell::UnsafeCell,ptr::NonNull,sync::atomic::{AtomicBool,AtomicUsize,Ordering}};
    use core::fmt::Write;
    use crate::Rect;
    use minik_apps::browser::Preview;
    const LOAD_BUDGET_MS:u64=30_000;
    const COMPLETION_BUDGET_MS:u64=5_000;
    pub(super) struct PreviewSink(NonNull<Job>);
''' + shared + wrapper + r'''
    pub(super) fn page(b:&Browser)->&Page {b.page.as_ref().unwrap()}
    pub(super) fn page_mut(b:&mut Browser)->&mut Page {b.page.as_mut().unwrap()}
    pub(super) fn begin_clock_job(b:&mut Browser) {
        let p=b.page.take().unwrap();
        b.job=Some(Shared::new(p,Command::Tick(0)).ok().unwrap());
        b.progress_tick=5000;
    }
    pub(super) fn finish_clock_job(b:&mut Browser) {
        b.job.as_ref().unwrap().job().done.store(true,Ordering::Release);
    }
    pub(super) fn recover(p:&mut Page,control:&os::request::Control,expired:bool) {
        complete_resources(p,control,expired,None)
    }
    pub(super) fn recover_after_navigation(p:&mut Page,generation:u64) {
        complete_resources(p,&os::request::Control::new(),true,Some(generation))
    }
    pub(super) fn late_cancel(p:NativeModel<Page>)->NativeModel<Page> {
        let job=Shared::new(p,Command::Tick(0)).ok().unwrap();
        let page=unsafe {(*job.job().page.get()).as_mut().unwrap()};
        page.current.clear();page.current.write_str("https://abandoned.test/").unwrap();
        page.depth+=1;
        job.job().done.store(true,Ordering::Release);
        job.job().control.cancel();
        job.take_page().unwrap()
    }
    pub(super) fn execute(p:NativeModel<Page>,cancel:bool,error:bool)->NativeModel<Page> {
        let mut url=Buffer::<URL>::default();
        url.write_str(if error {"https://error.test/"} else {"https://ok.test/"}).unwrap();
        let shared=Shared::new(p,Command::Url(url)).ok().unwrap();
        if cancel {shared.job().control.cancel()}
        assert_eq!(run(shared.worker_reference()),0);
        assert!(!os::request::active(),"scope outlived worker retirement");
        shared.take_page().unwrap()
    }
}
pub use worker::Browser;
#[test]
fn worker_deadlines_dispatch_future_vm_turns_without_polling_or_advancing_queries() {
    os::memory::reset(0,"");
    os::request::set_error(0);
    let mut b=Browser::new(true,1).unwrap();
    assert_eq!(b.wake_deadline(1000),2000);
    {
        let p=worker::page_mut(&mut b);
        p.code=200;
        p.current.write_str("https://clock.test/").unwrap();
        p.engine.parse_markup(b"<p>Clock</p>",false,os::html::entity).unwrap();
        p.vm.set_clock(1000).unwrap();
        p.vm.run_external_classic(&mut p.engine,b"let calls=0;setTimeout(()=>calls++,10);").unwrap();
    }
    for now in [1000,1009] {
        assert_eq!(b.wake_deadline(now),1010);
        assert!(!b.tick(now));
        assert_eq!(worker::page(&b).vm.next_turn_deadline(),Some(1010));
    }
    assert!(b.tick(1010));
    assert_eq!(b.wake_deadline(1010),2010);
    {
        let p=worker::page_mut(&mut b);
        p.vm.run_external_classic(&mut p.engine,b"if(calls!==1){missing();}").unwrap();
    }
    worker::begin_clock_job(&mut b);
    assert_eq!(b.wake_deadline(5001),5250);
    worker::finish_clock_job(&mut b);
    assert_eq!(b.wake_deadline(5001),5001);
    assert!(b.tick(5001));
    assert_eq!(b.wake_deadline(5001),6001);
    drop(b);
    let state=os::memory::STATE.lock().unwrap();
    assert!(state.live.is_empty());assert_eq!(state.allocated,state.unmapped);
}
#[test]
fn worker_deadlines_do_not_wrap_long_guest_uptime_into_the_vm_clock_or_spin_on_failure() {
    os::memory::reset(0,"");
    os::request::set_error(0);
    let mut b=Browser::new(true,1).unwrap();
    let max=u64::from(u32::MAX);
    {
        let p=worker::page_mut(&mut b);
        p.code=200;
        p.current.write_str("https://clock.test/").unwrap();
        p.engine.parse_markup(b"<p>Clock</p>",false,os::html::entity).unwrap();
        p.vm.set_clock(u32::MAX-1).unwrap();
        p.vm.run_external_classic(&mut p.engine,b"setTimeout(()=>{},1);").unwrap();
    }
    assert_eq!(b.wake_deadline(max-1),max);
    assert!(!b.tick(max-1));
    assert!(b.tick(max));
    assert_eq!(b.wake_deadline(max),max+1000);
    {
        let p=worker::page_mut(&mut b);
        p.vm.run_external_classic(&mut p.engine,b"setTimeout(()=>{},0);").unwrap();
    }
    assert_eq!(b.wake_deadline(max+1),max+1);
    assert!(b.tick(max+1));
    assert_eq!(worker::page(&b).engine.script_error,Some(engine::js::Error::Arithmetic));
    assert_eq!(b.wake_deadline(max+1),max+1001);
    assert!(!b.tick(max+1));
    assert_eq!(b.wake_deadline(1u64<<40),(1u64<<40)+1000);
    assert_eq!(b.wake_deadline(u64::MAX),u64::MAX);
    drop(b);
    let state=os::memory::STATE.lock().unwrap();
    assert!(state.live.is_empty());assert_eq!(state.allocated,state.unmapped);
}
#[test]
fn worker_always_releases_idle_transport_before_publication_and_scope_retirement() {
    for (cancel,error,start_failure,cleanup_failure) in [
        (false,false,false,false),(false,true,false,false),(true,false,false,false),
        (false,false,true,false),(true,false,false,true),
    ] {
        os::memory::reset(0,"");
        os::request::set_error(0);
        let mut page=Page::new(true,1).unwrap();
        page.client.idle=true;
        page.client.fail_cleanup=cleanup_failure;
        if start_failure {os::request::set_enter_error(os::INVALID)}
        let page=worker::execute(page,cancel,error);
        os::request::set_enter_error(0);
        assert!(!page.client.idle,"visible idle Browser retained transport");
        assert_eq!(page.client.cleanups,1);
        assert_eq!(page.client.cleanup_in_scope,!start_failure,
            "cleanup lost cancellation/deadline scope");
        drop(page);
        let state=os::memory::STATE.lock().unwrap();
        assert!(state.live.is_empty());assert_eq!(state.allocated,state.unmapped);
    }
}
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
            assert!(p.page_error.is_none() && !p.resources_incomplete && p.preview_sink.is_none() && p.intrinsic.is_none());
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
    static LAYOUT_ALLOWED:core::sync::atomic::AtomicBool=core::sync::atomic::AtomicBool::new(true);
    static FONT_PHASE_ERROR:core::sync::atomic::AtomicI64=core::sync::atomic::AtomicI64::new(0);
    static IMAGE_PHASE_ERROR:core::sync::atomic::AtomicI64=core::sync::atomic::AtomicI64::new(0);
    static SCRIPT_CALLS:core::sync::atomic::AtomicUsize=core::sync::atomic::AtomicUsize::new(0);
    fn work_allowed()->bool {LAYOUT_ALLOWED.load(core::sync::atomic::Ordering::Acquire)}
    fn fixture()->NativeModel<Page> {
        os::memory::reset(0,"");
        os::request::set_error(0);FONT_PHASE_ERROR.store(0,core::sync::atomic::Ordering::Release);
        IMAGE_PHASE_ERROR.store(0,core::sync::atomic::Ordering::Release);
        SCRIPT_CALLS.store(0,core::sync::atomic::Ordering::Release);
        let mut p=Page::new(true,1).unwrap();
        p.current.write_str("https://current.test/").unwrap();p.code=200;
        p.width=600;p.viewport_height=200;
        p.engine.parse_markup(b"<style>h1{background:#123456}</style><h1>Current document</h1><a href='/next'>Next</a>",
            false,os::html::entity).unwrap();
        p.engine.external_stylesheet(b"h1{background-color:#123456}").unwrap();
        p.stylesheet_loaded=1;
        p.engine.set_work_check(Some(work_allowed));
        p
    }
    #[test]
    fn expired_network_does_not_destroy_operation_bounded_css_layout() {
        let mut p=fixture();
        let mut html=String::from("<style>.hidden{display:none}</style><h1>Visible content</h1>");
        for _ in 0..1250 {html.push_str("<span class='hidden'>hidden</span>")}
        p.engine.parse_markup(html.as_bytes(),false,os::html::entity).unwrap();
        let mut css=String::new();
        for i in 0..3000 {css.push_str(&format!(".unused-{i}{{color:#112233}}"))}
        css.push_str("h1{background-color:#123456}");
        p.engine.external_stylesheet(css.as_bytes()).unwrap();
        assert!(p.engine.count>2500 && p.engine.rule_count>3000);
        p.engine.set_work_check(Some(||crate::native_request::check_work().is_ok()));
        crate::NOW.store(100,core::sync::atomic::Ordering::Release);
        let control=crate::native_request::Control::new();
        let _scope=control.enter(1000).unwrap();
        crate::NOW.store(1200,core::sync::atomic::Ordering::Release);
        assert_eq!(crate::native_request::check(),Err(os::TIMED_OUT));
        p.layout_content().unwrap();
        assert!(p.engine.paint_count>0);
        assert!(p.engine.paints[..p.engine.paint_count].iter().any(|paint|paint.color==0x123456));
        assert_eq!(crate::native_request::check(),Err(os::TIMED_OUT));
        control.cancel();
        assert_eq!(p.layout_content(),Err(engine::Error::Interrupted));
    }
    #[test]
    fn visible_resources_finish_before_scripts_and_keep_paints_on_resource_timeout() {
        let mut p=fixture();
        p.engine.set_work_check(Some(||os::request::check().is_ok()));
        IMAGE_PHASE_ERROR.store(os::TIMED_OUT,core::sync::atomic::Ordering::Release);
        p.finish_load().unwrap();
        assert!(p.page_error.is_none() && p.resources_incomplete && p.engine.paint_count>0);
        assert_eq!(p.images.loaded,1);
        assert_eq!(SCRIPT_CALLS.load(core::sync::atomic::Ordering::Acquire),0);
        assert!(p.status.text().starts_with("PARTIAL VISUAL: RESOURCE DEADLINE"));
        os::request::set_error(0);
        p.finish_load().unwrap();
        assert_eq!(SCRIPT_CALLS.load(core::sync::atomic::Ordering::Acquire),1);
        assert!(p.engine.paint_count>0 && p.links==1);
    }
    #[test]
    fn resource_deadline_before_layout_produces_visual_without_hiding_js_errors() {
        let mut p=fixture();
        LAYOUT_ALLOWED.store(false,core::sync::atomic::Ordering::Release);
        assert_eq!(p.layout_content(),Err(engine::Error::Interrupted));
        p.page_error=Some(engine::Error::Interrupted);
        p.engine.script_error=Some(engine::js::Error::Syntax);
        LAYOUT_ALLOWED.store(true,core::sync::atomic::Ordering::Release);
        worker::recover(&mut p,&os::request::Control::new(),true);
        assert_eq!(p.page_error,None);assert!(p.resources_incomplete && p.engine.paint_count>0);
        assert!(p.engine.paints[..p.engine.paint_count].iter().any(|paint|paint.color==0x123456));
        assert!(p.status.text().starts_with("PARTIAL VISUAL: RESOURCE DEADLINE"));
        assert!(p.status.text().contains("JS ERROR:") && p.status.text().contains("FONTS OK"));
        assert_eq!(p.links,1);
    }
    #[test]
    fn font_phase_deadline_recomputes_complete_paints_using_current_metrics() {
        let mut p=fixture();
        LAYOUT_ALLOWED.store(true,core::sync::atomic::Ordering::Release);
        p.layout_content().unwrap();
        let before=p.engine.height;
        p.fonts.get_mut().advance=48;
        p.page_error=Some(engine::Error::Interrupted);p.engine.paint_count=0;
        worker::recover(&mut p,&os::request::Control::new(),true);
        assert!(p.engine.paint_count>0 && p.engine.height>before);
        assert!(p.resources_incomplete && p.page_error.is_none());
    }
    #[test]
    fn font_timeout_retains_valid_first_paint_but_cancellation_does_not() {
        let mut p=fixture();
        LAYOUT_ALLOWED.store(true,core::sync::atomic::Ordering::Release);
        FONT_PHASE_ERROR.store(os::TIMED_OUT,core::sync::atomic::Ordering::Release);
        p.relayout();
        assert!(p.page_error.is_none() && p.resources_incomplete && p.engine.paint_count>0);
        os::request::set_error(0);
        FONT_PHASE_ERROR.store(os::UNAVAILABLE,core::sync::atomic::Ordering::Release);
        p.relayout();
        assert_eq!(p.page_error,Some(engine::Error::Interrupted));assert_eq!(p.engine.paint_count,0);
    }
    #[test]
    fn exhausted_completion_keeps_text_fallback_and_cancellation_never_recovers() {
        let mut p=fixture();
        p.page_error=Some(engine::Error::Interrupted);
        LAYOUT_ALLOWED.store(false,core::sync::atomic::Ordering::Release);
        worker::recover(&mut p,&os::request::Control::new(),true);
        assert_eq!(p.page_error,Some(engine::Error::Interrupted));assert_eq!(p.engine.paint_count,0);
        assert!(p.status.text().contains("HTML TEXT FALLBACK") && !p.status.text().contains("PARTIAL VISUAL:"));
        LAYOUT_ALLOWED.store(true,core::sync::atomic::Ordering::Release);
        p.resources_incomplete=false;
        worker::recover(&mut p,&os::request::Control::new(),false);
        assert!(!p.resources_incomplete && p.page_error.is_some() && p.engine.paint_count==0);
        let control=os::request::Control::new();control.cancel();
        worker::recover(&mut p,&control,true);
        assert!(!p.resources_incomplete && p.page_error.is_some() && p.engine.paint_count==0);
    }
    #[test]
    fn late_cancelled_generation_discards_paints_and_does_not_replace_previous_url() {
        let mut p=fixture();
        LAYOUT_ALLOWED.store(true,core::sync::atomic::Ordering::Release);
        p.page_error=Some(engine::Error::Interrupted);
        worker::recover(&mut p,&os::request::Control::new(),true);
        assert!(p.engine.paint_count>0);
        let mut p=worker::late_cancel(p);
        assert_eq!(p.current.text(),"https://current.test/");
        assert!(p.code==0 && p.engine.paint_count==0 && !p.resources_incomplete && p.links==0);
        assert!(p.status.text().starts_with("CANCELLED:"));
        p.engine.parse_markup(b"<h1>Next generation only</h1>",false,os::html::entity).unwrap();
        p.layout_content().unwrap();
        assert!(p.engine.paints[..p.engine.paint_count].iter()
            .filter(|paint|paint.text_node!=NONE)
            .all(|paint|!p.engine.text(paint.text).contains("Current")));
    }
    #[test]
    fn failed_navigation_never_promotes_previous_interrupted_document_to_success() {
        let mut p=fixture();
        LAYOUT_ALLOWED.store(true,core::sync::atomic::Ordering::Release);
        p.page_error=Some(engine::Error::Interrupted);
        let generation=p.document_generation;
        worker::recover_after_navigation(&mut p,generation);
        assert!(p.page_error.is_some() && !p.resources_incomplete && p.engine.paint_count==0);
        p.engine.parse_markup(b"<h1>New response</h1>",false,os::html::entity).unwrap();
        p.document_generation=p.document_generation.wrapping_add(1);
        worker::recover_after_navigation(&mut p,generation);
        assert!(p.page_error.is_none() && p.resources_incomplete && p.engine.paint_count>0);
        assert!(p.engine.paints[..p.engine.paint_count].iter()
            .filter(|paint|paint.text_node!=NONE)
            .all(|paint|!p.engine.text(paint.text).contains("Current")));
    }
''' + r'''
use super::{App,Desktop,Rect,invalidation};
struct ObservedContent {browser:Option<Browser>}
struct ObservedOutput {invalidation:core::cell::RefCell<invalidation::Frame>}
fn observed_browser_poll(c:&mut ObservedContent,d:&Desktop,display:&ObservedOutput,now:u64)->(Option<Rect>,bool) {
    let mut dirty:Option<Rect>=None;
    let mut only_cursor=true;
''' + observed_browser + r'''
    (dirty,only_cursor)
}
#[test]
fn hidden_browser_timer_and_async_publication_are_observed_before_visibility() {
    os::memory::reset(0,"");
    os::request::set_error(0);
    let mut b=Browser::new(true,1).unwrap();
    {
        let p=worker::page_mut(&mut b);
        p.code=200;
        p.current.write_str("https://clock.test/").unwrap();
        p.engine.parse_markup(b"<p>Clock</p>",false,os::html::entity).unwrap();
        p.vm.set_clock(1000).unwrap();
        p.vm.run_external_classic(&mut p.engine,b"let calls=0;setTimeout(()=>calls++,10);").unwrap();
    }
    let mut c=ObservedContent{browser:Some(b)};
    let display=ObservedOutput{invalidation:core::cell::RefCell::new(invalidation::Frame::new())};
    let mut d=Desktop::new(1280,800);
    assert!(!d.visible_app(App::Browser));
    for (dx,dy,buttons) in [(-256,80,0),(0,0,1),(12,9,1)] {
        display.invalidation.borrow_mut().pointer(&mut d,dx,dy,buttons);
    }
    assert_ne!(display.invalidation.borrow().snapshot().placement,0);
    let (dirty,only_cursor)=observed_browser_poll(&mut c,&d,&display,1010);
    assert!(dirty.is_none() && only_cursor);
    let state=display.invalidation.borrow().snapshot();
    assert!(state.unknown);
    assert_ne!(state.windows & (1<<App::Browser.window_id()),0);
    assert_ne!(state.sources & (1<<invalidation::Source::Pointer as u16),0);
    {
        let p=worker::page_mut(c.browser.as_mut().unwrap());
        p.vm.run_external_classic(&mut p.engine,b"if(calls!==1){missing();}").unwrap();
    }
    display.invalidation.borrow_mut().begin(10);
    worker::begin_clock_job(c.browser.as_mut().unwrap());
    worker::finish_clock_job(c.browser.as_mut().unwrap());
    display.invalidation.borrow_mut().completion(11);
    let (dirty,only_cursor)=observed_browser_poll(&mut c,&d,&display,5001);
    assert!(dirty.is_none() && only_cursor);
    assert_eq!(c.browser.as_ref().unwrap().wake_deadline(5001),6001);
    let state=display.invalidation.borrow().snapshot();
    assert!(state.unknown);
    assert_ne!(state.windows & (1<<App::Browser.window_id()),0);
    assert_ne!(state.sources & (1<<invalidation::Source::Completion as u16),0);
    {
        let p=worker::page_mut(c.browser.as_mut().unwrap());
        p.vm.set_clock(5001).unwrap();
        p.vm.run_external_classic(&mut p.engine,b"setTimeout(()=>calls++,1);").unwrap();
    }
    d.open_app(App::Browser.window_id(),App::Browser);
    let (dirty,only_cursor)=observed_browser_poll(&mut c,&d,&display,5002);
    assert_eq!(dirty,Some(d.windows[App::Browser.window_id()]));
    assert!(!only_cursor);
    drop(c);
    let state=os::memory::STATE.lock().unwrap();
    assert!(state.live.is_empty());
    assert_eq!(state.allocated,state.unmapped);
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
