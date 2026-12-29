//! HOST interoperability proof. Input must be a labelled synthetic 320x240 JPEG,
//! never a camera image. Uses the actual Minik C/Rust decoder, no decoder stubs.
#![allow(dead_code)]
#[path = "../apps/src/image.rs"]
mod image;
#[path = "../apps/src/photo_booth.rs"]
mod photo_booth;

fn main() {
    let path = std::env::args().nth(1).expect("synthetic JPEG path");
    let bytes = std::fs::read(path).expect("read synthetic JPEG");
    assert!(bytes.len() <= photo_booth::JPEG_LIMIT);
    let mut scratch = vec![0; image::SCRATCH];
    let mut rgba = vec![0; photo_booth::WIDTH * photo_booth::HEIGHT * 4];
    let size = image::Size { width: 320, height: 240 };
    let decoded = image::decode(&bytes, &mut scratch, &mut rgba, size).expect("actual Minik JPEG decode");
    assert_eq!(decoded.natural, size);
    assert_eq!(decoded.raster, size);
    assert!(rgba.chunks_exact(4).all(|p| p[3] == 255));
    // The own-resource fixture is a solid orange/red card, never a face/photo.
    let center = &rgba[(120 * 320 + 160) * 4..][..4];
    assert!(center[0] > 170 && center[1] > 25 && center[1] < 130 && center[2] < 80);
    assert_eq!(image::decode(b"not JPEG", &mut scratch, &mut rgba, size), Err(image::Error::Format));
    assert_eq!(image::decode(&vec![0; image::INPUT + 1], &mut scratch, &mut rgba, size),
        Err(image::Error::Capacity));
    println!("PASS HOST Apple ImageIO synthetic JPEG -> actual Minik C/Rust decoder, 320x240 RGBA and input limits.");
}
