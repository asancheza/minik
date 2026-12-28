#![no_std]

extern crate alloc;

use alloc::{sync::Arc, vec::Vec};
use pdf_core::{Document, DocError, Limits, PdfSource};
use pdf_render::{DisplayList, FillRule, ImageSource, Item, Matrix, Paint, Path, RenderOptions};
use tiny_skia::{Mask, PathBuilder, Pixmap, Transform};

#[path = "../../../apps/src/image.rs"]
pub mod image;
#[cfg(target_os = "none")]
pub mod memory;

pub const FILE_BYTES: usize = 256 * 1024;
pub const VIEW: u32 = 256;

#[derive(Clone, Copy, Debug)]
pub struct ViewLayout {
    pub width: u32,
    pub height: u32,
    pub raster_width: u32,
    pub raster_height: u32,
    pub scale: f32,
}
impl ViewLayout {
    pub fn new(width: u32, height: u32) -> Result<Self, Error> {
        if width == 0 || height == 0 || width > 1280 || height > 800 {
            return Err(Error::Geometry);
        }
        let raster_width = width.min(VIEW).min((width * VIEW / height).max(1));
        let raster_height = (height * raster_width / width).min(VIEW).max(1);
        let painted_height = raster_height * width / raster_width;
        if painted_height > height { return Err(Error::Geometry); }
        Ok(Self { width, height: painted_height, raster_width, raster_height,
            scale: width as f32 / raster_width as f32 })
    }
    pub fn fit_width(self, page_width: u32) -> Result<f32, Error> {
        if page_width == 0 { return Err(Error::Geometry); }
        Ok((self.width as f32 / page_width as f32).clamp(0.05*self.scale,4.0))
    }
    pub fn viewport(self, zoom: f32, x: f32, y: f32) -> Viewport {
        Viewport { width: self.raster_width, height: self.raster_height,
            zoom: zoom/self.scale, scroll_x: x/self.scale, scroll_y: y/self.scale }
    }
}

/// Minik includes the executable name in its argument string.
pub fn path_argument(args: &str) -> Option<&str> {
    args.split_whitespace().skip(1).find(|arg| arg.starts_with('/'))
}

#[derive(Debug)]
pub enum Error {
    Pdf(DocError),
    Unsupported(&'static str),
    Budget,
    Page,
    Geometry,
    Image(image::Error),
}
impl From<DocError> for Error {
    fn from(error: DocError) -> Self { Self::Pdf(error) }
}
impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Pdf(e) => e.fmt(f),
            Self::Unsupported(feature) => write!(f, "Unsupported PDF: {feature}"),
            Self::Budget => f.write_str("PDF memory/work budget exceeded"),
            Self::Page => f.write_str("PDF page out of range"),
            Self::Geometry => f.write_str("Invalid PDF viewport/geometry"),
            Self::Image(e) => write!(f, "PDF image: {e}"),
        }
    }
}

/// One immutable document, no all-page raster or font cache.
pub struct Preview {
    document: Document,
    font: Arc<[u8]>,
    pages: u32,
}
pub struct Raster {
    pub rgba: Pixmap,
    pub page_width: u32,
    pub page_height: u32,
}
#[derive(Clone, Copy)]
pub struct Viewport {
    pub width: u32,
    pub height: u32,
    pub zoom: f32,
    pub scroll_x: f32,
    pub scroll_y: f32,
}
impl Viewport {
    fn transform(self) -> Result<Transform, Error> {
        if self.width == 0 || self.height == 0 || self.width > VIEW || self.height > VIEW
            || !self.zoom.is_finite() || !(0.05..=4.0).contains(&self.zoom)
            || !self.scroll_x.is_finite() || !self.scroll_y.is_finite()
            || !(0.0..=32768.0).contains(&self.scroll_x)
            || !(0.0..=32768.0).contains(&self.scroll_y) {
            return Err(Error::Geometry);
        }
        Ok(Transform::from_row(self.zoom, 0.0, 0.0, self.zoom,
            -self.scroll_x, -self.scroll_y))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RasterKey {
    page: u32,
    destination: (u32, u32),
    source: (u32, u32),
    zoom: u32,
    scroll: (u32, u32),
    fit: bool,
}
impl RasterKey {
    pub fn new(page: u32, layout: ViewLayout, viewport: Viewport, fit: bool) -> Self {
        Self { page, destination: (layout.width, layout.height),
            source: (viewport.width, viewport.height), zoom: viewport.zoom.to_bits(),
            scroll: (viewport.scroll_x.to_bits(), viewport.scroll_y.to_bits()), fit }
    }
}

/// Tracks only the identity of pixels already committed to the host surface.
#[derive(Default)]
pub struct RasterCache {
    key: Option<RasterKey>,
    visible: bool,
}
impl RasterCache {
    pub fn begin(&mut self, key: RasterKey) -> bool {
        if self.key == Some(key) { return false; }
        self.key = Some(key);
        self.visible = false;
        true
    }
    pub fn complete(&mut self, key: RasterKey, visible: bool) {
        self.key = Some(key);
        self.visible = visible;
    }
    pub fn invalidate(&mut self) {
        *self = Self::default();
    }
    pub fn visible(&self) -> bool { self.visible }
}

fn limits() -> Limits {
    Limits {
        max_file_bytes: FILE_BYTES as u64,
        max_objects: 2048,
        max_prev_chain: 4,
        max_depth: 16,
        max_ref_chain: 16,
        max_tokens_per_object: 8192,
        max_object_bytes: FILE_BYTES as u64,
        max_decoded_bytes: 256 * 1024,
        max_total_decoded_bytes: 1024 * 1024,
        max_total_decode_work_bytes: 4 * 1024 * 1024,
        max_pages: 128,
        max_page_tree_depth: 16,
        max_objstm_members: 2048,
        max_objstm_cache_bytes: 128 * 1024,
        max_content_ops: 8192,
        max_image_items: 16,
        max_image_cache_bytes: 0,
        max_kdf_memory_bytes: 0,
        max_signature_fields: 0,
        max_signature_work_bytes: 0,
    }
}

impl Preview {
    pub fn open(bytes: Arc<[u8]>, font: Arc<[u8]>) -> Result<Self, Error> {
        if bytes.len() > FILE_BYTES || font.len() > 64 * 1024 { return Err(Error::Budget); }
        let source = PdfSource::new(bytes).map_err(DocError::from)?;
        let document = Document::open(source, limits())?;
        if document.encrypted() { return Err(Error::Unsupported("encrypted document")); }
        if !document.warnings().is_empty() { return Err(Error::Unsupported("document warning")); }
        let mut resolver = document.resolver();
        let mut pages = 0;
        {
            let walk = pdf_core::pages::PageWalk::new(&mut resolver)?;
            for page in walk { page?; pages += 1; }
        }
        if pages == 0 { return Err(Error::Page); }
        reject_warnings(&mut resolver)?;
        Ok(Self { document, font, pages })
    }
    pub fn pages(&self) -> u32 { self.pages }

    pub fn render(&self, index: u32, viewport: Viewport) -> Result<Raster, Error> {
        let transform = viewport.transform()?;
        if index >= self.pages { return Err(Error::Page); }
        let mut resolver = self.document.resolver();
        let page = {
            let mut walk = pdf_core::pages::PageWalk::new(&mut resolver)?;
            walk.nth(index as usize).ok_or(Error::Page)??
        };
        let options = RenderOptions { scale: 1.0, fallback_font: Some(self.font.clone()),
            fallback_fonts: Default::default() };
        let display = pdf_render::display::display_list_for_viewport(
            &mut resolver, &page, &options, (viewport.width, viewport.height))?;
        reject_warnings(&mut resolver)?;
        if display.missing_fonts != 0 { return Err(Error::Unsupported("missing glyph/font")); }
        if display.width == 0 || display.height == 0 || display.width > 16384
            || display.height > 16384 || display.items.len() > 2048 {
            return Err(Error::Budget);
        }
        let pixels = zeroed((viewport.width * viewport.height * 4) as usize)?;
        let size = tiny_skia::IntSize::from_wh(viewport.width, viewport.height).ok_or(Error::Geometry)?;
        let mut pixmap = Pixmap::from_vec(pixels,size).ok_or(Error::Budget)?;
        pixmap.fill(tiny_skia::Color::WHITE);
        render_list(&display, &mut resolver, &mut pixmap, transform)?;
        reject_warnings(&mut resolver)?;
        Ok(Raster { rgba: pixmap, page_width: display.width, page_height: display.height })
    }
}

fn reject_warnings(resolver: &mut pdf_core::Resolver<'_>) -> Result<(), Error> {
    if let Some(warning) = resolver.take_warnings().first() {
        return Err(Error::Unsupported(warning.what));
    }
    Ok(())
}
fn path(source: &Path) -> Result<Option<tiny_skia::Path>, Error> {
    use pdf_render::PathEl;
    if source.els.len() > 8192 { return Err(Error::Budget); }
    let mut builder = PathBuilder::new();
    let check = |v: f32| -> Result<(), Error> {
        if !v.is_finite() || v.abs() > 1048576.0 { Err(Error::Geometry) } else { Ok(()) }
    };
    for el in &source.els {
        match *el {
            PathEl::MoveTo(x,y) => { check(x)?;check(y)?;builder.move_to(x,y); }
            PathEl::LineTo(x,y) => { check(x)?;check(y)?;builder.line_to(x,y); }
            PathEl::CubicTo(a,b,c,d,x,y) => {
                for v in [a,b,c,d,x,y] { check(v)?; }
                builder.cubic_to(a,b,c,d,x,y);
            }
            PathEl::Close => builder.close(),
        }
    }
    if source.els.is_empty() { return Ok(None); }
    Ok(Some(builder.finish().ok_or(Error::Geometry)?))
}
fn paint(source: &Paint) -> Result<tiny_skia::Paint<'static>, Error> {
    let Paint::Solid(color) = source else { return Err(Error::Unsupported("shading/gradient")); };
    let color = tiny_skia::Color::from_rgba(color.r,color.g,color.b,color.a)
        .ok_or(Error::Geometry)?;
    let mut paint = tiny_skia::Paint::default();
    paint.set_color(color);
    Ok(paint)
}
fn rule(source: FillRule) -> tiny_skia::FillRule {
    match source { FillRule::NonZero => tiny_skia::FillRule::Winding,
        FillRule::EvenOdd => tiny_skia::FillRule::EvenOdd }
}
fn stroke(source: &pdf_render::Stroke, dash: Option<&pdf_render::Dash>) -> Result<tiny_skia::Stroke, Error> {
    let mut stroke = tiny_skia::Stroke::default();
    if !source.width.is_finite() || source.width < 0.0 || source.width > 4096.0
        || !source.miter.is_finite() || source.miter <= 0.0 {
        return Err(Error::Geometry);
    }
    stroke.width = source.width;
    stroke.miter_limit = source.miter;
    stroke.line_cap = match source.cap { 0 => tiny_skia::LineCap::Butt,
        1 => tiny_skia::LineCap::Round, 2 => tiny_skia::LineCap::Square, _ => return Err(Error::Geometry) };
    stroke.line_join = match source.join { 0 => tiny_skia::LineJoin::Miter,
        1 => tiny_skia::LineJoin::Round, 2 => tiny_skia::LineJoin::Bevel, _ => return Err(Error::Geometry) };
    if let Some(dash) = dash {
        if dash.array.len() > 32 { return Err(Error::Budget); }
        stroke.dash = Some(tiny_skia::StrokeDash::new(dash.array.clone(),dash.phase)
            .ok_or(Error::Geometry)?);
    }
    Ok(stroke)
}
fn render_list(
    display: &DisplayList, resolver: &mut pdf_core::Resolver<'_>,
    target: &mut Pixmap, transform: Transform,
) -> Result<(), Error> {
    let mut clips: Vec<Mask> = Vec::new();
    for item in &display.items {
        match item {
            Item::SetBlendMode(pdf_render::display::BlendMode::Normal) => (),
            Item::SetBlendMode(_) => return Err(Error::Unsupported("blend mode")),
            Item::PushClip { path: source, rule: fill_rule } => {
                if clips.len() == 4 { return Err(Error::Budget); }
                let size = tiny_skia::IntSize::from_wh(target.width(),target.height()).ok_or(Error::Geometry)?;
                let mut bytes = zeroed((target.width()*target.height()) as usize)?;
                if let Some(mask) = clips.last() { bytes.copy_from_slice(mask.data()); }
                let mut mask = Mask::from_vec(bytes,size).ok_or(Error::Budget)?;
                let source = path(source)?;
                if let Some(source) = source {
                    if clips.is_empty() { mask.fill_path(&source,rule(*fill_rule),true,transform); }
                    else { mask.intersect_path(&source,rule(*fill_rule),true,transform); }
                } else { mask.data_mut().fill(0); }
                clips.try_reserve(1).map_err(|_| Error::Budget)?;
                clips.push(mask);
            }
            Item::PopClip => { clips.pop().ok_or(Error::Geometry)?; }
            Item::Fill { path: source, rule: fill_rule, paint: color } => {
                let color = paint(color)?;
                if let Some(source) = path(source)? {
                    target.fill_path(&source,&color,rule(*fill_rule),transform,clips.last());
                }
            }
            Item::Stroke { path: source, stroke: line, dash, paint: color } => {
                let color = paint(color)?;
                let line = stroke(line,dash.as_ref())?;
                if let Some(source) = path(source)? {
                    target.stroke_path(&source,&color,&line,transform,clips.last());
                }
            }
            Item::Glyphs { glyphs, paint: color, stroke: line } => {
                let color = paint(color)?;
                let line = line.as_ref().map(|line| stroke(line,None)).transpose()?;
                for glyph in glyphs {
                    if let Some(source) = path(&glyph.path)? {
                        target.fill_path(&source,&color,tiny_skia::FillRule::Winding,transform,clips.last());
                        if let Some(line) = &line { target.stroke_path(&source,&color,line,transform,clips.last()); }
                    }
                }
            }
            Item::Image { image, transform: matrix, alpha } => {
                draw_image(image,*matrix,*alpha,resolver,target,transform,clips.last())?;
            }
        }
    }
    if !clips.is_empty() { return Err(Error::Geometry); }
    Ok(())
}
fn draw_image(
    source: &ImageSource, matrix: Matrix, alpha: f32, resolver: &mut pdf_core::Resolver<'_>,
    target: &mut Pixmap, view: Transform, mask: Option<&Mask>,
) -> Result<(), Error> {
    let (width,height,mut rgba) = match source {
        ImageSource::Inline { width,height,rgba } => (*width,*height,rgba.clone()),
        ImageSource::Object(id) => {
            let image = pdf_text::images::load_image(resolver,*id,64*1024)?;
            if image.has_soft_mask || image.image_mask {
                return Err(Error::Unsupported("image mask"));
            }
            let rgba = match image.data {
                pdf_text::images::ImageData::Pixels { rgba } => rgba,
                pdf_text::images::ImageData::Unsupported(what) => return Err(Error::Unsupported(what)),
                pdf_text::images::ImageData::Jpeg(bytes) => {
                    if !matches!(image.color_space,pdf_text::images::ColorSpace::Rgb
                        |pdf_text::images::ColorSpace::Gray) {
                        return Err(Error::Unsupported("JPEG color space"));
                    }
                    let size = image::Size { width:image.width, height:image.height };
                    let mut rgba = zeroed(size.pixels().map_err(Error::Image)?*4)?;
                    let mut capacity=64*1024;
                    loop {
                        let mut scratch=zeroed(capacity)?;
                        rgba.fill(0);
                        match image::decode(&bytes,&mut scratch,&mut rgba,size) {
                            Ok(decoded)=>{
                                if decoded.natural!=size||decoded.raster!=size {
                                    return Err(Error::Geometry);
                                }
                                break;
                            }
                            Err(image::Error::Capacity) if capacity<512*1024=>capacity*=2,
                            Err(error)=>return Err(Error::Image(error)),
                        }
                    }
                    rgba
                }
            };
            (image.width,image.height,rgba)
        }
    };
    let bytes = width.checked_mul(height).and_then(|n| n.checked_mul(4)).ok_or(Error::Budget)?;
    if width == 0 || height == 0 || bytes > 256*1024 || rgba.len() != bytes as usize {
        return Err(Error::Budget);
    }
    for pixel in rgba.chunks_exact_mut(4) {
        let a = u16::from(pixel[3]);
        for channel in &mut pixel[..3] { *channel = ((u16::from(*channel)*a+127)/255) as u8; }
    }
    let size = tiny_skia::IntSize::from_wh(width,height).ok_or(Error::Geometry)?;
    let image = Pixmap::from_vec(rgba,size).ok_or(Error::Geometry)?;
    let [a,b,c,d,e,f] = matrix.0;
    let image_transform = Transform::from_row(a/width as f32,b/width as f32,
        -c/height as f32,-d/height as f32,c+e,d+f).post_concat(view);
    if image_transform.invert().is_none() || !alpha.is_finite() || !(0.0..=1.0).contains(&alpha) {
        return Err(Error::Geometry);
    }
    let mut image_paint = tiny_skia::PixmapPaint::default();
    image_paint.opacity = alpha;
    image_paint.quality = tiny_skia::FilterQuality::Bilinear;
    target.draw_pixmap(0,0,image.as_ref(),&image_paint,image_transform,mask);
    Ok(())
}
pub fn zeroed(bytes: usize) -> Result<Vec<u8>, Error> {
    let mut data = Vec::new();
    data.try_reserve_exact(bytes).map_err(|_| Error::Budget)?;
    data.resize(bytes,0);
    Ok(data)
}

// Native I/O stays in the binary; host tests exercise the same action controller.
#[cfg(test)]
struct State {
    editing: bool,
    document: Option<Preview>,
    page: u32,
    zoom: f32,
    fit: bool,
    x: f32,
    y: f32,
    message: alloc::string::String,
    raster: RasterCache,
}
#[cfg(test)]
mod control;

#[cfg(test)]
mod tests {
    use super::*;
    const PDF: &[u8] = include_bytes!("../fixtures/multipage.pdf");
    const FONT: &[u8] = include_bytes!("../assets/latin.ttf");
    fn document() -> Preview {
        Preview::open(Arc::from(PDF),Arc::from(FONT)).unwrap()
    }
    fn viewport() -> Viewport {
        Viewport { width:256,height:256,zoom:1.0,scroll_x:0.0,scroll_y:0.0 }
    }
    fn pixel(raster:&Raster,x:u32,y:u32)->[u8;4] {
        let start=((y*256+x)*4) as usize;
        raster.rgba.data()[start..start+4].try_into().unwrap()
    }
    #[test]
    fn real_multipage_flate_text_vectors_and_jpeg() {
        let doc=document();
        assert_eq!(doc.pages(),2);
        let first=doc.render(0,viewport()).unwrap();
        assert_eq!((first.page_width,first.page_height),(256,256));
        assert_eq!(pixel(&first,32,50),[255,0,0,255]);
        assert_eq!(pixel(&first,160,50),[255,255,255,255]);
        assert_eq!(pixel(&first,32,96),[0,0,0,255]);
        // The first M's bounds exclude the separate black vector at y=96.
        let glyph_pixels=(120..140).flat_map(|y|(16..32).map(move|x|(x,y)))
            .filter(|&(x,y)|{
                let color=pixel(&first,x,y);
                color[0]<80&&color[1]<80&&color[2]<80
            }).count();
        assert!(glyph_pixels>20,"the positioned M must contain actual glyph outlines");
        let second=doc.render(1,viewport()).unwrap();
        assert_eq!(pixel(&second,160,50),[0,191,0,255]);
        let red=pixel(&second,24,200);
        let green=pixel(&second,64,200);
        let blue=pixel(&second,24,230);
        assert!(red[0]>200&&red[1]<50&&red[2]<50,"JPEG top-left: {red:?}");
        assert!(green[1]>180&&green[0]<50&&green[2]<50,"JPEG top-right: {green:?}");
        assert!(blue[2]>200&&blue[0]<50&&blue[1]<50,"JPEG bottom-left: {blue:?}");
    }
    #[test]
    fn fit_width_fills_available_width_with_bounded_proportional_raster() {
        for (width,height) in [(464,352),(944,640),(256,256),(300,720)] {
            let layout=ViewLayout::new(width,height).unwrap();
            assert_eq!(layout.width,width);
            assert!(layout.height<=height && height-layout.height<=8);
            assert!(layout.raster_width<=256 && layout.raster_height<=256);
            assert!(layout.raster_width*layout.raster_height*4<=256*1024);
            let zoom=layout.fit_width(612).unwrap();
            let view=layout.viewport(zoom,0.0,64.0);
            assert!((612.0*view.zoom-layout.raster_width as f32).abs()<0.001);
            assert!((view.scroll_y*layout.scale-64.0).abs()<0.001);
            assert!(view.transform().is_ok());
        }
        assert!(ViewLayout::new(0,320).is_err());
        assert!(ViewLayout::new(1281,320).is_err());
    }
    #[test]
    fn chrome_credits_reuse_one_upload_after_two_fit_renders() {
        let doc=document();
        let layout=ViewLayout::new(464,352).unwrap();
        let mut cache=RasterCache::default();
        let mut uploaded=0;
        let mut render_calls=0;
        let mut zoom=1.0;
        for _ in 0..64 {
            let view=layout.viewport(zoom,0.0,0.0);
            let key=RasterKey::new(0,layout,view,true);
            if cache.begin(key) {
                let measured=doc.render(0,view).unwrap();
                render_calls+=1;
                zoom=layout.fit_width(measured.page_width).unwrap();
                drop(measured);
                let view=layout.viewport(zoom,0.0,0.0);
                let raster=doc.render(0,view).unwrap();
                render_calls+=1;
                uploaded+=raster.rgba.width()*raster.rgba.height()*2;
                cache.complete(RasterKey::new(0,layout,view,true),true);
            }
            assert_eq!(render_calls,2);
            assert!(cache.visible());
        }
        assert_eq!(uploaded,layout.raster_width*layout.raster_height*2);
        // A newly opened file must refresh even if its geometry is identical.
        cache.invalidate();
        let key=RasterKey::new(0,layout,layout.viewport(zoom,0.0,0.0),true);
        assert!(cache.begin(key));
        assert!(!cache.visible());
    }
    #[test]
    fn open_editor_preserves_failed_page_diagnostic_without_retrying() {
        let doc=Preview::open(Arc::from(&include_bytes!("../fixtures/unsupported.pdf")[..]),
            Arc::from(FONT)).unwrap();
        let error=doc.render(0,viewport()).err().expect("unsupported page must fail");
        let message=alloc::format!("{error}");
        assert!(message.contains("render_operator_unsupported"));
        let layout=ViewLayout::new(256,256).unwrap();
        let key=RasterKey::new(0,layout,viewport(),true);
        let mut state=State { editing:false,document:Some(doc),page:0,zoom:1.0,
            fit:true,x:0.0,y:0.0,message:message.clone(),raster:RasterCache::default() };
        assert!(state.raster.begin(key));
        state.raster.complete(key,false);
        state.action(0);
        assert!(state.editing);
        assert_eq!(state.message,message);
        for _ in 0..64 {
            assert!(!state.raster.begin(key));
            assert!(!state.raster.visible());
            assert_eq!(state.message,message);
        }
        state.action(5);
        assert!(state.message.is_empty());
        assert!(state.raster.begin(key),"an explicit retry must invalidate the failed key");
    }
    #[test]
    fn raster_identity_refreshes_page_zoom_scroll_fit_and_geometry() {
        let layout=ViewLayout::new(464,352).unwrap();
        let view=layout.viewport(1.0,0.0,0.0);
        let key=RasterKey::new(0,layout,view,false);
        let mut zoom=view;zoom.zoom*=1.25;
        let mut x=view;x.scroll_x=16.0;
        let mut y=view;y.scroll_y=32.0;
        for changed in [
            RasterKey::new(1,layout,view,false),
            RasterKey::new(0,layout,zoom,false),
            RasterKey::new(0,layout,x,false),
            RasterKey::new(0,layout,y,false),
            RasterKey::new(0,layout,view,true),
            RasterKey::new(0,ViewLayout::new(465,352).unwrap(),view,false),
            RasterKey::new(0,ViewLayout::new(464,400).unwrap(),view,false),
        ] {
            let mut cache=RasterCache::default();
            assert!(cache.begin(key));
            cache.complete(key,true);
            assert!(cache.begin(changed));
            assert!(!cache.visible(),"old pixels cannot be presented for a new view");
            cache.complete(changed,true);
            assert!(!cache.begin(changed));
        }
    }
    #[test]
    fn failed_page_clears_surface_without_repeating_work_on_chrome() {
        let doc=document();
        let layout=ViewLayout::new(256,256).unwrap();
        let view=viewport();
        let good=RasterKey::new(0,layout,view,false);
        let bad=RasterKey::new(2,layout,view,false);
        let mut cache=RasterCache::default();
        assert!(cache.begin(good));
        doc.render(0,view).unwrap();
        cache.complete(good,true);
        assert!(cache.begin(bad));
        assert!(!cache.visible());
        assert!(matches!(doc.render(2,view),Err(Error::Page)));
        cache.complete(bad,false);
        assert!(!cache.begin(bad));
        assert!(!cache.visible());
        assert!(cache.begin(good));
        doc.render(0,view).unwrap();
        cache.complete(good,true);
        assert!(cache.visible());
    }
    #[test]
    fn letter_page_uses_viewport_budget_not_full_page_bitmap() {
        let mut bytes=PDF.to_vec();
        for at in 0..bytes.len()-6 {
            if &bytes[at..at+7]==b"256 256" {
                bytes[at..at+7].copy_from_slice(b"612 792");
            }
        }
        let doc=Preview::open(Arc::from(bytes),Arc::from(FONT)).unwrap();
        let mut view=viewport();
        view.zoom=0.3;
        let fit=doc.render(0,view).unwrap();
        assert_eq!((fit.page_width,fit.page_height),(612,792));
        assert_eq!(fit.rgba.data().len(),256*256*4);
        assert_eq!(pixel(&fit,10,180),[255,0,0,255]);
        view.zoom=1.0;view.scroll_y=536.0;
        assert_eq!(pixel(&doc.render(0,view).unwrap(),32,50),[255,0,0,255]);
        view.width=257;
        assert!(matches!(doc.render(0,view),Err(Error::Geometry)));
        let mut resolver=doc.document.resolver();
        let page=pdf_core::pages::PageWalk::new(&mut resolver).unwrap().next().unwrap().unwrap();
        let options=RenderOptions{scale:1.0,fallback_font:Some(Arc::from(FONT)),
            fallback_fonts:Default::default()};
        assert!(pdf_render::display_list(&mut resolver,&page,&options).is_err());
    }
    #[test]
    fn zoom_scroll_fit_and_page_bounds_change_real_pixels() {
        let doc=document();
        let mut view=viewport();
        view.zoom=2.0;
        view.scroll_x=32.0;view.scroll_y=32.0;
        let zoom=doc.render(0,view).unwrap();
        assert_eq!(pixel(&zoom,32,60),[255,0,0,255]);
        view=viewport();view.zoom=0.5;
        let fit=doc.render(0,view).unwrap();
        assert_eq!(pixel(&fit,16,25),[255,0,0,255]);
        assert_eq!(pixel(&fit,160,50),[255,255,255,255]);
        assert!(matches!(doc.render(2,viewport()),Err(Error::Page)));
        view.zoom=f32::NAN;
        assert!(matches!(doc.render(0,view),Err(Error::Geometry)));
    }
    #[test]
    fn refuse_truncated_bad_offsets_unsupported_and_budgets() {
        assert!(Preview::open(Arc::from(&PDF[..PDF.len()/2]),Arc::from(FONT)).is_err());
        let mut corrupt=PDF.to_vec();
        let at=corrupt.windows(10).rposition(|s|s==b"startxref\n").unwrap()+10;
        corrupt[at..at+4].copy_from_slice(b"9999");
        assert!(Preview::open(Arc::from(corrupt),Arc::from(FONT)).is_err());
        let unsupported=Preview::open(Arc::from(include_bytes!("../fixtures/unsupported.pdf").as_slice()),Arc::from(FONT)).unwrap();
        assert!(matches!(unsupported.render(0,viewport()),Err(Error::Unsupported(_))));
        assert!(matches!(Preview::open(Arc::from(zeroed(FILE_BYTES+1).unwrap()),Arc::from(FONT)),Err(Error::Budget)));
    }
    #[test]
    fn native_argv_never_opens_the_executable_as_a_pdf() {
        assert_eq!(path_argument("/data/preview"),None);
        assert_eq!(path_argument("/data/preview --desktop-profile"),None);
        assert_eq!(path_argument("/data/preview --proof /data/input.pdf"),Some("/data/input.pdf"));
    }
    #[test]
    fn encryption_marker_font_features_and_decode_bombs_are_explicit_errors() {
        assert!(matches!(Preview::open(
            Arc::from(include_bytes!("../fixtures/encrypted.pdf").as_slice()),Arc::from(FONT)),
            Err(Error::Pdf(DocError::Encrypted))));
        let at=PDF.windows(13).rposition(|bytes|bytes==b" /Root 1 0 R ").unwrap();
        let mut encrypted=PDF.to_vec();
        let marker=b" /Encrypt << /Filter /Standard /V 1 >> ";
        encrypted.splice(at..at,marker.iter().copied());
        assert!(matches!(Preview::open(Arc::from(encrypted),Arc::from(FONT)),
            Err(Error::Pdf(DocError::Encrypted))));
        let mut font=PDF.to_vec();
        let at=font.windows(10).position(|bytes|bytes==b"/FontFile2").unwrap();
        font[at+9]=b'3';
        let font=Preview::open(Arc::from(font),Arc::from(FONT)).unwrap();
        let result=font.render(0,viewport());
        assert!(matches!(result,Err(Error::Pdf(DocError::Unsupported{..}|DocError::Malformed{..})
            |Error::Unsupported(_))),"{:?}",result.as_ref().err());
        let bomb=Preview::open(Arc::from(include_bytes!("../fixtures/decode-budget.pdf").as_slice()),
            Arc::from(FONT)).unwrap();
        assert!(matches!(bomb.render(0,viewport()),Err(Error::Pdf(DocError::Filter(_)|DocError::Refused(_)))));
    }
    #[test]
    fn owned_decoders_preserve_lzw_and_reject_bad_flate_checksum() {
        use pdf_core::filter::{FilterKind,FilterStep};
        let mut packed=Vec::new();
        let mut buffer=0u64;
        for code in [256u16,65,66,257] { buffer=(buffer<<9)|u64::from(code); }
        buffer<<=4;
        for shift in [32,24,16,8,0] { packed.push((buffer>>shift) as u8); }
        let decoded=pdf_core::filter::decode(&packed,
            &[FilterStep{kind:FilterKind::Lzw,params:Default::default()}],128).unwrap();
        assert_eq!(decoded.bytes,b"AB");
        assert!(!decoded.truncated);
        let mut corrupt=PDF.to_vec();
        let end=corrupt.windows(10).position(|bytes|bytes==b"\nendstream").unwrap();
        corrupt[end-1]^=1; // Font stream's zlib Adler32; xref offsets stay genuine.
        let doc=Preview::open(Arc::from(corrupt),Arc::from(FONT)).unwrap();
        assert!(doc.render(0,viewport()).is_err());
    }
}
