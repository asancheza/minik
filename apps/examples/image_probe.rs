use minik_apps::image::{self, Size};

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("image file");
    let width = args.next().expect("raster width").parse().unwrap();
    let height = args.next().expect("raster height").parse().unwrap();
    let size = Size { width, height };
    let input = std::fs::read(path).unwrap();
    let mut scratch = vec![0; image::SCRATCH];
    let mut output = vec![0; size.pixels().unwrap() * 4];
    let decoded = image::decode(&input, &mut scratch, &mut output, size).unwrap();
    let hash = output.iter().fold(0xcbf29ce484222325u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    });
    println!(
        "natural={:?} raster={:?} bytes={} hash={hash:016x}",
        decoded.natural,
        decoded.raster,
        output.len()
    );
    if let Some(path) = args.next() {
        std::fs::write(path, &output).unwrap();
    }
}
