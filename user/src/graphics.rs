//! Safe bounded VirGL compositor; keep the Display lease alive until drop.
use crate::{display::Display, raw_syscall, result, Result, *};

pub fn info() -> Result<GpuInfo> {
    let mut info = GpuInfo::default();
    result(unsafe { raw_syscall(GPU_INFO, &mut info as *mut _ as u64, 0, 0, 0) })?;
    Ok(info)
}

pub struct Compositor<'a> {
    _display: &'a Display,
    active: bool,
    width: u64,
    height: u64,
}

impl<'a> Compositor<'a> {
    pub fn open(display: &'a Display) -> Result<Self> {
        Self::open_at(display, display.info.width, display.info.height)
    }

    pub fn open_at(display: &'a Display, width: u64, height: u64) -> Result<Self> {
        let mode = GpuMode { width, height };
        result(unsafe { raw_syscall(GPU_OPEN, &mode as *const _ as u64, 0, 0, 0) })?;
        Ok(Self {
            _display: display,
            active: true,
            width,
            height,
        })
    }

    pub fn create(&self, width: u64, height: u64) -> Result<GpuTexture> {
        let mut texture = GpuTexture {
            width,
            height,
            handle: 0,
        };
        result(unsafe { raw_syscall(GPU_CREATE, &mut texture as *mut _ as u64, 0, 0, 0) })?;
        Ok(texture)
    }

    pub fn upload(&self, handle: u64, x: u64, y: u64, pixels: &[u32]) -> Result<()> {
        if pixels.is_empty() || pixels.len() > GPU_MAX_UPLOAD {
            return Err(INVALID);
        }
        let request = GpuUpload {
            handle,
            x,
            y,
            count: pixels.len() as u64,
            pixels: pixels.as_ptr() as u64,
        };
        result(unsafe { raw_syscall(GPU_UPLOAD, &request as *const _ as u64, 0, 0, 0) }).map(|_| ())
    }

    pub fn present(&self, clear: u32, layers: &[GpuLayer]) -> Result<()> {
        if layers.len() > GPU_MAX_LAYERS || clear > 0xff_ffff {
            return Err(INVALID);
        }

        let request = GpuFrame {
            layers: layers.as_ptr() as u64,
            count: layers.len() as u64,
            clear: u64::from(clear),
        };
        result(unsafe { raw_syscall(GPU_PRESENT, &request as *const _ as u64, 0, 0, 0) })
            .map(|_| ())
    }

    pub fn upload_block(
        &self, handle: u64, x: u64, y: u64, width: u64, height: u64, stride: u64, pixels: &[u32],
    ) -> Result<()> {
        let length = pixel_block_len(width, height, stride).ok_or(INVALID)?;
        if pixels.len() < length {
            return Err(INVALID);
        }
        let request = GpuUploadBlock {
            handle, x, y, width, height, stride, pixels: pixels.as_ptr() as u64,
        };
        result(unsafe { raw_syscall(GPU_UPLOAD_BLOCK, &request as *const _ as u64, 0, 0, 0) }).map(|_| ())
    }

    pub fn destroy(&self, handle: u64) -> Result<()> {
        result(unsafe { raw_syscall(GPU_DESTROY, handle, 0, 0, 0) }).map(|_| ())
    }

    pub fn readback(&self, x: u64, y: u64, pixels: &mut [u32]) -> Result<()> {
        if pixels.is_empty() || pixels.len() > GPU_MAX_READBACK {
            return Err(INVALID);
        }
        let request = GpuReadback {
            x,
            y,
            count: pixels.len() as u64,
            pixels: pixels.as_mut_ptr() as u64,
        };
        result(unsafe { raw_syscall(GPU_READBACK, &request as *const _ as u64, 0, 0, 0) })
            .map(|_| ())
    }

    pub fn dimensions(&self) -> (u64, u64) {
        (self.width, self.height)
    }

    pub fn close(mut self) -> Result<()> {
        self.active = false;
        result(unsafe { raw_syscall(GPU_CLOSE, 0, 0, 0, 0) }).map(|_| ())
    }
}

impl Drop for Compositor<'_> {
    fn drop(&mut self) {
        if !self.active {
            return;
        }
        let code = unsafe { raw_syscall(GPU_CLOSE, 0, 0, 0, 0) };
        if code < 0 {
            crate::eprintln!("gpu: release error {code}");
        }
    }
}
