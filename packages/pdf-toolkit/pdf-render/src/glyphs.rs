//! Minik outline adapter: bounded static TrueType, no hinting or font VM.
//! Unsupported programs are errors, not a successful missing-glyph fallback.
use alloc::sync::Arc;
use pdf_core::{DocError, LimitKind, Refusal, Resolver, Value};
use pdf_text::font::{Font, FontKind, Glyph};
use ttf_parser::{Face, GlyphId, OutlineBuilder};

use crate::display::{Matrix, Path, PathEl, transform_path};

#[derive(Clone)]
pub struct GlyphSource {
    bytes: Arc<[u8]>,
    cid_map: Option<Arc<[u8]>>,
    identity: bool,
    substitute: bool,
    bold: bool,
    italic: bool,
    max_elements: usize,
}

// Font sources are owned by the display-list builder for one page only.
// Deliberately no persistent cross-page font cache.
#[derive(Default)]
pub struct GlyphSourceCache;

impl GlyphSourceCache {
    pub fn load(
        &mut self,
        resolver: &mut Resolver<'_>,
        font: &Font,
        value: &Value,
        fallback: Option<&Arc<[u8]>>,
    ) -> Result<Option<GlyphSource>, DocError> {
        if font.kind() == FontKind::Type3 {
            return Ok(None); // Type3 paths are interpreted by the display builder.
        }
        let dict = value.get().as_dict().ok_or_else(malformed)?;
        let descendant = if font.kind() == FontKind::Type0 {
            let children = resolver.resolve_dict_key(dict, b"DescendantFonts")?
                .ok_or_else(malformed)?;
            let child = children.get().as_array().and_then(|array| array.get(0))
                .ok_or_else(malformed)?;
            Some(resolver.resolve(child)?)
        } else { None };
        let metrics = descendant.as_ref().map(|v| v.get().as_dict().ok_or_else(malformed))
            .transpose()?.unwrap_or(dict);
        let descriptor = resolver.resolve_dict_key(metrics, b"FontDescriptor")?;
        let mut embedded = None;
        if let Some(descriptor) = descriptor.as_ref() {
            let descriptor = descriptor.get().as_dict().ok_or_else(malformed)?;
            for key in [b"FontFile".as_slice(), b"FontFile3".as_slice()] {
                if resolver.resolve_dict_key(descriptor, key)?
                    .is_some_and(|v| !v.get().is_null()) {
                    return Err(unsupported("embedded Type1/CFF font"));
                }
            }
            embedded = resolver.resolve_dict_key(descriptor, b"FontFile2")?
                .filter(|v| !v.get().is_null());
        }
        let substitute = embedded.is_none();
        let bytes = match embedded {
            Some(value) => decode(resolver, &value)?,
            None => fallback.cloned().ok_or_else(|| unsupported("no TrueType fallback font"))?,
        };
        let face = Face::parse(&bytes, 0).map_err(|_| malformed())?;
        if face.raw_face().table(ttf_parser::Tag::from_bytes(b"fvar")).is_some()
            || face.tables().glyf.is_none() {
            return Err(unsupported("variable or non-TrueType outlines"));
        }
        let mut identity = false;
        let mut cid_map = None;
        if font.kind() == FontKind::Type0 && !substitute {
            let encoding = resolver.resolve_dict_key(dict, b"Encoding")?
                .ok_or_else(malformed)?;
            if !encoding.get().as_name().is_some_and(|n| n.eq_bytes(b"Identity-H")) {
                return Err(unsupported("non-Identity-H CID font"));
            }
            identity = true;
            if let Some(map) = resolver.resolve_dict_key(metrics, b"CIDToGIDMap")?
                .filter(|v| !v.get().is_null()) {
                if !map.get().as_name().is_some_and(|n| n.eq_bytes(b"Identity")) {
                    let bytes = decode(resolver, &map)?;
                    if bytes.len() % 2 != 0 { return Err(malformed()); }
                    cid_map = Some(bytes);
                }
            }
        }
        let flags = font.flags();
        let bold = substitute && flags.bold && !face.is_bold();
        let italic = substitute && flags.italic && !face.is_italic();
        let max_elements = resolver.document().limits().max_content_ops.min(8192) as usize;
        Ok(Some(GlyphSource { bytes, cid_map, identity, substitute, bold, italic, max_elements }))
    }
}

impl GlyphSource {
    pub fn synthetic_bold(&self) -> bool { self.bold }

    pub fn outline_checked(&self, glyph: &Glyph) -> Result<Option<Path>, DocError> {
        let face = Face::parse(&self.bytes, 0).map_err(|_| malformed())?;
        let gid = if self.identity {
            let code = u16::try_from(glyph.code).map_err(|_| malformed())?;
            if let Some(map) = &self.cid_map {
                let offset = usize::from(code).checked_mul(2).ok_or_else(malformed)?;
                let pair = map.get(offset..offset + 2).ok_or_else(malformed)?;
                GlyphId(u16::from_be_bytes([pair[0], pair[1]]))
            } else { GlyphId(code) }
        } else {
            let [character] = glyph.text.as_slice() else {
                return Err(unsupported("unmapped or multi-character glyph"));
            };
            if !glyph.mapped { return Err(unsupported("unmapped glyph")); }
            face.glyph_index(*character).ok_or_else(|| unsupported("missing TrueType glyph"))?
        };
        if gid.0 == 0 || gid.0 >= face.number_of_glyphs() {
            return Err(unsupported("missing TrueType glyph"));
        }
        let mut pen = Pen { path: Path::default(), limit: self.max_elements, failed: false, current: (0.0, 0.0) };
        let bounds = face.outline_glyph(gid, &mut pen);
        if pen.failed {
            return Err(DocError::Refused(Refusal { limit: LimitKind::ContentOps,
                requested: self.max_elements as u64 + 1, maximum: self.max_elements as u64 }));
        }
        if bounds.is_none() && !glyph.text.as_slice().iter().all(|c| *c == ' ') {
            return Err(unsupported("missing TrueType outline"));
        }
        let upem = f32::from(face.units_per_em());
        if upem == 0.0 { return Err(malformed()); }
        let mut scale = 1000.0 / upem;
        if self.substitute {
            if let Some(advance) = face.glyph_hor_advance(gid).filter(|a| *a != 0) {
                if glyph.width > 0.0 {
                    scale = (glyph.width * 1000.0 / f64::from(advance)) as f32;
                }
            }
        }
        transform_path(&mut pen.path, Matrix([scale, 0.0,
            if self.italic { 0.2 * 1000.0 / upem } else { 0.0 },
            1000.0 / upem, 0.0, 0.0]))?;
        Ok(Some(pen.path))
    }
}

fn decode(resolver: &mut Resolver<'_>, value: &Value) -> Result<Arc<[u8]>, DocError> {
    let decoded = resolver.decode_stream(value.object())?;
    if decoded.truncated || decoded.image.is_some() { return Err(malformed()); }
    Ok(Arc::from(decoded.bytes))
}
fn malformed() -> DocError {
    DocError::Malformed { offset: 0, what: "TrueType font program" }
}
fn unsupported(feature: &'static str) -> DocError { DocError::Unsupported { feature } }

struct Pen { path: Path, limit: usize, failed: bool, current: (f32, f32) }
impl Pen {
    fn push(&mut self, element: PathEl) {
        if self.failed { return; }
        if self.path.els.len() == self.limit || self.path.els.try_reserve(1).is_err() {
            self.failed = true;
        } else { self.path.els.push(element); }
    }
}
impl OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.push(PathEl::MoveTo(x, y)); self.current = (x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.push(PathEl::LineTo(x, y)); self.current = (x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (px, py) = self.current;
        self.push(PathEl::CubicTo(px + (x1-px)*2.0/3.0, py + (y1-py)*2.0/3.0,
            x + (x1-x)*2.0/3.0, y + (y1-y)*2.0/3.0, x, y));
        self.current = (x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.push(PathEl::CubicTo(x1, y1, x2, y2, x, y)); self.current = (x, y);
    }
    fn close(&mut self) { self.push(PathEl::Close); }
}
