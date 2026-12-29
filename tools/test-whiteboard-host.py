#!/usr/bin/env python3
"""HOST-only: actual Whiteboard adapter/staged storage, explicit Minik API stubs.

No guest execution or native syscall, quota, permission or framebuffer qualification.
"""
from pathlib import Path
import os
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent


def arena_hook_checks():
    native = (ROOT / "apps/src/bin/minikwm.rs").read_text()
    before = native.index("let preferences_before = c.settings.prefs;")
    before += len("let preferences_before = c.settings.prefs;")
    event_hook = native[before:native.index("c.files_app.layout(", before)]
    start = native.index("if d.apps[d.focused()] == App::Arcade",
                         native.index("let previous_menu = c.menu.open;"))
    end = native.index("{", start)
    depth = 1
    while depth:
        end += 1
        depth += (native[end] == "{") - (native[end] == "}")
    pointer_hook = native[end + 1:native.index("if d.buttons & !buttons != 0", end)]
    return r'''
use wm::App;
#[derive(Default)]
struct Capture { open:bool }
#[derive(Default)]
struct CaptureMenu { open:Option<u8> }
#[derive(Default)]
struct PointerBoard { cancelled:usize, dispatched:usize }
impl PointerBoard {
    fn cancel_pointer(&mut self) { self.cancelled+=1; }
    fn dragging(&self)->bool { self.cancelled==0 }
    fn pointer(&mut self,_:Rect,_:i32,_:i32,_:bool,_:bool) { self.dispatched+=1; }
}
struct ArenaContent {
    whiteboard:Option<PointerBoard>, launcher:Capture, search:Capture, menu:CaptureMenu,
}
struct HostContentArena(Box<ArenaContent>);
impl core::ops::Deref for HostContentArena {
    type Target=ArenaContent;
    fn deref(&self)->&Self::Target { &self.0 }
}
impl core::ops::DerefMut for HostContentArena {
    fn deref_mut(&mut self)->&mut Self::Target { &mut self.0 }
}
fn actual_event_hook(c:&mut HostContentArena,d:&wm::Desktop) {
''' + event_hook + r'''
}
fn actual_pointer_hook(c:&mut HostContentArena,d:&wm::Desktop,menu_capture:bool,
    space_capture:bool)->(Option<Rect>,bool) {
    let buttons=d.buttons;
    let mut dirty:Option<Rect>=None;
    let mut only_cursor=true;
''' + pointer_hook + r'''
    (dirty,only_cursor)
}
#[test]
fn whiteboard_native_arena_dispatch_borrows_and_captures() {
    let mut d=wm::Desktop::new(1280,800);
    d.open_app(App::Whiteboard.window_id(),App::Whiteboard);
    for flags in 0..32 {
        let content=||HostContentArena(Box::new(ArenaContent {
            whiteboard:Some(PointerBoard::default()),
            launcher:Capture{open:flags&1!=0}, search:Capture{open:flags&2!=0},
            menu:CaptureMenu{open:if flags&4!=0 {Some(0)} else {None}},
        }));
        let mut c=content();
        actual_event_hook(&mut c,&d);
        assert_eq!(c.whiteboard.as_ref().unwrap().cancelled,usize::from(flags&7!=0));
        let mut c=content();
        let (dirty,only_cursor)=actual_pointer_hook(&mut c,&d,flags&8!=0,flags&16!=0);
        let board=c.whiteboard.as_ref().unwrap();
        assert_eq!(board.cancelled,usize::from(flags!=0));
        assert_eq!(board.dispatched,usize::from(flags==0));
        assert_eq!(dirty.is_some(),flags==0);
        assert_eq!(only_cursor,flags!=0);
    }
}
'''


def main():
    (ROOT / "build").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="whiteboard-host-", dir=ROOT / "build") as directory:
        work = Path(directory)
        modules = "\n".join(
            f'#[path = "{ROOT / path}"] pub mod {name};'
            for name, path in [
                ("desktop", "apps/src/desktop.rs"),
                ("wm", "apps/src/wm.rs"),
                ("whiteboard", "apps/src/whiteboard.rs"),
                ("whiteboard_client", "apps/src/whiteboard_client.rs"),
                ("office_storage", "apps/src/office_storage.rs"),
                ("whiteboard_view", "apps/src/bin/minikwm/whiteboard_view.rs"),
            ]
        )
        source = work / "checks.rs"
        source.write_text(r'''
#![allow(dead_code)]
extern crate self as minik_apps;
extern crate self as minik_user;
use crate as os;
use std::{alloc::{alloc_zeroed, dealloc, Layout}, fs::{File, OpenOptions},
    io::{Read, Write}, path::PathBuf, sync::{Mutex, atomic::{AtomicBool, AtomicUsize, Ordering}}};
use wm::Rect;
pub type Result<T> = core::result::Result<T, i64>;
pub const INVALID:i64=-1;
pub const TOO_LARGE:i64=-2;
pub const BUSY:i64=-3;
pub const NOT_FOUND:i64=-4;
pub const EXISTS:i64=-5;
pub const NO_MEMORY:i64=-6;
pub const IO:i64=-7;
pub const PAGE_SIZE:usize=4096;
pub const VM_READ:u64=1;
pub const VM_WRITE:u64=2;
pub const OPEN_READ:u64=1;
pub const OPEN_WRITE:u64=2;
pub use std::eprintln;
static FILES:Mutex<Vec<Option<File>>>=Mutex::new(Vec::new());
static FAIL_WRITE:AtomicBool=AtomicBool::new(false);
static FAIL_FLUSH:AtomicUsize=AtomicUsize::new(0);
static MAPPINGS:AtomicUsize=AtomicUsize::new(0);
fn error(e:std::io::Error)->i64 { match e.kind() {
    std::io::ErrorKind::NotFound=>NOT_FOUND,
    std::io::ErrorKind::AlreadyExists=>EXISTS, _=>IO } }
fn path(p:&str)->Result<PathBuf> {
    if !desktop::valid_path(p) { return Err(INVALID); }
    Ok(PathBuf::from(std::env::var("WHITEBOARD_TEST_ROOT").unwrap())
        .join(p.strip_prefix("/data/").ok_or(INVALID)?))
}
pub fn error_message(_:i64)->&'static str { "HOST stub error" }
pub fn monotonic_ms()->Result<u64> { Ok(1000) }
pub mod memory {
    use super::*;
    pub fn reserve(pages:usize,_:u64)->Result<u64> {
        assert!(pages<=48,"Whiteboard allocation exceeds its documented bound");
        let p=unsafe { alloc_zeroed(Layout::from_size_align(pages*PAGE_SIZE,PAGE_SIZE).unwrap()) };
        if p.is_null() { return Err(NO_MEMORY); }
        MAPPINGS.fetch_add(1,Ordering::SeqCst);
        Ok(p as u64)
    }
    pub fn unmap(p:u64,pages:usize)->Result<()> {
        unsafe { dealloc(p as *mut u8,Layout::from_size_align(pages*PAGE_SIZE,PAGE_SIZE).unwrap()); }
        MAPPINGS.fetch_sub(1,Ordering::SeqCst);
        Ok(())
    }
}
pub fn open(p:&str,flags:u64)->Result<u64> {
    let file=OpenOptions::new().read(flags==OPEN_READ).write(flags==OPEN_WRITE)
        .open(path(p)?).map_err(error)?;
    let mut files=FILES.lock().unwrap();
    files.push(Some(file));
    Ok((files.len()-1) as u64)
}
pub fn close(fd:u64)->Result<()> {
    FILES.lock().unwrap().get_mut(fd as usize).ok_or(INVALID)?.take().ok_or(INVALID)?;
    Ok(())
}
pub fn read(fd:u64,out:&mut[u8])->Result<usize> {
    FILES.lock().unwrap()[fd as usize].as_mut().ok_or(INVALID)?.read(out).map_err(error)
}
pub fn write_all(fd:u64,bytes:&[u8])->Result<()> {
    if FAIL_WRITE.swap(false,Ordering::SeqCst) { return Err(IO); }
    FILES.lock().unwrap()[fd as usize].as_mut().ok_or(INVALID)?.write_all(bytes).map_err(error)
}
pub fn create(p:&str,dir:bool)->Result<()> {
    if dir { std::fs::create_dir(path(p)?).map_err(error) }
    else { OpenOptions::new().create_new(true).write(true).open(path(p)?).map(|_|()).map_err(error) }
}
pub fn unlink(p:&str)->Result<()> { std::fs::remove_file(path(p)?).map_err(error) }
pub fn rename(a:&str,b:&str)->Result<()> { std::fs::rename(path(a)?,path(b)?).map_err(error) }
pub fn rename_no_replace(a:&str,b:&str)->Result<()> {
    // Test shim only; Minik provides the actual atomic no-replace operation.
    if path(b)?.exists() { return Err(EXISTS); } rename(a,b)
}
pub fn storage_flush()->Result<()> {
    let n=FAIL_FLUSH.load(Ordering::SeqCst);
    if n!=0 && FAIL_FLUSH.fetch_sub(1,Ordering::SeqCst)==1 { Err(IO) } else { Ok(()) }
}
pub mod control {
    use super::*;
    pub struct Stat { pub kind:u8,pub uid:u32,pub gid:u32,pub mode:u64 }
    fn stat_of(meta:std::fs::Metadata)->Stat { Stat { kind:u8::from(meta.is_dir()),uid:0,gid:0,mode:0o600 } }
    pub fn fstat(fd:u64)->Result<Stat> {
        FILES.lock().unwrap()[fd as usize].as_ref().ok_or(INVALID)?
            .metadata().map(stat_of).map_err(error)
    }
    pub fn stat(p:&str)->Result<Stat> { std::fs::metadata(path(p)?).map(stat_of).map_err(error) }
    pub fn chown(_:&str,_:u64,_:u64)->Result<()> { Ok(()) }
    pub fn chmod(_:&str,_:u64)->Result<()> { Ok(()) }
}
pub struct Row<'a> {
    x:i32,y:i32,physical_y:i32,scale:i32,large_font:&'static[u8],inter2:&'static[u8],pixels:&'a mut[u32],
}
impl Row<'_> {
    fn rect(&mut self,r:Rect,color:u32) {
        if self.y<r.y || self.y>=r.y+r.h { return; }
        let left=(r.x*self.scale).max(self.x);
        let right=((r.x+r.w)*self.scale).min(self.x+self.pixels.len() as i32);
        if left<right { self.pixels[(left-self.x) as usize..(right-self.x) as usize].fill(color); }
    }
    fn small_text(&mut self,x:i32,y:i32,text:&str,color:u32) {
        // Drawing stub deliberately fills glyph boxes to expose any clip leaks.
        self.rect(Rect{x,y,w:text.len() as i32*6,h:7},color);
    }
}
''' + modules + r'''
#[test]
fn whiteboard_native_pen_scanlines_stay_inside_endpoints() {
    let r=Rect{x:20,y:40,w:980,h:600};
    let canvas=whiteboard_client::canvas(r);
    let ink=0x42566c;
    let mut document=Box::<whiteboard::Board>::new_uninit();
    let mut document=unsafe { whiteboard::Board::init_at(document.as_mut_ptr()); document.assume_init() };
    let mut board=whiteboard_view::Whiteboard::new().unwrap();
    let mut bytes=vec![0;whiteboard::FILE_BYTES];
    for (a,b) in [
        ((100,200),(500,201)),
        ((500,200),(100,201)),
        ((-300,200),(500,201)),
        ((900,200),(1300,201)),
        ((100,143),(500,144)),
        ((100,200),(101,600)),
        ((100,200),(500,200)),
    ] {
        for scale in [1,2] {
            let mut forward=None;
            for reverse in [false,true] {
                let (start,end)=if reverse { (b,a) } else { (a,b) };
                document.clear();
                let index=document.add(whiteboard::Kind::Pen,whiteboard::Point{
                    x:start.0-canvas.x,y:start.1-canvas.y,
                }).unwrap();
                let pen=document.get_mut(index).unwrap();
                pen.count=2;
                pen.points[1]=whiteboard::Point{x:end.0-start.0,y:end.1-start.1};
                let n=document.encode(&mut bytes).unwrap();
                std::fs::write(path("/data/line.mboard").unwrap(),&bytes[..n]).unwrap();
                board.key(0,b"\x0f",r);
                board.key(0,b"/data/line.mboard",r);
                board.key(0,b"\r",r);
                assert!(!board.modal());
                let mut pixels=vec![0;((r.x+r.w+40)*scale) as usize];
                let mut painted=Vec::new();
                for y in a.1.min(b.1)-1..=a.1.max(b.1)+1 {
                    pixels.fill(0);
                    board.draw(&mut Row{x:0,y,physical_y:y*scale,scale,large_font:&[],inter2:&[],pixels:&mut pixels},r,true);
                    let xs=pixels.iter().enumerate().filter_map(|(x,color)| (*color==ink).then_some(x)).collect::<Vec<_>>();
                    for x in &xs {
                        let logical_x=*x as i32/scale;
                        assert!((a.0.min(b.0)..=a.0.max(b.0)).contains(&logical_x)
                            && (a.1.min(b.1)..=a.1.max(b.1)).contains(&y),
                            "pen {start:?}->{end:?}, scale {scale}: colored ({logical_x},{y}) outside endpoint bbox");
                        assert!(canvas.contains(logical_x,y),"ink escaped canvas");
                    }
                    for endpoint in [start,end] {
                        if y==endpoint.1 && canvas.contains(endpoint.0,endpoint.1) {
                            assert_eq!(pixels[(endpoint.0*scale) as usize],ink,"missing endpoint {endpoint:?}");
                        }
                    }
                    painted.push(xs);
                }
                assert!(painted.iter().any(|xs| !xs.is_empty()),"empty pen raster");
                if let Some(expected)=&forward {
                    assert_eq!(&painted,expected,"reversing endpoints changed the raster");
                } else { forward=Some(painted); }
            }
        }
    }
}
#[test]
fn whiteboard_native_adapter_host_io_and_clipping() {
    let r=Rect{x:20,y:40,w:480,h:320};
    let mut board=whiteboard_view::Whiteboard::new().unwrap();
    assert_eq!(MAPPINGS.load(Ordering::SeqCst),1);
    let note=whiteboard_client::button(r,2);
    board.pointer(r,note.x+4,note.y+4,true,false);
    board.pointer(r,100,200,true,false);
    board.pointer(r,100,200,false,true);
    board.key(0,b"Local plan",r);
    board.key(0,b"\x1b",r);
    board.key(0,b"\x13",r);
    assert!(board.modal());
    board.key(0,b"\r",r);
    assert!(!board.modal());
    let saved=std::fs::read(path("/data/whiteboard.mboard").unwrap()).unwrap();
    let mut decoded=Box::<whiteboard::Board>::new_uninit();
    let mut decoded=unsafe { whiteboard::Board::init_at(decoded.as_mut_ptr()); decoded.assume_init() };
    decoded.load(&saved).unwrap();
    assert_eq!(decoded.items()[0].text.as_str(),"Local plan");
    drop(board);
    assert_eq!(MAPPINGS.load(Ordering::SeqCst),0);
    let mut board=whiteboard_view::Whiteboard::new().unwrap();
    board.key(0,b"\x0f",r);
    board.key(0,b"\r",r);
    assert!(!board.modal());
    // Select the restored object and append text.
    board.pointer(r,100,200,true,false);
    board.pointer(r,100,200,false,true);
    board.key(0,b"\r",r);
    board.key(0,b"!",r);
    board.key(0,b"\x1b",r);
    FAIL_WRITE.store(true,Ordering::SeqCst);
    board.key(0,b"\x13",r);
    assert!(board.modal());
    assert_eq!(std::fs::read(path("/data/whiteboard.mboard").unwrap()).unwrap(),saved);
    board.key(0,b"\r",r);
    assert!(!board.modal());
    let edited=std::fs::read(path("/data/whiteboard.mboard").unwrap()).unwrap();
    decoded.load(&edited).unwrap();
    assert_eq!(decoded.items()[0].text.as_str(),"Local plan!");
    assert!(std::fs::read_dir(std::env::var("WHITEBOARD_TEST_ROOT").unwrap()).unwrap()
        .all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".pending")));
    // A malformed/oversize file cannot replace the open board.
    std::fs::write(path("/data/bad.mboard").unwrap(),b"invalid").unwrap();
    board.key(0,b"\x0f",r);
    board.key(0,b"/data/bad.mboard",r);
    board.key(0,b"\r",r);
    assert!(board.modal());
    board.key(0,b"\x1b",r);
    std::fs::write(path("/data/bad.mboard").unwrap(),vec![0;whiteboard::FILE_BYTES+1]).unwrap();
    board.key(0,b"\x0f",r);
    board.key(0,b"/data/bad.mboard",r);
    board.key(0,b"\r",r);
    assert!(board.modal());
    board.key(0,b"\x1b",r);
    board.key(0,b"\x13",r);
    assert_eq!(std::fs::read(path("/data/whiteboard.mboard").unwrap()).unwrap(),edited);
    // Save-as cannot overwrite an unrelated file; external edits are detected.
    board.key(0,b"\x01",r);
    board.key(0,b"/data/bad.mboard",r);
    board.key(0,b"\r",r);
    assert!(board.modal());
    assert_eq!(std::fs::metadata(path("/data/bad.mboard").unwrap()).unwrap().len(),(whiteboard::FILE_BYTES+1) as u64);
    board.key(0,b"\x1b",r);
    std::fs::write(path("/data/whiteboard.mboard").unwrap(),b"external edit").unwrap();
    board.key(0,b"\x13",r);
    assert!(board.modal());
    assert_eq!(std::fs::read(path("/data/whiteboard.mboard").unwrap()).unwrap(),b"external edit");
    board.key(0,b"\x1b",r);
    std::fs::write(path("/data/whiteboard.mboard").unwrap(),&edited).unwrap();
    // Failure after commit retains the saved identity for a successful retry.
    FAIL_FLUSH.store(2,Ordering::SeqCst);
    board.key(0,b"\x13",r);
    assert!(board.modal());
    board.key(0,b"\r",r);
    assert!(!board.modal());
    assert!(board.close());
    // Populate every tool and zoom across the canvas edges before checking clips.
    for tool in 2..8 {
        let b=whiteboard_client::button(r,tool);
        board.pointer(r,b.x+4,b.y+4,true,false);
        board.pointer(r,100+tool as i32*20,220,true,false);
        board.pointer(r,-100,-100,false,true);
    }
    for _ in 0..4 { board.key(0x149,b"",r); }
    // Actual adapter clips; the glyph-box rasterizer is an explicit drawing stub.
    for (width,height) in [(320,220),(480,320),(980,600),(1280,728)] {
        let r=Rect{x:20,y:40,w:width,h:height};
        for scale in [1,2] {
            let mut pixels=vec![0;((r.w+80)*scale) as usize];
            for y in r.y+40..r.y+r.h {
                pixels.fill(0);
                board.draw(&mut Row{x:0,y,physical_y:y*scale,scale,large_font:&[],inter2:&[],pixels:&mut pixels},r,true);
                assert!(pixels[..((r.x+1)*scale) as usize].iter().all(|p| *p==0));
                assert!(pixels[((r.x+r.w-1)*scale) as usize..].iter().all(|p| *p==0));
            }
        }
    }
    assert!(!board.close());
    board.key(0,b"\x1b",r);
    assert!(!board.close());
    assert!(board.close());
    board.key(0,b"\x1b",r);
    board.key(0,b"\x0e",r);
    board.key(29,b"",r); // Modifier events must not cancel the discard confirmation.
    board.key(0,b"\x0e",r);
    assert!(board.close());
    board.key(0,b"\x01",r);
    board.key(0,b"/data/empty.mboard",r);
    board.key(0,b"\r",r);
    assert!(!board.modal());
    decoded.load(&std::fs::read(path("/data/empty.mboard").unwrap()).unwrap()).unwrap();
    assert!(decoded.items().is_empty());
    drop(board);
    assert_eq!(MAPPINGS.load(Ordering::SeqCst),0);
    assert!(FILES.lock().unwrap().iter().all(Option::is_none));
}
''' + arena_hook_checks())
        binary = work / "checks"
        subprocess.run(
            ["rustc", "--test", "--edition=2021", "--cfg", 'target_os="none"',
             "-Aexplicit_builtin_cfgs_in_flags", str(source), "-o", str(binary)],
            cwd=ROOT, check=True,
        )
        subprocess.run(
            [str(binary), "whiteboard", "--test-threads=1"],
            env={**os.environ, "WHITEBOARD_TEST_ROOT": str(work)}, check=True,
        )


if __name__ == "__main__":
    main()
