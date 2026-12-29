use super::{os, Rect, Row};
use minik_apps::voice_memos::{self, native::Client, Paint};

pub struct VoiceMemos(&'static mut Client);
impl VoiceMemos {
    pub fn new() -> os::Result<Self> {
        let address = os::memory::reserve(
            core::mem::size_of::<Client>().div_ceil(os::PAGE_SIZE),
            os::VM_READ | os::VM_WRITE,
        )?;
        unsafe {
            let p = address as *mut Client;
            Client::init_at(p);
            Ok(Self(&mut *p))
        }
    }
    pub fn modal(&self) -> bool {
        self.0.model.modal()
    }
    pub fn close(&mut self) -> bool {
        self.0.close()
    }
    pub fn key(&mut self, code: u16, bytes: &[u8], r: Rect) {
        self.0.key(code, bytes, r);
    }
    pub fn click(&mut self, x: i32, y: i32, r: Rect) {
        self.0.click(r, x, y);
    }
    pub fn service(&mut self, now: u64) {
        self.0.service(now);
    }
    pub fn take_dirty(&mut self) -> bool {
        self.0.take_dirty()
    }
    pub fn draw(&self, row: &mut Row<'_>, r: Rect) {
        struct Raster<'a, 'b>(&'a mut Row<'b>);
        impl Paint for Raster<'_, '_> {
            fn fill(&mut self, r: Rect, color: u32) {
                self.0.rect(r, color);
            }
            fn rounded(&mut self, r: Rect, radius: i32, color: u32) {
                self.0.rounded(r, radius, color, 255);
            }
            fn text(&mut self, x: i32, y: i32, text: &str, color: u32) {
                self.0.text(x, y, text, color);
            }
        }
        voice_memos::draw(&mut Raster(row), &self.0.model, r);
    }
}
impl Drop for VoiceMemos {
    fn drop(&mut self) {
        let address = self.0 as *mut Client;
        unsafe {
            core::ptr::drop_in_place(address);
        }
        if let Err(e) = os::memory::unmap(
            address as u64,
            core::mem::size_of::<Client>().div_ceil(os::PAGE_SIZE),
        ) {
            os::eprintln!("voice-memos: unmap {}", e);
        }
    }
}
