//! Host-only diagnosis of original markup/CSS; fixed metrics are not a browser reference.
use minik_apps::engine::{Attribute, Engine, IntrinsicCache, Metrics, Node, Paint, Rule, NONE};

fn main() {
    let mut arguments = std::env::args().skip(1);
    let html = arguments.next().expect("HTML file");
    let filter = arguments.next().expect("element class/id substring");
    let mut paths = arguments.collect::<Vec<_>>();
    let latin1 = paths.iter().any(|path| path == "--latin1");
    paths.retain(|path| path != "--latin1");
    let mut nodes = vec![Node::EMPTY; 8192];
    let mut rules = vec![Rule::EMPTY; 4096];
    let mut paints = vec![Paint::EMPTY; 16384];
    let mut strings = vec![0; 4 * 1024 * 1024];
    let mut attributes = vec![Attribute::EMPTY; 8192];
    let mut intrinsic = vec![IntrinsicCache::EMPTY; 8192];
    let mut engine = Engine::new(&mut nodes, &mut rules, &mut paints, &mut strings)
        .with_attributes(&mut attributes)
        .with_intrinsic_cache(&mut intrinsic);
    engine.set_viewport(1056, 446);
    let mut html = std::fs::read(html).expect("read HTML");
    let encoding = if latin1 {
        minik_apps::web::TextEncoding::Windows1252
    } else {
        minik_apps::web::document_encoding(b"", &html, false).expect("declared document encoding")
    };
    let length = html.len();
    html.resize(length.checked_mul(3).expect("HTML decode size"), 0);
    let decoded = minik_apps::web::decode_document(&mut html, length, encoding).expect("decode HTML");
    engine.parse_markup(&html[..decoded], false, entity).expect("parse HTML");
    for index in 0..engine.count {
        let node = engine.nodes[index];
        if engine.text(node.tag) == "style" && node.stylesheet {
            engine.stylesheet(node.text).expect("inline CSS");
        }
    }
    for path in paths {
        engine.external_stylesheet(&std::fs::read(path).expect("read CSS")).expect("external CSS");
    }
    let result = engine.layout(1056, Metrics::fixed(|size| i32::from((size * 3 + 4) / 5), |size| i32::from(size + (size + 3) / 4)));
    println!("HOST FIXED METRICS ONLY: {result:?}; nodes={} rules={} paints={} ignored={}", engine.count, engine.rule_count, engine.paint_count, engine.css_ignored);
    if filter == "img" {
        for paint in &engine.paints[..engine.paint_count] {
            if paint.image {
                println!("image paint node={} rect={:?} clip={:?}", paint.node, paint.rect, engine.paint_clip(paint, 0));
            }
        }
    }
    for index in 0..engine.count {
        let node = engine.nodes[index];
        if index as u16 == engine.layout_error_node
            || !filter.is_empty() && (engine.text(node.tag) == filter || engine.text(node.class).contains(&filter) || engine.text(node.id).contains(&filter))
        {
            println!("node={index} parent={} tag={} id={} class={} display={} width={:?}/{} height={:?}/{} bounds={:?} font={} grid_unsupported={} columns={} flex={}/{}/{}",
                node.parent, engine.text(node.tag), engine.text(node.id), engine.text(node.class),
                node.style.display, node.style.width, engine.text(node.style.width_value),
                node.style.height, engine.text(node.style.height_value), node.bounds, node.style.font_size_fixed(),
                node.style.grid.unsupported, node.style.grid.count, node.style.flex.direction, node.style.flex.grow, node.style.flex.basis.unwrap_or(-1));
        }
    }
    if engine.layout_error_node != NONE {
        std::process::exit(1);
    }
}

fn entity(name: &[u8]) -> Option<u8> {
    match name {
        b"amp" => Some(b'&'),
        b"lt" => Some(b'<'),
        b"gt" => Some(b'>'),
        b"quot" => Some(b'"'),
        b"nbsp" => Some(b' '),
        _ => None,
    }
}
