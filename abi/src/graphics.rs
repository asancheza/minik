//! Bounded native compositor. All coordinates are physical, top-left pixels.
pub const GPU_INFO: u64 = 259;
pub const GPU_OPEN: u64 = 260;
pub const GPU_CREATE: u64 = 261;
pub const GPU_UPLOAD: u64 = 262;
pub const GPU_PRESENT: u64 = 263;
pub const GPU_DESTROY: u64 = 264;
pub const GPU_CLOSE: u64 = 265;
pub const GPU_READBACK: u64 = 266;
pub const GPU_UPLOAD_BLOCK: u64 = 315;
pub const GPU_VIRTUAL_2D: u64 = 1;
pub const GPU_VIRGL: u64 = 2;
pub const GPU_MAX_TEXTURES: usize = 8;
pub const GPU_MAX_LAYERS: usize = 16;
pub const GPU_MAX_UPLOAD: usize = 960;
pub const GPU_MAX_READBACK: usize = 256;
pub const GPU_MAX_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct GpuMode {
    /// Desired 3D scanout, independent of the unchanged Limine CPU framebuffer.
    pub width: u64,
    pub height: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct GpuInfo {
    /// Protocol capabilities, NOT proof of physical host acceleration.
    pub capabilities: u64,
    pub max_dimension: u64,
    pub max_textures: u64,
    pub max_layers: u64,
    /// Includes the compositor output, not user-owned RAM pages.
    pub max_bytes: u64,
    pub max_upload: u64,
    pub error: i64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct GpuTexture {
    pub width: u64,
    pub height: u64,
    /// Zero on create; filled with a lease-local, non-recycled handle.
    pub handle: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct GpuUpload {
    pub handle: u64,
    pub x: u64,
    pub y: u64,
    pub count: u64,
    /// Pointer to count u32 pixels, 0xAARRGGBB with straight alpha.
    pub pixels: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct GpuUploadBlock {
    pub handle: u64,
    pub x: u64,
    pub y: u64,
    pub width: u64,
    pub height: u64,
    /// Source row pitch in straight-alpha 0xAARRGGBB pixels.
    pub stride: u64,
    pub pixels: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct GpuLayer {
    pub handle: u64,
    pub source_x: u64,
    pub source_y: u64,
    pub source_width: u64,
    pub source_height: u64,
    pub x: u64,
    pub y: u64,
    pub width: u64,
    pub height: u64,
    /// 0: opaque copy; 1: source-alpha blending. Other values are invalid.
    pub alpha: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct GpuFrame {
    pub layers: u64,
    pub count: u64,
    /// Opaque 0x00RRGGBB background.
    pub clear: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct GpuReadback {
    pub x: u64,
    pub y: u64,
    pub count: u64,
    /// Writable count u32 pixels, read from the actual composed host resource.
    pub pixels: u64,
}
