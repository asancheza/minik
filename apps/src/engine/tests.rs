extern crate std;
#[test]
fn rule_prechecks_preserve_lists_case_attributes_variables_and_dom_mutations() {
    with_engine(|e, _| {
        e.parse("<html><body><style>\
            *{margin:0}:root{--ink:#123456;--h:20px}\
            .zone{--h:30px}.unused{--h:99px!important}\
            P#A.one.two:first-child{color:var(--ink);height:var(--h)}\
            [data-label='one.two#x'].one{padding:2px}\
            p.one,p.TWO{font-weight:600}p.TWO{color:#00aa00}\
            .no1,.no2,.no3,.no4,p.one,.no6{height:var(--h)}\
            .no1,.no2,.no3,.no4,[data-label='one.two#x']{padding:2px}\
            #A,span.other{background:#aabbcc}\
            .zone>p.TWO+span.other{padding:3px}\
            p.one~span.other{color:#556677}\
            @media(min-width:400px){.zone{--h:40px}}\
            </style><section class='zone'>\
            <p id='A' class='one\u{a0}two' data-label='one.two#x'>A</p>\
            <p id='B' class='TWO'>B</p><span class='other'>C</span>\
            </section></body></html>".as_bytes(), false, entity).unwrap();
        let a = e.find_id("A").unwrap();
        let b = e.find_id("B").unwrap();
        for width in [600, 300] {
            e.layout(width, Metrics::fixed(advance, height)).unwrap();
            if width == 600 {
                assert_eq!(e.nodes[a as usize].style.color, 0x123456);
                assert_eq!(e.nodes[a as usize].style.height, Some(40));
                assert_eq!(e.nodes[b as usize].style.color, 0x00aa00);
            }
            let snapshot = |e: &Engine<'_>| {
                (
                    std::format!("{:?}", &e.paints[..e.paint_count]),
                    e.nodes[..e.count].iter().map(|n| std::format!(
                        "{:?}/{:x}/{:?}/{}/{}/{:?}/{:?}", n.bounds, n.style.color,
                        n.style.background, n.style.font_size_fixed(), n.style.font_weight,
                        n.style.margin, n.style.padding,
                    )).collect::<std::vec::Vec<_>>(),
                )
            };
            let filtered = snapshot(e);
            let masks = e.rules[..e.rule_count].iter()
                .map(|r| (r.subject_masks, r.custom_properties)).collect::<std::vec::Vec<_>>();
            assert!(masks.iter().any(|&(subject, _)| subject != [0; 4]));
            assert!(masks.iter().any(|&(_, properties)| properties != 0));
            for rule in &mut e.rules[..e.rule_count] {
                rule.subject_masks = [0; 4];
                rule.custom_properties = u64::MAX;
            }
            e.scoped_properties_disabled = true;
            e.layout(width, Metrics::fixed(advance, height)).unwrap();
            assert_eq!(filtered, snapshot(e));
            e.scoped_properties_disabled = false;
            for (rule, (subject, properties)) in e.rules[..e.rule_count].iter_mut().zip(masks) {
                rule.subject_masks = subject;
                rule.custom_properties = properties;
            }
            e.set_attribute(a, "class", "other").unwrap();
            e.set_attribute(a, "id", "Renamed").unwrap();
            e.set_attribute(b, "class", "one").unwrap();
            e.set_style(b, "height", "var(--h)").unwrap();
        }
    });
}

#[test]
fn scoped_property_cache_preserves_fallbacks_cycles_collisions_and_fresh_cascades() {
    with_engine(|e, _| {
        let mut html = std::string::String::from(
            "<html><style>:root{--ink:#123456;--alias:var(--ink);--cycle:var(--cycle);",
        );
        for i in 0..160 {
            html.push_str(&std::format!("--v{i}:{i}px;"));
        }
        html.push_str("}section{--ink:#abcdef}\
            #initial{--ink:initial}#inherit{--ink:inherit}#unset{--ink:unset}\
            @media(min-width:400px){section{--ink:#fedcba!important}}\
            </style><section id='parent'>\
            <p id='initial' style='color:var(--ink,#111111)'>A</p>\
            <p id='inherit' style='color:var(--ink)'>B</p>\
            <p id='unset' style='color:var(--ink);background:var(--alias)'>C</p>\
            <p id='cycle' style='color:var(--cycle,#222222)'>D</p>\
            <p style='color:var(--absent,#333333)'>E</p>\
            <p style='color:var(--absent,#444444)'>F</p>");
        for i in 0..160 {
            html.push_str(&std::format!("<i style='height:var(--v{i});width:var(--v{i})'></i>"));
        }
        html.push_str("</section></html>");
        e.parse(html.as_bytes(), false, entity).unwrap();
        let parent = e.find_id("parent").unwrap();
        let initial = e.find_id("initial").unwrap();
        let inherit = e.find_id("inherit").unwrap();
        let unset = e.find_id("unset").unwrap();
        let cycle = e.find_id("cycle").unwrap();
        let snapshot = |e: &Engine<'_>| (
            std::format!("{:?}", &e.paints[..e.paint_count]),
            e.nodes[..e.count].iter().map(|n| (
                n.style.color, n.style.background, n.style.width, n.style.height, n.bounds,
            )).collect::<std::vec::Vec<_>>(),
        );
        for (epoch, width) in [600, 300, 600].into_iter().enumerate() {
            e.layout(width, Metrics::fixed(advance, height)).unwrap();
            if epoch == 0 {
                assert_eq!(e.nodes[initial as usize].style.color, 0x111111);
                assert_eq!(e.nodes[inherit as usize].style.color, 0xfedcba);
                assert_eq!(e.nodes[unset as usize].style.background, Some(0x123456));
                assert_eq!(e.nodes[cycle as usize].style.color, 0x222222);
            }
            let cached = snapshot(e);
            e.scoped_properties_disabled = true;
            e.layout(width, Metrics::fixed(advance, height)).unwrap();
            assert_eq!(cached, snapshot(e));
            e.scoped_properties_disabled = false;
            e.set_style(parent, "--ink", "#556677!important").unwrap();
            e.set_style(initial, "--ink", "unset").unwrap();
        }
    });
}

#[test]
fn cooperative_work_check_interrupts_cascade_and_layout_without_poisoning_retry() {
    use core::sync::atomic::{AtomicUsize, Ordering};
    static POLLS: AtomicUsize = AtomicUsize::new(0);
    fn stop() -> bool { POLLS.fetch_add(1, Ordering::Relaxed) < 2 }
    with_engine(|e, _| {
        let mut html = std::string::String::from("<style>p{color:red}</style>");
        for _ in 0..64 { html.push_str("<p>Real bounded document text</p>"); }
        e.parse(html.as_bytes(), false, entity).unwrap();
        POLLS.store(0, Ordering::Relaxed);
        e.set_work_check(Some(stop));
        assert_eq!(e.layout(300, Metrics::fixed(advance, height)), Err(Error::Interrupted));
        assert_eq!(POLLS.load(Ordering::Relaxed), 3);
        e.set_work_check(None);
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert!(e.paint_count > 0);
        e.set_work_check(Some(|| false));
        assert_eq!(e.layout(300, Metrics::fixed(advance, height)), Err(Error::Interrupted));
        assert_eq!(e.paint_count, 0);
    });
}

#[test]
fn omitted_table_cells_and_rows_close_before_appending_the_next_sibling() {
    with_engine(|e, _| {
        e.parse(b"<table><tr><td id='a' width='320'><a href='logo'><img id='logo' width='100%'></a><td id='b'>Menu<tr><td id='c'>C<td>D</table>",false,entity).unwrap();
        let a = e.nodes[e.find_id("a").unwrap() as usize];
        let b = e.nodes[e.find_id("b").unwrap() as usize];
        let c = e.nodes[e.find_id("c").unwrap() as usize];
        assert_eq!(a.parent,b.parent);
        assert_ne!(a.parent,c.parent);
        assert_eq!(e.text(e.nodes[a.parent as usize].tag),"tr");
        e.layout(1056,Metrics::fixed(advance,height)).unwrap();
        let logo = e.nodes[e.find_id("logo").unwrap() as usize];
        assert_eq!(e.text(logo.style.width_value),"100%");
        assert_eq!(e.nodes[logo.parent as usize].parent,e.find_id("a").unwrap());
    });
}

#[test]
fn semantic_navigation_centers_relative_boxes_and_keeps_negative_margins() {
    with_engine(|e, _| {
        e.parse(b"<html style='font-size:10px'><body><div id='heading' style='width:270px;height:70px;margin:4rem auto .5rem'></div><nav id='portal' style='position:relative;width:54.6rem;height:32.5rem;margin:0 auto'><a id='language' href='language' style='position:absolute;top:20%;left:70%;width:15.6rem;padding:.2rem;margin-top:-.5em'>Language</a></nav></body></html>", false, entity).unwrap();
        e.layout(1056, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[e.find_id("heading").unwrap() as usize].bounds, BoxRect { x:393, y:40, w:270, h:70 });
        let portal = e.nodes[e.find_id("portal").unwrap() as usize].bounds;
        assert_eq!(portal, BoxRect { x:255, y:115, w:546, h:325 });
        let language = e.nodes[e.find_id("language").unwrap() as usize];
        assert_eq!((language.bounds.x, language.bounds.y), (637, 175));
        assert_eq!(language.style.padding, [2; 4]);
        assert_eq!(language.style.margin[0], -5);
        assert_eq!(e.hit(language.bounds.x + 3, language.bounds.y + 3), e.find_id("language"));
    });
}

#[test]
fn relative_box_spacing_uses_the_winning_font_independent_of_declaration_order() {
    with_engine(|e, _| {
        for style in ["margin:2em;padding-left:1em;font-size:24px", "font-size:24px;margin:2em;padding-left:1em"] {
            let html = std::format!("<div id='a' style='{style}'>A</div>");
            e.parse(html.as_bytes(),false,entity).unwrap();
            e.layout(300, Metrics::fixed(advance,height)).unwrap();
            let style = e.nodes[e.find_id("a").unwrap() as usize].style;
            assert_eq!(style.margin,[48;4]);
            assert_eq!(style.padding[3],24);
        }

        e.parse(b"<style>#a{margin:2em;padding:1em}div{font-size:24px}#a{margin-left:3px;padding-right:4px}</style><div id='a'>A</div>",false,entity).unwrap();
        e.layout(300, Metrics::fixed(advance,height)).unwrap();
        let style = e.nodes[e.find_id("a").unwrap() as usize].style;
        assert_eq!(style.margin,[48,48,48,3]);
        assert_eq!(style.padding,[24,4,24,24]);
    });
}

#[test]
fn physical_padding_math_clamps_after_the_final_font_without_accepting_negative_literals() {
    with_engine(|e, _| {
        for (expression, expected) in [("calc(2rem - 1em)", 0), ("calc(1em - 2rem)", 16)] {
            for style in [
                std::format!("padding-left:{expression};font-size:48px"),
                std::format!("font-size:48px;padding-left:{expression}"),
            ] {
                let html = std::format!("<html style='font-size:16px'><body><div id='parent' style='{style}'><div id='child' style='width:20px;height:20px;background:red'></div></div></body></html>");
                e.parse(html.as_bytes(), false, entity).unwrap();
                e.layout(300, Metrics::fixed(advance, height)).unwrap();
                let parent = e.nodes[e.find_id("parent").unwrap() as usize];
                let child = e.nodes[e.find_id("child").unwrap() as usize];
                assert_eq!(parent.style.padding[3], expected, "{style}");
                assert_eq!(child.bounds.x, parent.bounds.x + expected, "{style}");
                assert_eq!(e.css_ignored, 0, "{style}");
            }
        }
        for invalid in ["padding-left:-1px", "padding-left:-1em", "padding-left:-.001px", "padding-left:-.001em", "padding-left:-.000001px", "padding:4px -1px"] {
            let html = std::format!("<div id='parent' style='padding:6px;{invalid};font-size:48px'>A</div>");
            e.parse(html.as_bytes(), false, entity).unwrap();
            e.layout(300, Metrics::fixed(advance, height)).unwrap();
            assert_eq!(e.nodes[e.find_id("parent").unwrap() as usize].style.padding, [6; 4], "{invalid}");
            assert_eq!(e.css_ignored, 1, "{invalid}");
        }
        for zero in ["-0px", "-0em", "-0", "-0.000em"] {
            let html = std::format!("<div id='parent' style='padding:6px;padding-left:{zero}'><div id='child' style='width:20px;height:20px'></div></div>");
            e.parse(html.as_bytes(), false, entity).unwrap();
            e.layout(300, Metrics::fixed(advance, height)).unwrap();
            assert_eq!(e.nodes[e.find_id("parent").unwrap() as usize].style.padding, [6,6,6,0], "{zero}");
            assert_eq!(e.nodes[e.find_id("child").unwrap() as usize].bounds.x, 0, "{zero}");
            assert_eq!(e.css_ignored, 0, "{zero}");
        }
        e.parse(b"<html style='font-size:16px'><body><div id='parent' style='margin-left:calc(2rem - 1em);font-size:48px'><div id='child' style='width:20px;height:20px;background:red'></div></div></body></html>", false, entity).unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[e.find_id("parent").unwrap() as usize].style.margin[3], -16);
        assert_eq!(e.nodes[e.find_id("child").unwrap() as usize].bounds.x, -16);
        assert_eq!(e.css_ignored, 0);
    });
}

#[test]
fn screen_media_keeps_relative_breakpoints_ranges_and_link_alternatives() {
    assert_eq!(screen_media_matches("not print, braille, embossed, speech, tty", 1056, 446), Some(true));
    assert_eq!(screen_media_matches("print, speech", 1056, 446), Some(false));
    assert_eq!(screen_media_matches("(width > 40em) and (height <= 30rem)", 640, 446), Some(false));
    assert_eq!(screen_media_matches("(width > 40em) and (height <= 30rem)", 641, 480), Some(true));
    assert_eq!(screen_media_matches("(width < 640px)", 640, 446), Some(false));
    assert_eq!(screen_media_matches("(width < 640.5px)", 640, 446), Some(true));
    assert_eq!(screen_media_matches("(width >= 640.5px)", 640, 446), Some(false));
    assert_eq!(screen_media_matches("(orientation:portrait)", 640, 446), None);
    with_engine(|e, _| {
        e.parse(b"<html style='font-size:10px'><body><p id='a'>A</p><style>@media screen and (min-width:40em){#a{height:60px}}@media (width < 40rem){#a{height:30px}}</style><link rel='stylesheet' href='mq.css' media='not print, braille'></body></html>", false, entity).unwrap();
        let link = e.nodes[..e.count].iter().find(|n| e.text(n.tag) == "link").unwrap();
        assert!(link.stylesheet);
        assert_eq!(e.text(link.image.media), "not print, braille");
        e.layout(640, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[e.find_id("a").unwrap() as usize].bounds.h, 60);
        e.layout(639, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[e.find_id("a").unwrap() as usize].bounds.h, 30);
    });
}

#[test]
fn deep_style_traversal_preserves_sibling_inheritance_and_relative_boxes() {
    with_engine(|e, _| {
        let html = std::format!("<section style='font-size:24px'>{}<div id='deep' style='padding:1em'>A</div>{}<p id='sibling' style='padding:2em'>B</p></section><p id='outside'>C</p>",
            "<div>".repeat(29),"</div>".repeat(29));
        e.parse(html.as_bytes(),false,entity).unwrap();
        e.compute();
        let deep = e.nodes[e.find_id("deep").unwrap() as usize];
        let sibling = e.nodes[e.find_id("sibling").unwrap() as usize];
        let outside = e.nodes[e.find_id("outside").unwrap() as usize];
        assert_eq!(deep.style.padding,[24;4]);
        assert_eq!(sibling.style.padding,[48;4]);
        assert_eq!(deep.style.font_size_fixed(),24*64);
        assert_eq!(outside.style.font_size_fixed(),14*64);
        assert!(deep.tree_order<sibling.tree_order && sibling.tree_order<outside.tree_order);
    });
}

#[test]
fn inline_blocks_shrink_wrap_and_move_as_whole_boxes() {
    with_engine(|e, _| {
        e.parse(b"<div style='font-size:16px'><a id='a' href='a' style='display:inline-block;padding:2px;background:red'>AB</a><a id='b' href='b' style='display:inline-block;width:50px;height:20px;background:blue'>CD</a><a id='c' href='c' style='display:inline-block;width:50px;height:20px'>EF</a></div>", false, entity).unwrap();
        e.layout(100, Metrics::fixed(advance, height)).unwrap();
        let a = e.nodes[e.find_id("a").unwrap() as usize].bounds;
        let b = e.nodes[e.find_id("b").unwrap() as usize].bounds;
        let c = e.nodes[e.find_id("c").unwrap() as usize].bounds;
        assert_eq!((a.x, a.w), (0, 2 * advance(16) + 4));
        assert_eq!((b.x, b.y, b.w), (a.w, 0, 50));
        assert_eq!((c.x, c.y, c.w), (0, a.h.max(b.h), 50));
        assert_eq!(e.hit(b.x + 2, 2), e.find_id("b"));
        assert_eq!(e.hit(2, c.y + 2), e.find_id("c"));
        assert_eq!(e.nodes[e.find_id("a").unwrap() as usize].style.display, 6);
        e.layout(70, Metrics::fixed(advance, height)).unwrap();
        assert!(e.nodes[e.find_id("b").unwrap() as usize].bounds.y > 0);
    });
}

#[test]
fn image_maximums_preserve_auto_aspect_ratios_and_explicit_axes() {
    with_engine(|e, _| {
        e.parse(b"<img id='a' style='max-width:100px'><img id='b' style='max-height:25px'><img id='c' style='width:200px;height:80px;max-width:100px'>", false, entity).unwrap();
        for name in ["a", "b", "c"] {
            let id = e.find_id(name).unwrap();
            e.nodes[id as usize].image.natural = [400, 200];
        }
        e.layout(600, Metrics::fixed(advance, height)).unwrap();
        for (name, w, h) in [("a", 100, 50), ("b", 50, 25), ("c", 100, 80)] {
            let bounds = e.nodes[e.find_id(name).unwrap() as usize].bounds;
            assert_eq!((bounds.w, bounds.h), (w, h));
        }
    });
}

#[test]
fn authored_html_body_inherits_the_root_font_while_fragments_keep_legacy_metrics() {
    with_engine(|e, _| {
        for (html, expected) in [
            ("<html><body><p id='text'>Root default</p></body></html>", 1024),
            ("<html style='font-size:62.5%'><body><p id='text'>Root relative</p></body></html>", 640),
            ("<p id='text'>Fragment default</p>", 896),
        ] {
            e.parse(html.as_bytes(), false, entity).unwrap();
            e.layout(300, Metrics::fixed(advance, height)).unwrap();
            assert_eq!(e.nodes[e.find_id("text").unwrap() as usize].style.font_size_fixed(), expected);
        }
    });
}

#[test]
fn root_percent_fonts_drive_rem_positions_on_the_first_layout_and_after_mutation() {
    with_engine(|e, _| {
        e.parse(include_bytes!("../../../tools/fixtures/root-font-positioning.html"), false, entity).unwrap();
        e.layout(1056, Metrics::fixed(advance, height)).unwrap();
        let portal = e.find_id("portal").unwrap();
        let language = e.find_id("language").unwrap();
        assert_eq!(e.nodes[portal as usize].bounds, BoxRect { x:255, y:0, w:546, h:325 });
        assert_eq!(e.nodes[language as usize].style.font_size_fixed(), 16 * 64);
        assert_eq!(e.nodes[language as usize].bounds.x, 637);
        assert_eq!(e.nodes[language as usize].bounds.y, 65);
        assert_eq!(e.nodes[e.find_id("relative").unwrap() as usize].style.font_size_fixed(), 1120);
        assert_eq!(e.nodes[e.find_id("nested").unwrap() as usize].style.font_size_fixed(), 1344);
        let html = e.nodes[..e.count].iter().position(|node| e.text(node.tag) == "html").unwrap() as u16;
        e.set_style(html, "font-size", "80%").unwrap();
        e.layout(1056, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.root_font_fixed, 819);
        assert_eq!(e.nodes[portal as usize].bounds.w, 699);
        assert_eq!(e.nodes[portal as usize].bounds.h, 416);
        e.set_style(language, "font-size", "-1em").unwrap();
        e.layout(1056, Metrics::fixed(advance, height)).unwrap();
        assert!(e.css_ignored > 0);
    });
}

#[test]
fn authored_nowrap_grid_ctas_measure_full_labels_and_logical_padding() {
    with_engine(|e, _| {
        e.parse(
            include_bytes!("../../../tools/fixtures/nowrap-grid-ctas.html"),
            false,
            entity,
        )
        .unwrap();
        e.layout(500, Metrics::fixed(advance, height)).unwrap();
        for (name, x, w) in [("learn", 92, 144), ("shop", 253, 154)] {
            let id = e.find_id(name).unwrap();
            assert_eq!(e.nodes[id as usize].bounds, BoxRect { x, y: 0, w, h: 44 });
            assert_eq!(e.nodes[id as usize].style.padding, [11, 21, 11, 21]);
            assert_eq!(e.hit(x + 5, 20), Some(id));
            let text = e.paints[..e.paint_count]
                .iter()
                .filter(|p| p.node == id && p.text.len > 0)
                .collect::<std::vec::Vec<_>>();
            assert!(!text.is_empty());
            assert!(
                text.iter().all(|p| p.rect.y == 12),
                "label must remain on one line"
            );
        }
        assert_eq!(
            e.nodes[e.find_id("learn").unwrap() as usize]
                .style
                .white_space,
            1
        );
        e.set_style(e.find_id("learn").unwrap(), "white-space", "normal")
            .unwrap();
        e.layout(500, Metrics::fixed(advance, height)).unwrap();
        assert!(e.nodes[e.find_id("learn").unwrap() as usize].bounds.w < 144);
    });
}

#[test]
fn logical_padding_retains_scope_cascade_and_diagnoses_unsupported_lengths() {
    with_engine(|e, _| {
        e.parse(b"<div style='--space:22px;--edge:1px;--axis:calc(var(--space) - var(--edge));white-space:nowrap'><a id='child' style='--space:100px;display:block;white-space:normal!important;white-space:nowrap;padding-inline:var(--axis);padding-block:3px 5px;padding-left:7px!important;padding-inline:calc(10% - 1px)'>x</a></div>",false,entity).unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        let id = e.find_id("child").unwrap();
        assert_eq!(e.nodes[id as usize].style.padding, [3, 21, 5, 7]);
        assert_eq!(e.nodes[id as usize].style.white_space, 0);
        assert!(e.css_ignored > 0);
        e.set_style(id, "padding-inline", "2px 4px!important")
            .unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[id as usize].style.padding, [3, 4, 5, 2]);
        e.parse(b"<div style='--a:calc(var(--a) - 1px);padding-inline:var(--a);padding-block:calc(-1px);white-space:pre-wrap'>retained</div>",false,entity).unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        assert!(e.css_ignored >= 3);
    });
}

#[test]
fn deep_positioned_subtrees_keep_scalar_traversal_and_restore_resolved_sizes() {
    with_engine(|e, _| {
        let page=std::format!(
            "{}<div id='absolute' style='position:absolute;top:0;left:0;width:60px'>{}<div style='display:flex;width:30px;height:10px'><a id='leaf' href='leaf' style='width:10px;height:10px;background:red'></a></div>{}</div>{}",
            "<div style='position:relative;padding:1px'>".repeat(12),
            "<div style='padding:1px'>".repeat(8),
            "</div>".repeat(8),
            "</div>".repeat(12)
        );
        e.parse(page.as_bytes(), false, entity).unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        let leaf = e.find_id("leaf").unwrap();
        let rect = e.nodes[leaf as usize].bounds;
        assert_eq!((rect.x, rect.y, rect.w, rect.h), (19, 19, 10, 10));
        assert_eq!(e.hit(20, 20), Some(leaf));
        assert_eq!(e.layout_stack, 0);
        e.parse(b"<div style='width:100px;height:40px'><a id='child' href='child' style='display:block;position:relative;left:5px;width:50%;height:50%;background:red'></a></div>",false,entity).unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        let child = e.find_id("child").unwrap();
        assert_eq!(
            e.nodes[child as usize].bounds,
            BoxRect {
                x: 5,
                y: 0,
                w: 50,
                h: 20
            }
        );
        assert_eq!(e.nodes[child as usize].style.width, None);
        assert_eq!(e.nodes[child as usize].style.height, None);
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(
            e.nodes[child as usize].bounds,
            BoxRect {
                x: 5,
                y: 0,
                w: 50,
                h: 20
            }
        );
    });
}

#[test]
fn repeated_grid_patterns_distribute_tracks_and_preserve_rows_and_hits() {
    with_engine(|e, _| {
        e.parse(
            include_bytes!("../../../tools/fixtures/grid-repeated-pattern.html"),
            false,
            entity,
        )
        .unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        for (name, x, y, w, h) in [
            ("a", 0, 0, 20, 10),
            ("b", 30, 0, 35, 10),
            ("c", 75, 0, 20, 10),
            ("d", 105, 0, 35, 10),
            ("e", 0, 15, 20, 15),
            ("f", 30, 15, 35, 15),
        ] {
            assert_eq!(
                e.nodes[e.find_id(name).unwrap() as usize].bounds,
                BoxRect { x, y, w, h },
                "{name}"
            );
            assert_eq!(e.hit(x + 1, y + 1), e.find_id(name));
        }
        assert_eq!(e.height, 30);
        e.layout(140, Metrics::fixed(advance, height)).unwrap();
        for (name, x, y, w, h) in [
            ("a", 0, 0, 20, 10),
            ("b", 30, 0, 110, 10),
            ("c", 0, 15, 20, 10),
            ("d", 30, 15, 110, 10),
            ("e", 0, 30, 20, 15),
            ("f", 30, 30, 110, 15),
        ] {
            let id = e.find_id(name).unwrap();
            assert_eq!(
                e.nodes[id as usize].bounds,
                BoxRect { x, y, w, h },
                "mobile {name}"
            );
            assert_eq!(e.hit(x + 1, y + 1), Some(id));
        }
        assert_eq!(e.height, 45);
        let grid = e.find_id("grid").unwrap();
        e.set_style(
            grid,
            "grid-template-columns",
            "10px repeat(2,minmax(20px,1fr) 10px) 20px!important",
        )
        .unwrap();
        e.set_style(grid, "width", "200px").unwrap();
        e.set_style(grid, "column-gap", "0").unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        for (name, x, w) in [
            ("a", 0, 10),
            ("b", 10, 75),
            ("c", 85, 10),
            ("d", 95, 75),
            ("e", 170, 10),
            ("f", 180, 20),
        ] {
            assert_eq!(
                (
                    e.nodes[e.find_id(name).unwrap() as usize].bounds.x,
                    e.nodes[e.find_id(name).unwrap() as usize].bounds.w
                ),
                (x, w),
                "surrounding tracks {name}"
            );
        }
        assert_eq!(e.height, 15);
        e.set_style(grid, "width", "80px").unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        for (name, x, w) in [
            ("a", 0, 10),
            ("b", 10, 20),
            ("c", 30, 10),
            ("d", 40, 20),
            ("e", 60, 10),
            ("f", 70, 20),
        ] {
            assert_eq!(
                (
                    e.nodes[e.find_id(name).unwrap() as usize].bounds.x,
                    e.nodes[e.find_id(name).unwrap() as usize].bounds.w
                ),
                (x, w),
                "minimum overflow {name}"
            );
        }
        assert_eq!(e.nodes[grid as usize].bounds.w, 80);
        e.set_style(
            grid,
            "grid-template-columns",
            "repeat(4,10px 20px)!important",
        )
        .unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[grid as usize].style.grid.count, 8);
        assert_eq!(e.nodes[e.find_id("f").unwrap() as usize].bounds.x, 70);
        for columns in [
            "repeat(3,20px 1fr 10px)",
            "repeat(2,repeat(2,20px))",
            "repeat(2,)",
            "repeat(0,20px 1fr)",
        ] {
            let page = std::format!(
                "<div style='display:grid;grid-template-columns:{columns}'><p>Retained</p></div>"
            );
            e.parse(page.as_bytes(), false, entity).unwrap();
            assert_eq!(
                e.layout(200, Metrics::fixed(advance, height)),
                Err(Error::GridSizing),
                "{columns}"
            );
            assert!(e.css_ignored > 0);
        }
    });
}

#[test]
fn reversed_flex_keeps_physical_margins_logical_alignment_and_absolute_static_positions() {
    with_engine(|e, _| {
        e.parse(
            include_bytes!("../../../tools/fixtures/reversed-flex.html"),
            false,
            entity,
        )
        .unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        for (name, x, y, w, h) in [
            ("row-a", 67, 6, 20, 10),
            ("row-b", 30, 6, 30, 10),
            ("column-a", 0, 77, 10, 10),
            ("column-b", 0, 50, 10, 20),
            ("absolute", 80, 90, 20, 10),
            ("logical-a", 30, 110, 20, 10),
            ("logical-b", 0, 110, 30, 10),
            ("automatic-a", 73, 130, 20, 10),
            ("automatic-b", 0, 130, 30, 10),
        ] {
            assert_eq!(
                e.nodes[e.find_id(name).unwrap() as usize].bounds,
                BoxRect { x, y, w, h },
                "{name}"
            );
            assert_eq!(e.hit(x + 1, y + 1), e.find_id(name), "{name}");
        }
        assert_eq!(e.height, 150);
        let row = e.find_id("row").unwrap();
        e.set_style(row, "justify-content", "flex-end").unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[e.find_id("row-a").unwrap() as usize].bounds.x, 43);
        assert_eq!(e.nodes[e.find_id("row-b").unwrap() as usize].bounds.x, 6);
        e.set_style(row, "flex-direction", "row").unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[e.find_id("row-a").unwrap() as usize].bounds.x, 33);
        assert_eq!(e.nodes[e.find_id("row-b").unwrap() as usize].bounds.x, 64);
        e.parse(b"<div style='display:grid;width:100px;grid-template-columns:20px;justify-content:end'><a id='grid-end' href='grid' style='height:10px;background:red'></a></div>",false,entity).unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(
            e.nodes[e.find_id("grid-end").unwrap() as usize].bounds.x,
            80
        );
        assert_eq!(e.hit(81, 1), e.find_id("grid-end"));
    });
}

#[test]
fn translation_mutation_inline_exclusions_and_implicit_stacking() {
    with_engine(|e, _| {
        e.parse(b"<div id='box' style='width:20px;height:20px;transform:translateX(10px)!important;transform:translateX(90px);background:red'></div><span id='inline' style='transform:translateX(30px)'>x</span><div id='contents' style='display:contents;transform:translateY(30px)'><div id='child' style='height:20px'></div></div>",false,entity).unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        let id = e.find_id("box").unwrap();
        assert_eq!(e.nodes[id as usize].bounds.x, 10);
        assert_eq!(e.nodes[e.find_id("inline").unwrap() as usize].bounds.x, 0);
        let child_y = e.nodes[e.find_id("child").unwrap() as usize].bounds.y;
        e.set_style(id, "transform", "none!important").unwrap();
        e.set_style(
            e.find_id("contents").unwrap(),
            "transform",
            "translateY(70px)",
        )
        .unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[id as usize].bounds.x, 0);
        assert_eq!(
            e.nodes[e.find_id("child").unwrap() as usize].bounds.y,
            child_y
        );
        e.parse(b"<div style='width:20px;height:20px;transform:translateZ(0);z-index:999'><a href='child' style='position:absolute;top:0;left:0;width:20px;height:20px;z-index:100;background:red'></a></div><a id='next' href='next' style='position:absolute;top:0;left:0;width:20px;height:20px;z-index:1;background:blue'></a>",false,entity).unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(
            e.hit(5, 5),
            e.find_id("next"),
            "static transformed z-index does not let descendants escape their implicit context"
        );
        e.parse(b"<div style='width:30px;height:20px;overflow:hidden;transform:translate(10px,10px)'><a id='clipped' href='clipped' style='position:fixed;top:15px;left:20px;width:20px;height:20px;background:red'></a></div><a id='viewport' href='viewport' style='position:fixed;top:50px;left:0;width:10px;height:10px;background:blue'></a>",false,entity).unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.hit_scrolled(35, 17, 10), e.find_id("clipped"));
        assert_eq!(e.hit(45, 27), None);
        assert_eq!(e.hit(35, 32), None);
        assert_eq!(e.hit_scrolled(5, 55, 100), e.find_id("viewport"));
        assert_eq!(e.height, 30);
        e.parse(b"<div style='width:20px;height:20px;transform:translate(10px,10px)'><div id='hidden' style='display:none'></div><div id='contents' style='display:contents'><div id='child' style='width:10px;height:10px;background:red'></div></div></div>",false,entity).unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(
            e.nodes[e.find_id("hidden").unwrap() as usize].bounds,
            BoxRect::default()
        );
        assert_eq!(
            e.nodes[e.find_id("contents").unwrap() as usize].bounds,
            BoxRect::default()
        );
        assert_eq!(e.nodes[e.find_id("child").unwrap() as usize].bounds.x, 10);
        assert_eq!(e.nodes[e.find_id("child").unwrap() as usize].bounds.y, 10);
    });
}

#[test]
fn translation_updates_real_boxes_and_transformed_fixed_containing_blocks() {
    with_engine(|e, _| {
        e.parse(
            include_bytes!("../../../tools/fixtures/translated-layout.html"),
            false,
            entity,
        )
        .unwrap();
        e.set_viewport(400, 200);
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        for (name, rect) in [
            (
                "outer",
                BoxRect {
                    x: 20,
                    y: 30,
                    w: 200,
                    h: 100,
                },
            ),
            (
                "anchor",
                BoxRect {
                    x: 30,
                    y: 35,
                    w: 100,
                    h: 40,
                },
            ),
            (
                "fixed",
                BoxRect {
                    x: 110,
                    y: 40,
                    w: 20,
                    h: 10,
                },
            ),
            (
                "absolute",
                BoxRect {
                    x: 70,
                    y: 35,
                    w: 20,
                    h: 10,
                },
            ),
            (
                "following",
                BoxRect {
                    x: 0,
                    y: 100,
                    w: 200,
                    h: 10,
                },
            ),
            (
                "image",
                BoxRect {
                    x: 3,
                    y: 120,
                    w: 30,
                    h: 20,
                },
            ),
            (
                "identity",
                BoxRect {
                    x: 0,
                    y: 130,
                    w: 100,
                    h: 30,
                },
            ),
            (
                "identity-fixed",
                BoxRect {
                    x: 5,
                    y: 135,
                    w: 10,
                    h: 10,
                },
            ),
            (
                "viewport",
                BoxRect {
                    x: 0,
                    y: 170,
                    w: 10,
                    h: 10,
                },
            ),
        ] {
            assert_eq!(
                e.nodes[e.find_id(name).unwrap() as usize].bounds,
                rect,
                "{name}"
            );
        }
        assert_eq!(e.hit_scrolled(115, 25, 20), e.find_id("fixed"));
        assert_eq!(e.hit_scrolled(6, 120, 20), e.find_id("identity-fixed"));
        assert_eq!(e.hit_scrolled(5, 175, 100), e.find_id("viewport"));
        assert_eq!(e.height, 160);
        let fixed = e.find_id("fixed").unwrap();
        assert!(e.paints[..e.paint_count]
            .iter()
            .filter(|p| p.owner == fixed)
            .all(|p| !p.fixed));
        let viewport = e.find_id("viewport").unwrap();
        assert!(e.paints[..e.paint_count]
            .iter()
            .filter(|p| p.owner == viewport)
            .all(|p| p.fixed));
    });
}

#[test]
fn translation_preserves_original_overflow_and_rejects_unsupported_functions() {
    with_engine(|e, _| {
        e.parse(b"<div style='height:20px;overflow:auto'><div style='height:30px;transform:translateY(-20px);background:red'></div></div>",false,entity).unwrap();
        assert_eq!(
            e.layout(200, Metrics::fixed(advance, height)),
            Err(Error::OverflowSizing),
            "a transform cannot shrink the original scrollable overflow"
        );
        e.parse(b"<div id='box' style='width:100px;height:20px;transform:matrix(1,0,0,1,10,15);background:red'></div><div id='bad' style='width:100px;height:20px;transform:scale(2);background:blue'></div>",false,entity).unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(
            e.nodes[e.find_id("box").unwrap() as usize].bounds,
            BoxRect {
                x: 10,
                y: 15,
                w: 100,
                h: 20
            }
        );
        assert_eq!(e.nodes[e.find_id("bad").unwrap() as usize].bounds.y, 20);
        assert!(e.css_ignored > 0);
        e.parse(b"<div style='width:100px;height:20px;background:red;transform:translateY(40px)'></div>",false,entity).unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.height, 60);
    });
}

#[test]
fn translation_errors_leave_original_paint_and_geometry_consistent() {
    with_engine(|e, _| {
        e.parse(b"<div id='box' style='position:relative;left:10px;width:20px;height:20px;background:red;transform:translate(999999px,0)'></div>",false,entity).unwrap();
        assert_eq!(
            e.layout(200, Metrics::fixed(advance, height)),
            Err(Error::TransformSizing)
        );
        let id = e.find_id("box").unwrap();
        assert_eq!(e.nodes[id as usize].bounds.x, 10);
        assert!(e.paints[..e.paint_count].iter().all(|p| p.rect.x == 10));
        e.parse(b"<div style='width:20px;height:20px;transform:translateX(2147483647px);background:red'></div>",false,entity).unwrap();
        assert_eq!(
            e.layout(200, Metrics::fixed(advance, height)),
            Err(Error::TransformSizing)
        );
        e.parse(b"<div id='box' style='width:100px;height:20px;transform:translate(10px,0);background:red'><a href='a'>x</a></div>",false,entity).unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        let bounds = e.nodes[..e.count]
            .iter()
            .map(|n| n.bounds)
            .collect::<std::vec::Vec<_>>();
        let paints = e.paints[..e.paint_count]
            .iter()
            .map(|p| p.rect)
            .collect::<std::vec::Vec<_>>();
        e.layout_operations = 19_994;
        let id = e.find_id("box").unwrap();
        assert_eq!(e.translate_box(id, 0), Err(Error::LayoutOperations));
        assert_eq!(
            bounds,
            e.nodes[..e.count]
                .iter()
                .map(|n| n.bounds)
                .collect::<std::vec::Vec<_>>()
        );
        assert_eq!(
            paints,
            e.paints[..e.paint_count]
                .iter()
                .map(|p| p.rect)
                .collect::<std::vec::Vec<_>>()
        );
    });
}

#[test]
fn overflow_shorthands_preserve_important_axes_and_relayout_after_mutation() {
    with_engine(|e, _| {
        e.parse(b"<div id='frame' style='width:40px;height:20px;overflow:clip!important;overflow-x:hidden;overflow:invalid visible'><a id='child' href='child' style='display:block;height:30px;background:red'></a></div>",false,entity).unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        let frame = e.find_id("frame").unwrap();
        assert_eq!(e.nodes[frame as usize].style.overflow, [2, 2]);
        assert!(e.css_ignored > 0);
        assert_eq!(e.hit(5, 25), None);
        e.set_style(frame, "overflow-x", "hidden!important")
            .unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(
            e.nodes[frame as usize].style.overflow,
            [1, 1],
            "clip computes to hidden beside a scrollable axis"
        );
        e.set_style(frame, "overflow", "visible!important").unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.hit(5, 25), e.find_id("child"));
        assert_eq!(e.height, 30);
    });
}

#[test]
fn overflow_clips_content_not_own_decoration_and_preserves_visible_axes() {
    with_engine(|e, _| {
        e.parse(
            include_bytes!("../../../tools/fixtures/overflow-layout.html"),
            false,
            entity,
        )
        .unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        let edge = e.find_id("edge").unwrap();
        let frame = e.find_id("frame").unwrap();
        let paint = e.paints[..e.paint_count]
            .iter()
            .find(|p| p.owner == edge)
            .unwrap();
        assert_eq!(
            paint.rect,
            BoxRect {
                x: 48,
                y: 18,
                w: 20,
                h: 20
            }
        );
        assert_eq!(
            e.paint_clip(paint, 0),
            Some(BoxRect {
                x: 4,
                y: 4,
                w: 56,
                h: 16
            })
        );
        assert_eq!(e.hit(49, 19), Some(edge));
        assert_eq!(e.hit(61, 19), None);
        assert_eq!(e.hit(49, 21), None);
        for p in e.paints[..e.paint_count]
            .iter()
            .filter(|p| p.owner == frame)
        {
            assert_eq!(e.paint_clip(p, 0), None);
        }
        assert_eq!(e.nodes[e.find_id("after").unwrap() as usize].bounds.y, 24);
        assert_eq!(
            e.hit(5, 60),
            e.find_id("vertical"),
            "clip visible must not hide vertical overflow"
        );
        assert_eq!(e.height, 62);
    });
}

#[test]
fn partial_overflow_uses_only_known_axes_and_recovers_complete_bounds() {
    with_engine(|e, _| {
        e.parse(b"<div id='frame' style='width:40px;overflow:hidden'><a id='first' href='first' style='display:block;height:20px;background:blue'></a><div id='bad' style='display:grid;grid-template-columns:subgrid'></div></div>",false,entity).unwrap();
        assert_eq!(
            e.layout(200, Metrics::fixed(advance, height)),
            Err(Error::GridSizing)
        );
        assert_eq!(e.hit(5, 5), e.find_id("first"));
        let bad = e.find_id("bad").unwrap();
        e.set_style(bad, "display", "none").unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        let p = e.paints[..e.paint_count]
            .iter()
            .find(|p| p.owner == e.find_id("first").unwrap())
            .unwrap();
        assert_eq!(
            e.paint_clip(p, 0),
            Some(BoxRect {
                x: 0,
                y: 0,
                w: 40,
                h: 20
            })
        );
    });
}

#[test]
fn overflow_respects_positioned_containing_blocks_and_viewport_fixed_escape() {
    with_engine(|e, _| {
        e.parse(b"<div style='position:relative;width:100px;height:50px'><div style='width:40px;height:20px;overflow:hidden'><a id='absolute' href='absolute' style='position:absolute;left:80px;top:0;width:20px;height:20px;background:blue'></a><a id='fixed' href='fixed' style='position:fixed;left:0;top:80px;width:20px;height:20px;background:red'></a></div></div>",false,entity).unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(
            e.hit(85, 5),
            e.find_id("absolute"),
            "a static overflow box is below the absolute containing block"
        );
        assert_eq!(e.hit_scrolled(5, 85, 40), e.find_id("fixed"));
    });
}

#[test]
fn auto_overflow_is_supported_without_scrolling_but_real_scroll_requests_diagnose() {
    with_engine(|e, _| {
        e.parse(b"<div id='frame' style='width:40px;height:20px;overflow:auto'><div id='child' style='height:10px'></div></div>",false,entity).unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        let child = e.find_id("child").unwrap();
        e.set_style(child, "height", "30px").unwrap();
        assert_eq!(
            e.layout(200, Metrics::fixed(advance, height)),
            Err(Error::OverflowSizing),
            "unpainted boxes can require a real scrollbar"
        );
        assert_eq!(e.layout_error_node, e.find_id("frame").unwrap());
        let frame = e.find_id("frame").unwrap();
        e.set_style(frame, "overflow", "hidden").unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(
            e.height, 20,
            "clipped descendants must not extend document scrolling"
        );
        e.set_style(frame, "overflow", "scroll").unwrap();
        assert_eq!(
            e.layout(200, Metrics::fixed(advance, height)),
            Err(Error::OverflowSizing)
        );
    });
}

#[test]
fn root_vertical_overflow_uses_document_scrolling_without_erasing_offscreen_content() {
    with_engine(|e, _| {
        for source in [
            "<html style='height:100%;overflow-x:hidden;overflow-y:scroll'><body><div style='height:600px;background:red'></div><a id='bottom' href='/end'>End</a></body></html>",
            "<html><body style='height:200px;overflow-y:auto'><div style='height:600px;background:red'></div><a id='bottom' href='/end'>End</a></body></html>",
        ] {
            e.parse(source.as_bytes(), false, entity).unwrap();
            e.viewport_height = 200;
            e.layout(300, Metrics::fixed(advance, height)).unwrap();
            assert!(e.height >= 600);
            let bottom = e.find_id("bottom").unwrap();
            let paint = e.paints[..e.paint_count].iter().find(|p| p.node == bottom && p.text.len > 0).unwrap();
            assert!(e.paint_clip(paint, 0).is_none_or(|clip| clip.y + clip.h > 600));
            assert_eq!(e.hit_scrolled(paint.rect.x + 1, paint.rect.y - 550 + 1, 550), Some(bottom));
        }
        e.parse(b"<html style='overflow-x:scroll'><body><p>Horizontal viewport scrolling</p></body></html>", false, entity).unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
    });
}

#[test]
fn horizontal_viewport_scrolling_preserves_extents_clips_and_fixed_hit_targets() {
    with_engine(|e, _| {
        let source = std::format!("<!doctype html><html style='overflow-y:scroll'><body><div style='height:40px'></div><a id='wide' href='/wide' style='white-space:nowrap'>{}</a><div id='frame' style='width:50px;height:30px;overflow:hidden'><a id='clipped' href='/clipped' style='white-space:nowrap'>{}</a></div><a id='fixed' href='/fixed' style='position:fixed;left:5px;top:5px'>F</a><div style='position:fixed;left:90000px;width:20px;height:20px;background:red'></div></body></html>",
            "Wide ".repeat(40), "Hidden ".repeat(40));
        e.parse(source.as_bytes(), false, entity).unwrap();
        e.set_viewport(200, 200);
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        assert!(e.content_width > 400 && e.content_width < 90000, "extent={}", e.content_width);
        e.set_scroll_x(120);
        let wide = e.find_id("wide").unwrap();
        let paint = e.paints[..e.paint_count].iter().find(|p| p.node == wide).unwrap();
        assert_eq!(e.hit_scrolled(10, paint.rect.y + 1, 0), Some(wide));
        assert_eq!(e.hit_scrolled(6, 6, 0), e.find_id("fixed"));
        let clipped = e.find_id("clipped").unwrap();
        let paint = e.paints[..e.paint_count].iter().find(|p| p.node == clipped).unwrap();
        let clip = e.paint_clip(paint, 0).unwrap();
        assert_eq!(clip.x, e.nodes[e.find_id("frame").unwrap() as usize].bounds.x - 120);
        assert_eq!(clip.w, 50);
        let extent = e.content_width;
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.content_width, extent);
        assert_eq!(e.scroll_x, 120);
        e.set_scroll_x(i32::MAX);
        assert_eq!(e.scroll_x, extent - 200);
        e.parse(b"<p>New document</p>", false, entity).unwrap();
        assert_eq!(e.scroll_x, 0);
    });
}

#[test]
fn scrollable_overflow_removes_automatic_minima_but_clip_keeps_them() {
    for display in ["flex", "grid;grid-template-columns:1fr"] {
        for (overflow, width) in [("hidden", 30), ("clip", 80)] {
            with_engine(|e, _| {
                let page=std::format!("<div style='display:{display};width:30px;font-size:14px'><a id='item' href='item' style='display:block;overflow:{overflow}'>abcdefghij</a></div>");
                e.parse(page.as_bytes(), false, entity).unwrap();
                e.layout(200, Metrics::fixed(advance, height)).unwrap();
                assert_eq!(
                    e.nodes[e.find_id("item").unwrap() as usize].bounds.w,
                    width,
                    "{display}/{overflow}"
                );
            });
        }
    }
}

#[test]
fn definite_intrinsic_extents_do_not_repeat_internal_formatting() {
    with_engine(|e, _| {
        let page = std::format!(
            "<div id='box' style='display:flex;width:100px;height:20px'><div>{}</div></div>",
            "<span>content </span>".repeat(30)
        );
        e.parse(page.as_bytes(), false, entity).unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        assert!(
            e.paints[..e.paint_count]
                .iter()
                .filter(|p| p.text.len != 0)
                .count()
                >= 30,
            "the real pass must retain all text"
        );
        let id = e.find_id("box").unwrap();
        let before = e.layout_work().0;
        let rect = e
            .flex_measure(id, 200, 3, Metrics::fixed(advance, height), 1)
            .unwrap();
        assert_eq!((rect.w, rect.h), (100, 20));
        assert!(
            e.layout_work().0 - before <= 4,
            "known box measurements must not revisit thirty text runs"
        );
    });
}

#[test]
fn deep_stacking_uses_real_context_ancestry_without_wider_paint_keys() {
    with_engine(|e, _| {
        let mut page = std::string::String::new();
        for _ in 0..8 {
            page.push_str("<div style='position:relative;z-index:1;width:100px;height:30px'>");
        }
        page.push_str("<a id='high' href='high' style='position:absolute;z-index:9;left:0;top:0;width:100px;height:30px;background:red'></a><a id='low' href='low' style='position:absolute;z-index:3;left:0;top:0;width:100px;height:30px;background:blue'></a>");
        for _ in 0..8 {
            page.push_str("</div>");
        }
        page.push_str("<a id='outside' href='outside' style='position:fixed;z-index:2;left:0;top:0;width:100px;height:30px;background:yellow'></a>");
        e.parse(page.as_bytes(), false, entity).unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(
            e.hit(5, 5),
            e.find_id("outside"),
            "deep positive children cannot escape an outer context"
        );
        let outside = e.find_id("outside").unwrap();
        e.set_style(outside, "display", "none").unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(
            e.hit(5, 5),
            e.find_id("high"),
            "deep sibling ordering is z-index, not DOM order"
        );
    });
}

#[test]
fn static_flex_and_grid_items_isolate_z_index_and_keep_click_order() {
    for display in ["flex", "grid;grid-template-columns:100px"] {
        with_engine(|e, _| {
            let page = std::format!("<div style='position:relative;display:{display};width:100px;height:30px'><a id='cta' href='cta' style='display:grid;width:100px;height:30px;z-index:3;background:red'>cta</a><a id='image' href='image' style='position:absolute;left:0;top:0;width:100px;height:30px;background:blue'></a></div>");
            e.parse(page.as_bytes(), false, entity).unwrap();
            e.layout(200, Metrics::fixed(advance, height)).unwrap();
            let cta = e.find_id("cta").unwrap();
            let image = e.find_id("image").unwrap();
            let first_image = e.paints[..e.paint_count]
                .iter()
                .position(|p| p.owner == image)
                .unwrap();
            let first_cta = e.paints[..e.paint_count]
                .iter()
                .position(|p| p.owner == cta)
                .unwrap();
            assert!(first_image < first_cta);
            assert_eq!(e.hit(5, 5), Some(cta));
        });
    }
    with_engine(|e, _| {
        e.parse(b"<div style='position:relative;width:100px;height:30px'><a id='cta' href='cta' style='display:block;width:100px;height:30px;z-index:3;background:red'></a><a id='image' href='image' style='position:absolute;left:0;top:0;width:100px;height:30px;background:blue'></a></div>",false,entity).unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(
            e.hit(5, 5),
            e.find_id("image"),
            "a static ordinary block must not acquire an item stacking context"
        );
    });
}

#[test]
fn arrow_functions_return_expressions_blocks_and_captured_lexical_values() {
    with_engine(|e, v| {
        script(
            e,
            v,
            br#"
            let base=3;
            const single=x=>x+base;
            const sum=(a,b)=>{let result=a+b;return result;};
            const empty=()=>{};
            const object=x=>({value:x});
            const outer=x=>y=>x+y+base;
            const kept=outer(4);
            base=5;
            if(single(2)!==7||sum(2,4)!==6||empty()!==undefined){missing();}
            if(object(9).value!==9||kept(6)!==15){missing();}
            if(((x)=>x*2)(3)!==6||((x,y,)=>x+y)(1,2)!==3){missing();}
            if((1+2)*3!==9){missing();}
            const async=async=>async+1;
            if(async(2)!==3){missing();}
            const block=x=>{const nested=y=>x+y;return nested;};
            const retained=block(7);
            if(retained(2)!==9){missing();}
            const newline=()=>{return
                missing();
            };
            if(newline()!==undefined){missing();}
            const continued=x=>
                x+1;
            if(continued(4)!==5){missing();}
        "#,
        )
        .unwrap();
    });
}

#[test]
fn arrow_syntax_and_unsupported_lexical_forms_fail_before_effects_and_recover() {
    with_engine(|e, v| {
        e.parse_markup(b"<p id='out'>original</p>", false, entity)
            .unwrap();
        for (source, expected) in [
            ("const f=x\n=>x;", js::Error::Syntax),
            ("const f=(x)/*\n*/=>x;", js::Error::Syntax),
            ("const f=(x,x)=>x;", js::Error::Syntax),
            ("const f=({x})=>x;", js::Error::Unsupported),
            ("const f=([x])=>x;", js::Error::Unsupported),
            ("const f=(...x)=>x;", js::Error::Unsupported),
            ("const f=()=>this.value;", js::Error::Unsupported),
            ("const f=()=>super.value;", js::Error::Unsupported),
            ("const f=async x=>x;", js::Error::Unsupported),
            ("const f=async(x)=>x;", js::Error::Unsupported),
            ("const f=true||x=>x;", js::Error::Syntax),
            ("const f=x=>{}(1);", js::Error::Syntax),
            ("const f=x=>;", js::Error::Syntax),
            ("const f=(x,,)=>x;", js::Error::Syntax),
        ] {
            let source = std::format!("document.getElementById('out').textContent='bad';{source}");
            assert_eq!(script(e, v, source.as_bytes()), Err(expected), "{source}");
            script(
                e,
                v,
                b"if(document.getElementById('out').textContent!=='original'){missing();}",
            )
            .unwrap();
        }
        let nested = std::format!("const too_deep={}1;", "x=>".repeat(40));
        assert_eq!(script(e, v, nested.as_bytes()), Err(js::Error::Recursion));
        let exhausted = std::format!(
            "document.getElementById('out').textContent='bad';{}",
            "(()=>0);".repeat(js::ASTS)
        );
        assert_eq!(script(e, v, exhausted.as_bytes()), Err(js::Error::Ast));
        script(
            e,
            v,
            b"if(document.getElementById('out').textContent!=='original'){missing();}",
        )
        .unwrap();
        script(e, v, b"const ok=x=>x+1;if(ok(2)!==3){missing();}").unwrap();
        assert_eq!(
            script(e, v, b"const recur=()=>recur();recur();"),
            Err(js::Error::Recursion)
        );
        script(e, v, b"if(ok(3)!==4){missing();}").unwrap();
    });
}

#[test]
fn arrow_module_exports_capture_live_imports_and_retain_original_source_spans() {
    with_engine(|e, v| {
        v.prepare_module(
            e,
            "http://test/value.js",
            b"export let value=2;export const change=x=>{value=x;};",
        )
        .unwrap();
        let root = v.prepare_module(e, "http://test/arrows.js", b"import {value,change} from './value.js';export const read=()=>value;export const factory=x=>y=>x+y+value;const kept=factory(3);change(5);if(read()!==5||kept(4)!==12){missing();}").unwrap();
        resolve_test_modules(e, v);
        v.link_module_graph(e, root).unwrap();
        v.evaluate_module(e, root).unwrap();
        let consumer = v.prepare_module(e, "http://test/consumer.js", b"import {read,factory} from './arrows.js';if(read()!==5||factory(1)(2)!==8){missing();}").unwrap();
        resolve_test_modules(e, v);
        v.link_module_graph(e, consumer).unwrap();
        v.evaluate_module(e, consumer).unwrap();
    });
}

#[test]
fn arrow_callbacks_preserve_event_identity_cancellation_timers_and_reset_roots() {
    with_engine(|e, v| {
        e.parse_markup(
            b"<p id='out'>original</p><a id='go' href='/never'>go</a>",
            false,
            entity,
        )
        .unwrap();
        script(
            e,
            v,
            br#"
            let frames=0;
            const draw=time=>{let local=frames;frames=local+1;requestAnimationFrame(draw);};
            requestAnimationFrame(draw);
            const out=document.getElementById('out');
            const go=document.getElementById('go');
            const install=n=>{const captured=n;go.onclick=target=>{
                if(target!==go){missing();}
                out.textContent='Arrow '+captured;return false;
            };};
            install(7);
            const listener=event=>{if(!event.defaultPrevented||event.target!==go){missing();}};
            go.addEventListener('click',listener);
            const cancelled=setTimeout(()=>{out.textContent='bad';},0);
            clearTimeout(cancelled);
            setTimeout(()=>{out.textContent='Timer';},0);
        "#,
        )
        .unwrap();
        v.pump(e, 0).unwrap();
        script(e, v, b"if(out.textContent!=='Timer'){missing();}").unwrap();
        for frame in 1..=1000 {
            v.pump(e, frame * 16).unwrap();
        }
        let go = e.find_id("go").unwrap();
        v.callback_event(e, e.nodes[go as usize].callback, go)
            .unwrap();
        script(
            e,
            v,
            b"if(out.textContent!=='Arrow 7'||frames!==1000){missing();}",
        )
        .unwrap();
        v.reset();
        e.parse_markup(b"<p id='out'>fresh</p>", false, entity)
            .unwrap();
        v.pump(e, 16016).unwrap();
        script(
            e,
            v,
            b"if(document.getElementById('out').textContent!=='fresh'){missing();}",
        )
        .unwrap();
        assert_eq!(script(e, v, b"draw;"), Err(js::Error::Reference));
    });
}

#[test]
fn timer_entry_clock_synchronization_preserves_relative_delays_and_turn_cutoff() {
    with_engine(|e, v| {
        v.set_clock(1000).unwrap();
        script(
            e,
            v,
            b"let count=0;setTimeout(()=>{count++;setTimeout(()=>count++,5);},10);",
        )
        .unwrap();
        v.pump(e, 1009).unwrap();
        script(e, v, b"if(count!==0){missing();}").unwrap();
        v.pump(e, 1010).unwrap();
        script(e, v, b"if(count!==1){missing();}").unwrap();
        v.pump(e, 1014).unwrap();
        script(e, v, b"if(count!==1){missing();}").unwrap();
        v.pump(e, 1015).unwrap();
        script(e, v, b"if(count!==2){missing();}").unwrap();
        assert_eq!(v.set_clock(1014), Err(js::Error::Arithmetic));
        v.set_clock(2000).unwrap();
        script(e, v, b"setTimeout(()=>count++,10);").unwrap();
        v.pump(e, 2009).unwrap();
        script(e, v, b"if(count!==2){missing();}").unwrap();
        v.reset();
        v.set_clock(3000).unwrap();
        v.pump(e, 4000).unwrap();
        assert_eq!(script(e, v, b"count;"), Err(js::Error::Reference));
    });
}

#[test]
fn noscript_respects_explicit_scripting_mode_before_any_execution() {
    let html = b"<p id='live'>Live</p><NoScript><p id='fallback'>Fallback &amp; text</p><img src='/fallback.png'><script src='/fallback.js'></script></NoScript><script>class Unsupported {}</script>";
    with_engine(|e, v| {
        e.set_scripting(true);
        e.parse(html, false, entity).unwrap();
        assert!(e.find_id("live").is_some());
        assert!(e.find_id("fallback").is_none());
        assert!(!e.nodes[..e.count].iter().any(|n| e.text(n.tag) == "img"));
        let raw = e.nodes[..e.count]
            .iter()
            .find(|n| e.text(n.tag) == "noscript")
            .unwrap();
        assert!(e.text(raw.text).contains("Fallback &amp; text"));
        assert_eq!(raw.first, NONE);
        assert_eq!(e.external_omitted, 0);
        assert_eq!(
            script(e, v, b"class Unsupported {}"),
            Err(js::Error::Unsupported)
        );
        assert!(e.find_id("fallback").is_none());
        e.parse(html, false, entity).unwrap();
        assert!(e.find_id("fallback").is_none());
        e.set_scripting(false);
        e.parse(html, false, entity).unwrap();
        assert!(e.find_id("fallback").is_some());
        assert!(e.nodes[..e.count].iter().any(|n| e.text(n.tag) == "img"));
        assert_eq!(e.external_omitted, 1);
    });
}
fn resolve_test_modules(e: &Engine<'_>, v: &mut js::Vm<'_>) {
    for module in 0..v.module_len() {
        let mut after = NONE;
        while let Some((import, specifier)) = v.next_module_import(module as u16, after) {
            let filename = e.text(specifier).trim_start_matches("./");
            let target = (0..v.module_len())
                .find(|&id| e.text(v.module_url(id as u16)).ends_with(filename))
                .unwrap();
            v.resolve_module_import(import, target as u16).unwrap();
            after = import;
        }
    }
}
#[test]
fn modules_link_live_aliases_isolate_bindings_and_evaluate_dependencies_once() {
    with_engine(|e, v| {
        e.parse_markup(
            b"<p id='out'>original</p><button id='go'>go</button>",
            false,
            entity,
        )
        .unwrap();
        script(e, v, b"let effects=0;").unwrap();
        v.prepare_module(
            e,
            "http://test/counter.js",
            b"export let count=0;export function increment(){count++;}",
        )
        .unwrap();
        v.prepare_module(e, "http://test/side.js", b"effects++;")
            .unwrap();
        let root = v.prepare_module(e, "http://test/main.js", b"import {count as current,increment} from './counter.js';import './side.js';const count=99;document.getElementById('out').textContent='Count '+current;document.getElementById('go').addEventListener('click',function(){increment();document.getElementById('out').textContent='Count '+current;});export {current as observed};").unwrap();
        resolve_test_modules(e, v);
        v.link_module_graph(e, root).unwrap();
        v.evaluate_module(e, root).unwrap();
        let go = e.find_id("go").unwrap();
        v.callback_event(e, e.nodes[go as usize].callback, go)
            .unwrap();
        v.evaluate_module(e, root).unwrap();
        script(
            e,
            v,
            b"if(effects!==1||document.getElementById('out').textContent!=='Count 1'){missing();}",
        )
        .unwrap();
        assert_eq!(script(e, v, b"current;"), Err(js::Error::Reference));
        assert_eq!(script(e, v, b"count;"), Err(js::Error::Reference));
        let consumer = v
            .prepare_module(
                e,
                "http://test/consumer.js",
                b"import {observed as live} from './main.js';if(live!==1){missing();}",
            )
            .unwrap();
        resolve_test_modules(e, v);
        v.link_module_graph(e, consumer).unwrap();
        v.evaluate_module(e, consumer).unwrap();
    });
}
#[test]
fn module_cycles_hoist_functions_and_enforce_lexical_tdz() {
    with_engine(|e, v| {
        let a = v.prepare_module(e, "http://test/a.js", b"import {b} from './b.js';export function initial(){return 2;}export const a=b+1;if(a!==4){missing();}").unwrap();
        v.prepare_module(
            e,
            "http://test/b.js",
            b"import {initial} from './a.js';export const b=initial()+1;",
        )
        .unwrap();
        resolve_test_modules(e, v);
        v.link_module_graph(e, a).unwrap();
        v.evaluate_module(e, a).unwrap();
        let tdz = v
            .prepare_module(e, "http://test/tdz.js", b"let value=value;")
            .unwrap();
        v.link_module_graph(e, tdz).unwrap();
        assert_eq!(v.evaluate_module(e, tdz), Err(js::Error::Reference));
        assert_eq!(v.evaluate_module(e, tdz), Err(js::Error::Reference));
    });
}
#[test]
fn module_link_errors_precede_effects_and_imports_are_read_only() {
    with_engine(|e, v| {
        e.parse_markup(b"<p id='out'>original</p>", false, entity)
            .unwrap();
        v.prepare_module(e, "http://test/value.js", b"export let value=7;")
            .unwrap();
        let bad = v.prepare_module(e, "http://test/bad.js", b"import {absent} from './value.js';document.getElementById('out').textContent='bad';").unwrap();
        resolve_test_modules(e, v);
        assert_eq!(v.link_module_graph(e, bad), Err(js::Error::Reference));
        script(
            e,
            v,
            b"if(document.getElementById('out').textContent!=='original'){missing();}",
        )
        .unwrap();
        let duplicate = v
            .prepare_module(
                e,
                "http://test/duplicate.js",
                b"document.getElementById('out').textContent='bad';const x=1;const x=2;",
            )
            .unwrap();
        assert_eq!(v.link_module_graph(e, duplicate), Err(js::Error::Syntax));
        let readonly = v
            .prepare_module(
                e,
                "http://test/readonly.js",
                b"import {value} from './value.js';value=0;",
            )
            .unwrap();
        resolve_test_modules(e, v);
        v.link_module_graph(e, readonly).unwrap();
        assert_eq!(v.evaluate_module(e, readonly), Err(js::Error::Type));
        let used = e.used;
        assert_eq!(
            v.prepare_module(
                e,
                "http://test/class.js",
                b"document.getElementById('out').textContent='bad';class Unsupported{}"
            ),
            Err(Error::JavaScript(js::Error::Unsupported))
        );
        assert_eq!(e.used, used);
        script(
            e,
            v,
            b"if(document.getElementById('out').textContent!=='original'){missing();}",
        )
        .unwrap();
        v.reset();
        assert_eq!(v.module_len(), 0);
    });
}
#[test]
fn dom_queries_attributes_class_tokens_and_static_iteration_are_functional() {
    with_dom(|e, v| {
        e.parse_markup(b"<div id='menu' class='closed'><button id='go' data-state='idle'>go</button><span class='item'>one</span><span class='item'>two</span></div><span class='item'>outside</span>", false, entity).unwrap();
        script(e, v, b"const menu=document.getElementById('menu');const go=menu.querySelector('#go');const items=menu.querySelectorAll('.item');if(items.length!==2||go.closest('#menu')!==menu||!go.matches('button')){missing();}let total=0;items.forEach(function(item,index,list){total+=index+1;if(list!==items){missing();}});if(total!==3){missing();}menu.classList.remove('closed');menu.classList.add('open','open');if(menu.className!=='open'||!menu.classList.contains('open')){missing();}if(menu.classList.toggle('open',false)!==false||menu.classList.contains('open')){missing();}go.setAttribute('aria-expanded','true');if(go.getAttribute('aria-expanded')!=='true'||!go.hasAttribute('data-state')){missing();}go.removeAttribute('data-state');if(go.getAttribute('data-state')!==null){missing();}").unwrap();
        assert_eq!(
            script(e, v, b"items.push(go);"),
            Err(js::Error::Unsupported)
        );
        assert_eq!(script(e, v, b"items[0]=go;"), Err(js::Error::Type));
        assert_eq!(
            script(e, v, b"menu.classList.add('safe','invalid token');"),
            Err(js::Error::Dom)
        );
        script(e, v, b"if(menu.classList.contains('safe')){missing();}").unwrap();
    });
}
#[test]
fn delegated_clicks_bubble_cancel_defaults_and_preserve_retained_event_state() {
    with_dom(|e, v| {
        e.parse_markup(
            b"<div id='menu'><button id='go'>go</button></div>",
            false,
            entity,
        )
        .unwrap();
        script(e, v, b"let order='';let saved;const go=document.getElementById('go');go.addEventListener('click',function(event){saved=event;if(order.length<4){order+='t';}event.preventDefault();});document.getElementById('menu').addEventListener('click',function(event){if(event.target!==go||event.currentTarget.id!=='menu'){missing();}if(order.length<4){order+='p';}event.stopPropagation();});document.addEventListener('click',function(){order+='d';});").unwrap();
        let go = e.find_id("go").unwrap();
        assert!(v
            .callback_event(e, e.nodes[go as usize].callback, go)
            .unwrap());
        script(
            e,
            v,
            b"if(order!=='tp'||saved.currentTarget!==null||!saved.defaultPrevented){missing();}",
        )
        .unwrap();
        for _ in 0..1000 {
            v.callback_event(e, e.nodes[go as usize].callback, go)
                .unwrap();
        }
        script(
            e,
            v,
            b"if(saved.currentTarget!==null||!saved.defaultPrevented){missing();}",
        )
        .unwrap();
        v.reset();
        e.parse_markup(b"<button id='go'>new</button>", false, entity)
            .unwrap();
        assert!(!v.callback_event(e, NONE, e.find_id("go").unwrap()).unwrap());
    });
}
#[test]
fn intrinsic_row_uses_min_content_constraint_and_keeps_definite_children() {
    with_engine(|e, _| {
        e.parse(
            include_bytes!("../../../tools/fixtures/intrinsic-row.html"),
            false,
            entity,
        )
        .unwrap();
        e.layout(
            200,
            Metrics::fixed(|_| 6, |_| 12),
        )
        .unwrap();
        for (name, rect) in [
            (
                "row",
                BoxRect {
                    x: 0,
                    y: 0,
                    w: 30,
                    h: 48,
                },
            ),
            (
                "column",
                BoxRect {
                    x: 0,
                    y: 0,
                    w: 30,
                    h: 48,
                },
            ),
            (
                "fit",
                BoxRect {
                    x: 0,
                    y: 48,
                    w: 100,
                    h: 20,
                },
            ),
            (
                "a",
                BoxRect {
                    x: 0,
                    y: 48,
                    w: 40,
                    h: 20,
                },
            ),
            (
                "b",
                BoxRect {
                    x: 40,
                    y: 48,
                    w: 60,
                    h: 20,
                },
            ),
        ] {
            assert_eq!(
                e.nodes[e.find_id(name).unwrap() as usize].bounds,
                rect,
                "{name}"
            );
        }
    });
    with_engine(|e, _| {
        e.parse(b"<div style='display:flex;width:100px;height:20px'><div id='bad' style='display:grid;width:100px;height:20px;grid-template-columns:subgrid'></div></div>",false,entity).unwrap();
        assert_eq!(
            e.layout(200, Metrics::fixed(advance, height)),
            Err(Error::GridSizing)
        );
        assert_eq!(e.layout_error_node,e.find_id("bad").unwrap(),"definite-size optimization must still perform real layout and report unsupported children");
    });
}

#[test]
fn associative_cache_reuses_alternating_modes_widths_and_exact_resolved_heights() {
    let mut nodes = vec![Node::EMPTY; 32];
    let mut rules = vec![Rule::EMPTY; 32];
    let mut paints = vec![Paint::EMPTY; 64];
    let mut strings = vec![0; 4096];
    let mut cache = vec![IntrinsicCache::EMPTY; 32];
    let mut e = Engine::new(&mut nodes, &mut rules, &mut paints, &mut strings)
        .with_intrinsic_cache(&mut cache);
    e.parse(b"<div id='parent'><div id='box' style='width:100px;height:100%'>aa bb cc dd</div><div id='words'>aa bb cc dd</div></div>",false,entity).unwrap();
    e.layout(200, Metrics::fixed(advance, height)).unwrap();
    let words = e.find_id("words").unwrap();
    for (mode, width) in [(1, 16384), (2, 1), (3, 32)] {
        e.flex_measure(words, width, mode, Metrics::fixed(advance, height), 1)
            .unwrap();
    }
    for (mode, width) in [(1, 16384), (2, 1), (3, 32), (1, 16384), (2, 1), (3, 32)] {
        let hits = e.intrinsic_cache_hits;
        e.flex_measure(words, width, mode, Metrics::fixed(advance, height), 1)
            .unwrap();
        assert_eq!(
            e.intrinsic_cache_hits,
            hits + 1,
            "exact three-key working set must not evict another mode"
        );
    }
    let parent = e.find_id("parent").unwrap();
    let child = e.find_id("box").unwrap();
    let natural = e
        .flex_measure(child, 100, 3, Metrics::fixed(advance, height), 1)
        .unwrap()
        .h;
    assert!(natural > 0);
    for h in [0, 80] {
        e.nodes[parent as usize].style.height = Some(h);
        let hits = e.intrinsic_cache_hits;
        assert_eq!(
            e.flex_measure(child, 100, 3, Metrics::fixed(advance, height), 1)
                .unwrap()
                .h,
            h
        );
        assert_eq!(e.intrinsic_cache_hits, hits);
    }
    e.nodes[child as usize].style.height = Some(80);
    let hits = e.intrinsic_cache_hits;
    assert_eq!(
        e.flex_measure(child, 100, 3, Metrics::fixed(advance, height), 1)
            .unwrap()
            .h,
        80
    );
    assert_eq!(
        e.intrinsic_cache_hits,
        hits + 1,
        "equivalent resolved percentage and definite size share an exact key"
    );
}

type MeasurementTrace = (u16, u8, i32, Option<i32>, Option<i32>, bool, bool, usize);
static MEASUREMENT_TRACE: std::sync::Mutex<std::vec::Vec<MeasurementTrace>> =
    std::sync::Mutex::new(std::vec::Vec::new());

pub(super) fn trace_measurement(record: MeasurementTrace) {
    if std::env::var_os("MINIK_LAYOUT_TRACE").is_some() {
        let mut records = MEASUREMENT_TRACE.lock().unwrap();
        assert!(records.len() < 20_001);
        records.push(record);
    }
}

fn print_measurement_trace(e: &Engine<'_>) {
    let records = MEASUREMENT_TRACE.lock().unwrap();
    let mut groups = std::collections::HashMap::new();
    for &(id, mode, width, specified_width, specified_height, eligible, hit, cost) in records.iter()
    {
        let entry = groups
            .entry((id, mode, width, specified_width, specified_height, eligible))
            .or_insert((0usize, 0usize, 0usize));
        entry.0 += 1;
        entry.1 += usize::from(hit);
        entry.2 += cost;
    }
    let mut groups: std::vec::Vec<_> = groups.into_iter().collect();
    groups.sort_by_key(|(_, (_, _, cost))| std::cmp::Reverse(*cost));
    for ((id, mode, width, sw, sh, eligible), (calls, hits, cost)) in groups.into_iter().take(40) {
        let node = e.nodes[id as usize];
        std::println!("measure node={id} mode={mode} width={width} specified={sw:?}/{sh:?} eligible={eligible} calls={calls} hits={hits} nested_cost={cost} class={} margin={:?} height_value={} vertical={:?}",e.text(node.class),node.style.margin,e.text(node.style.height_value),[e.text(node.style.inset[0]),e.text(node.style.inset[2])]);
    }
}

#[test]
fn partial_layout_preserves_stacking_and_extent_without_hiding_the_error() {
    with_engine(|e, _| {
        e.parse(b"<div id='high' style='position:relative;z-index:3;height:10px;background:red'></div><div id='low' style='position:relative;z-index:1;height:10px;background:blue'></div><div id='bad' style='display:grid;grid-template-columns:subgrid'></div>",false,entity).unwrap();
        assert_eq!(
            e.layout(200, Metrics::fixed(advance, height)),
            Err(Error::GridSizing)
        );
        let high = e.find_id("high").unwrap();
        let low = e.find_id("low").unwrap();
        let owners: std::vec::Vec<_> = e.paints[..e.paint_count]
            .iter()
            .filter(|p| p.owner == high || p.owner == low)
            .map(|p| p.owner)
            .collect();
        assert_eq!(owners, vec![low, high]);
        assert_eq!(e.height, 20);
        assert_eq!(e.layout_error_node, e.find_id("bad").unwrap());
    });
}

#[test]
fn modules_reject_strict_binding_names_before_source_or_effects_admission() {
    with_engine(|e, v| {
        e.parse(b"<p id='out'>Safe</p>", false, entity).unwrap();
        for source in [
            b"document.getElementById('out').textContent='bad';export let true=1;".as_slice(),
            b"export function f(arguments){return arguments;}",
            b"import {value as await} from './dep.js';",
            b"export let eval=1;",
        ] {
            let used = e.used;
            assert_eq!(
                v.prepare_module(e, "https://test.invalid/strict.js", source),
                Err(Error::JavaScript(js::Error::Syntax))
            );
            assert_eq!(e.used, used);
            assert_eq!(v.module_len(), 0);
        }
        script(
            e,
            v,
            b"if(document.getElementById('out').textContent!=='Safe'){missing();}",
        )
        .unwrap();
    });
}

#[test]
fn module_loop_lexicals_preserve_tdz_and_invalid_statement_declarations_have_no_effects() {
    with_engine(|e, v| {
        e.parse(b"<p id='out'>Safe</p>", false, entity).unwrap();
        let root = v
            .prepare_module(
                e,
                "https://test.invalid/invalid.js",
                b"document.getElementById('out').textContent='bad';if(true)let wrong=1;",
            )
            .unwrap();
        assert_eq!(v.link_module_graph(e, root), Err(js::Error::Syntax));
        script(
            e,
            v,
            b"if(document.getElementById('out').textContent!=='Safe'){missing();}",
        )
        .unwrap();
        let root = v
            .prepare_module(
                e,
                "https://test.invalid/loop.js",
                b"let index=1;for(let index=index;false;index++){missing();}",
            )
            .unwrap();
        v.link_module_graph(e, root).unwrap();
        assert_eq!(v.evaluate_module(e, root), Err(js::Error::Reference));
    });
}

#[test]
fn module_function_expressions_are_not_hoisted_across_cycles() {
    with_engine(|e, v| {
        let root = v
            .prepare_module(
                e,
                "https://test.invalid/a.js",
                b"import {answer} from './b.js';export const value=function(){return 7;};",
            )
            .unwrap();
        v.prepare_module(
            e,
            "https://test.invalid/b.js",
            b"import {value} from './a.js';export let answer=value();",
        )
        .unwrap();
        resolve_test_modules(e, v);
        v.link_module_graph(e, root).unwrap();
        assert_eq!(v.evaluate_module(e, root), Err(js::Error::Reference));
    });
}

#[test]
fn dom_selector_lists_are_static_and_unsupported_selectors_report_errors() {
    with_dom(|e, v| {
        e.parse(
            b"<div id='box' class='old old'><button id='a'>Text</button><a id='b'>Text</a></div>",
            false,
            entity,
        )
        .unwrap();
        script(e, v, b"const box=document.getElementById('box');let items=box.querySelectorAll('button, a');if(items.length!==2||items[0].id!=='a'||items[1].id!=='b'){missing();}box.classList.add('new','new');if(box.className!=='old new'){missing();}").unwrap();
        script(
            e,
            v,
            b"if(box.querySelectorAll('*').length!==2){missing();}",
        )
        .unwrap();
        assert_eq!(
            script(e, v, b"document.querySelector(':hover');"),
            Err(js::Error::Unsupported)
        );
        assert_eq!(
            script(e, v, b"box.matches(':not(.old)');"),
            Err(js::Error::Unsupported)
        );
        for source in [
            b"box.querySelector('.');".as_slice(),
            b"box.querySelector('#');",
            b"box.matches('**');",
        ] {
            assert_eq!(script(e, v, source), Err(js::Error::Unsupported));
        }
        script(
            e,
            v,
            b"if(box.querySelector('missing')!==null||items.length!==2){missing();}",
        )
        .unwrap();
    });
}

#[test]
fn dom_reflected_properties_preserve_attribute_presence_case_and_removal() {
    with_dom(|e, v| {
        e.parse(b"<div id='old' class='old'></div>", false, entity)
            .unwrap();
        script(e, v, b"const node=document.getElementById('old');node.id='new';node.className='changed';if(node.getAttribute('ID')!=='new'||node.getAttribute('CLASS')!=='changed'){missing();}const empty=document.createElement('div');empty.id='';if(!empty.hasAttribute('id')||empty.getAttribute('id')!==''){missing();}empty.removeAttribute('ID');if(empty.hasAttribute('id')){missing();}").unwrap();
    });
}

#[test]
fn unsupported_dynamic_resources_and_string_handlers_fail_before_attachment_or_mutation() {
    with_dom(|e, v| {
        e.parse(
            b"<div id='box'></div><video id='video' src='original.mpg'></video>",
            false,
            entity,
        )
        .unwrap();
        script(e, v, b"const box=document.getElementById('box');const dynamic=document.createElement('script');const video=document.getElementById('video');").unwrap();
        assert_eq!(
            script(e, v, b"box.appendChild(dynamic);"),
            Err(js::Error::Unsupported)
        );
        assert_eq!(
            script(e, v, b"box.setAttribute('onclick','missing()');"),
            Err(js::Error::Unsupported)
        );
        assert_eq!(
            script(e, v, b"video.removeAttribute('src');"),
            Err(js::Error::Unsupported)
        );
        let generation = v.media_snapshot().generation;
        assert_eq!(
            script(e, v, b"video.setAttribute('SRC','');"),
            Err(js::Error::Media)
        );
        assert_eq!(v.media_snapshot().generation, generation);
        script(e, v, b"if(box.hasAttribute('onclick')||video.getAttribute('src')!=='original.mpg'){missing();}video.setAttribute('SRC','changed.mpg');if(video.getAttribute('SRC')!=='changed.mpg'){missing();}").unwrap();
        assert!(v.media_snapshot().generation > generation);
        assert_eq!(e.nodes[e.find_id("box").unwrap() as usize].first, NONE);
    });
}

#[test]
fn listener_removal_and_registration_during_bubbling_keep_original_order() {
    with_dom(|e, v| {
        e.parse(
            b"<div id='parent'><button id='go'>Go</button></div>",
            false,
            entity,
        )
        .unwrap();
        script(e, v, b"let order='';const go=document.getElementById('go');function second(){order+='b';}function late(){order+='l';}go.addEventListener('click',function(){order+='a';go.removeEventListener('click',second);go.addEventListener('click',late);});go.addEventListener('click',second);document.getElementById('parent').addEventListener('click',function(){order+='p';});").unwrap();
        let go = e.find_id("go").unwrap();
        v.callback_event(e, e.nodes[go as usize].callback, go)
            .unwrap();
        script(e, v, b"if(order!=='ap'){missing();}").unwrap();
        v.callback_event(e, e.nodes[go as usize].callback, go)
            .unwrap();
        script(e, v, b"if(order!=='apalp'){missing();}").unwrap();
    });
}

#[test]
fn bubbling_keeps_legacy_onclick_dom_identity_and_false_cancels_navigation() {
    with_dom(|e, v| {
        e.parse(b"<a id='go' href='/next'>Go</a>", false, entity)
            .unwrap();
        script(e, v, b"const go=document.getElementById('go');let called=0;go.onclick=function(target){if(target!==go){missing();}called++;return false;};go.addEventListener('click',function(event){if(event.target!==go||!event.defaultPrevented){missing();}called++;});").unwrap();
        let go = e.find_id("go").unwrap();
        assert!(v
            .callback_event(e, e.nodes[go as usize].callback, go)
            .unwrap());
        script(e, v, b"if(called!==2){missing();}").unwrap();
    });
}

#[test]
fn retained_events_exhaust_explicitly_and_reclaim_only_unrooted_records() {
    with_dom(|e, v| {
        e.parse(b"<button id='go'>Go</button>", false, entity)
            .unwrap();
        script(e, v, b"const go=document.getElementById('go');let saved=[];go.addEventListener('click',function(event){saved.push(event);});").unwrap();
        let go = e.find_id("go").unwrap();
        for _ in 0..js::EVENTS {
            v.callback_event(e, e.nodes[go as usize].callback, go)
                .unwrap();
        }
        assert_eq!(
            v.callback_event(e, e.nodes[go as usize].callback, go),
            Err(js::Error::Events)
        );
        script(e, v, b"if(saved.length!==32||saved[0].target!==go||saved[0].currentTarget!==null){missing();}saved.pop();").unwrap();
        v.callback_event(e, e.nodes[go as usize].callback, go)
            .unwrap();
        script(
            e,
            v,
            b"if(saved.length!==32||saved[0].target!==go){missing();}",
        )
        .unwrap();
    });
}

#[test]
fn module_graph_binding_capacity_fails_before_dependency_effects_and_recovers_classic_bindings() {
    with_engine(|e, v| {
        e.parse(b"<p id='out'>Safe</p>", false, entity).unwrap();
        let declarations =
            "let a0=0;let a1=1;let a2=2;let a3=3;let a4=4;let a5=5;let a6=6;let a7=7;";
        let source =
            std::format!("document.getElementById('out').textContent='bad';{declarations}");
        let mut root = std::string::String::new();
        for index in 0..15 {
            v.prepare_module(
                e,
                &std::format!("https://test.invalid/d{index}.js"),
                source.as_bytes(),
            )
            .unwrap();
            root.push_str(&std::format!("import './d{index}.js';"));
        }
        root.push_str(&source);
        root.push_str("let excess=1;");
        let root = v
            .prepare_module(e, "https://test.invalid/root.js", root.as_bytes())
            .unwrap();
        resolve_test_modules(e, v);
        assert_eq!(v.link_module_graph(e, root), Err(js::Error::Bindings));
        script(e, v, b"let recovered=1;if(recovered!==1||document.getElementById('out').textContent!=='Safe'){missing();}").unwrap();
    });
}

#[test]
fn inherited_visibility_suppresses_paint_not_layout_and_visible_children_can_override() {
    for display in ["block", "flex;flex-direction:column"] {
        with_engine(|e, _| {
            let page=std::format!("<div id='parent' style='display:{display};visibility:hidden;width:100px;background:red;border:1px solid red'><a id='hidden' href='hidden' style='display:block;height:10px;background:yellow'>x</a><a id='visible' href='visible' style='display:block;visibility:visible;height:20px;background:blue'>x</a></div><div id='after' style='height:10px'></div>");
            e.parse(page.as_bytes(), false, entity).unwrap();
            e.layout(200, Metrics::fixed(advance, height)).unwrap();
            let hidden = e.find_id("hidden").unwrap();
            let visible = e.find_id("visible").unwrap();
            let parent = e.find_id("parent").unwrap();
            let bounds = e.nodes[parent as usize].bounds;
            assert_eq!(e.hit(5, 2), None);
            assert_eq!(e.hit(5, 13), Some(visible));
            assert!(!e.paints[..e.paint_count].iter().any(|p| p.node == hidden));
            let bg = e.paints[..e.paint_count]
                .iter()
                .find(|p| p.owner == visible && p.text.len == 0)
                .unwrap();
            assert_eq!(
                bg.rect, e.nodes[visible as usize].bounds,
                "hidden parent background must not overwrite the first visible child's paint"
            );
            e.set_style(parent, "visibility", "visible").unwrap();
            e.layout(200, Metrics::fixed(advance, height)).unwrap();
            assert_eq!(e.nodes[parent as usize].bounds, bounds);
            assert_eq!(e.hit(5, 2), Some(hidden));
        });
    }
}

#[test]
fn display_contents_flattens_real_flex_grid_and_normal_boxes_and_preserves_links() {
    with_engine(|e, _| {
        e.parse(
            include_bytes!("../../../tools/fixtures/display-contents.html"),
            false,
            entity,
        )
        .unwrap();
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        for (name, x, y, w, h) in [
            ("a", 0, 10, 40, 20),
            ("b", 50, 10, 40, 20),
            ("c", 0, 40, 40, 20),
            ("d", 90, 40, 40, 20),
            ("normal1", 0, 80, 30, 10),
            ("normal2", 0, 90, 40, 20),
            ("after", 0, 110, 400, 5),
        ] {
            assert_eq!(
                e.nodes[e.find_id(name).unwrap() as usize].bounds,
                BoxRect { x, y, w, h },
                "{name}"
            );
        }
        for name in ["flex-wrap", "inherited", "link", "grid-wrap", "flow-wrap"] {
            let id = e.find_id(name).unwrap();
            assert_eq!(e.nodes[id as usize].bounds, BoxRect::default());
            assert!(!e.paints[..e.paint_count]
                .iter()
                .any(|p| p.owner == id && p.text.len == 0 && !p.image));
        }
        let link = e.find_id("link").unwrap();
        assert_eq!(e.hit(1, 12), Some(link));
        let wrapper = e.find_id("flex-wrap").unwrap();
        e.set_style(wrapper, "display", "block").unwrap();
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        assert_ne!(e.nodes[wrapper as usize].bounds, BoxRect::default());
        e.set_style(wrapper, "display", "contents").unwrap();
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.hit(1, 12), Some(link));
    });
}

#[test]
fn contents_empty_siblings_and_replaced_elements_do_not_create_grid_or_flex_items() {
    with_engine(|e, _| {
        let page=std::format!("<style>.wrap{{display:contents}}</style><div style='display:flex;gap:10px'>{}<img class='wrap' width='100' height='100'><div id='a' style='width:20px;height:10px'></div><div id='b' style='width:20px;height:10px'></div></div>","<div class='wrap'></div>".repeat(64));
        e.parse(page.as_bytes(), false, entity).unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[e.find_id("b").unwrap() as usize].bounds.x, 30);
        assert!(!e.paints[..e.paint_count].iter().any(|p| p.image));
    });
}

#[test]
fn absolute_children_through_contents_use_the_real_flex_static_position() {
    with_engine(|e, _| {
        e.parse(b"<div style='display:flex;position:relative;width:200px;height:40px;align-items:center'><span style='display:contents;position:absolute;top:200px'><a id='abs' href='x' style='position:absolute;width:20px;height:10px;background:red'>x</a></span></div>",false,entity).unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(
            e.nodes[e.find_id("abs").unwrap() as usize].bounds,
            BoxRect {
                x: 0,
                y: 15,
                w: 20,
                h: 10
            }
        );
    });
}

#[test]
fn boxless_fixed_position_does_not_escape_the_real_fixed_ancestors_clip() {
    with_engine(|e, _| {
        e.parse(b"<div style='position:fixed;width:200px;height:40px;clip:rect(0px,100px,30px,0px)'><span style='display:contents;position:fixed;clip:rect(0px,0px,0px,0px)'><a id='child' href='x' style='display:block;width:200px;height:40px;background:red'></a></span></div>",false,entity).unwrap();
        e.set_viewport(300, 200);
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        let child = e.find_id("child").unwrap();
        let paint = e.paints[..e.paint_count]
            .iter()
            .find(|p| p.owner == child)
            .unwrap();
        assert!(paint.fixed);
        assert_eq!(
            e.paint_clip(paint, 50),
            Some(BoxRect {
                x: 0,
                y: 0,
                w: 100,
                h: 30
            })
        );
    });
}

#[test]
fn natural_cache_preserves_positioned_and_layered_render_geometry() {
    for page in [
        include_bytes!("../../../tools/fixtures/absolute-flex-clip.html").as_slice(),
        include_bytes!("../../../tools/fixtures/layered-grid.html").as_slice(),
        include_bytes!("../../../tools/fixtures/positioned-layout.html").as_slice(),
        include_bytes!("../../../tools/fixtures/display-contents.html").as_slice(),
        include_bytes!("../../../tools/fixtures/responsive-grid.html").as_slice(),
        include_bytes!("../../../tools/fixtures/intrinsic-grid.html").as_slice(),
        include_bytes!("../../../tools/fixtures/intrinsic-row.html").as_slice(),
        include_bytes!("../../../tools/fixtures/overflow-layout.html").as_slice(),
        include_bytes!("../../../tools/fixtures/translated-layout.html").as_slice(),
        include_bytes!("../../../tools/fixtures/reversed-flex.html").as_slice(),
        include_bytes!("../../../tools/fixtures/nowrap-grid-ctas.html").as_slice(),
        include_bytes!("../../../tools/fixtures/grid-repeated-pattern.html").as_slice(),
    ] {
        let mut expected = None;
        for enabled in [false, true] {
            let mut nodes = vec![Node::EMPTY; NODES];
            let mut rules = vec![Rule::EMPTY; RULES];
            let mut paints = vec![Paint::EMPTY; PAINTS];
            let mut strings = vec![0; STRINGS];
            let mut cache = vec![IntrinsicCache::EMPTY; NODES];
            let engine = Engine::new(&mut nodes, &mut rules, &mut paints, &mut strings);
            let mut e = if enabled {
                engine.with_intrinsic_cache(&mut cache)
            } else {
                engine
            };
            e.parse(page, false, entity).unwrap();
            e.set_viewport(400, 200);
            e.layout(400, Metrics::fixed(advance, height)).unwrap();
            let geometry = (
                e.nodes[..e.count]
                    .iter()
                    .map(|n| n.bounds)
                    .collect::<std::vec::Vec<_>>(),
                e.paints[..e.paint_count]
                    .iter()
                    .map(|p| {
                        (
                            p.rect,
                            p.text,
                            p.node,
                            p.fixed,
                            p.owner,
                            p.image,
                            p.text_node,
                            e.paint_clip(p, 50),
                        )
                    })
                    .collect::<std::vec::Vec<_>>(),
            );
            if let Some(previous) = &expected {
                assert_eq!(geometry, *previous);
            } else {
                expected = Some(geometry);
            }
        }
    }
}

#[test]
fn percentage_cache_keys_preserve_width_modes_and_indefinite_height_transitions() {
    let mut nodes = vec![Node::EMPTY; 32];
    let mut rules = vec![Rule::EMPTY; 32];
    let mut paints = vec![Paint::EMPTY; 64];
    let mut strings = vec![0; 4096];
    let mut cache = vec![IntrinsicCache::EMPTY; 32];
    let mut e = Engine::new(&mut nodes, &mut rules, &mut paints, &mut strings)
        .with_intrinsic_cache(&mut cache);
    e.parse(b"<div id='parent'><div id='height' style='width:100px;height:100%'>aa bb cc dd</div><div id='width' style='width:100%'>aa bb cc dd</div></div>",false,entity).unwrap();
    e.layout(300, Metrics::fixed(advance, height)).unwrap();
    let parent = e.find_id("parent").unwrap();
    let child = e.find_id("height").unwrap();
    let natural = e
        .flex_measure(child, 100, 3, Metrics::fixed(advance, height), 1)
        .unwrap();
    let hits = e.intrinsic_cache_hits;
    assert_eq!(
        e.flex_measure(child, 100, 3, Metrics::fixed(advance, height), 1)
            .unwrap(),
        natural
    );
    assert_eq!(e.intrinsic_cache_hits, hits + 1);
    e.nodes[parent as usize].style.height = Some(80);
    let hits = e.intrinsic_cache_hits;
    assert_eq!(
        e.flex_measure(child, 100, 3, Metrics::fixed(advance, height), 1)
            .unwrap()
            .h,
        80
    );
    assert_eq!(
        e.intrinsic_cache_hits, hits,
        "definite percentages must not reuse an indefinite-height entry"
    );
    e.nodes[parent as usize].style.height = None;
    assert_eq!(
        e.flex_measure(child, 100, 3, Metrics::fixed(advance, height), 1)
            .unwrap(),
        natural
    );
    let child = e.find_id("width").unwrap();
    for (mode, width) in [(1, 16384), (2, 1), (3, 32), (3, 80)] {
        let expected = e
            .flex_measure(child, width, mode, Metrics::fixed(advance, height), 1)
            .unwrap();
        let hits = e.intrinsic_cache_hits;
        assert_eq!(
            e.flex_measure(child, width, mode, Metrics::fixed(advance, height), 1)
                .unwrap(),
            expected
        );
        assert_eq!(e.intrinsic_cache_hits, hits + 1);
        if mode == 3 {
            assert_eq!(expected.w, width);
        }
    }
}

#[test]
fn natural_cache_distinguishes_available_width_and_resolved_relative_dimensions() {
    let mut nodes = vec![Node::EMPTY; 32];
    let mut rules = vec![Rule::EMPTY; 32];
    let mut paints = vec![Paint::EMPTY; 64];
    let mut strings = vec![0; 4096];
    let mut cache = vec![IntrinsicCache::EMPTY; 32];
    let mut e = Engine::new(&mut nodes, &mut rules, &mut paints, &mut strings)
        .with_intrinsic_cache(&mut cache);
    e.parse(b"<style>body{font-size:14px;line-height:12px}</style><div id='box'>aa bb cc dd</div><div id='relative' style='width:50%'>aa bb cc dd</div>",false,entity).unwrap();
    e.layout(300, Metrics::fixed(advance, height)).unwrap();
    let id = e.find_id("box").unwrap();
    for width in [32, 80, 32, 80] {
        let measured = e
            .flex_measure(id, width, 3, Metrics::fixed(advance, height), 1)
            .unwrap();
        let before = e.intrinsic_cache_hits;
        assert_eq!(measured.h, if width == 32 { 48 } else { 24 });
        assert_eq!(
            e.flex_measure(id, width, 3, Metrics::fixed(advance, height), 1)
                .unwrap(),
            measured
        );
        assert_eq!(e.intrinsic_cache_hits, before + 1);
    }
    let id = e.find_id("relative").unwrap();
    assert!(e.nodes[id as usize].style.width_value.len > 0);
    for width in [32, 80, 32] {
        e.nodes[id as usize].style.width = Some(width);
        let measured = e
            .flex_measure(id, 100, 3, Metrics::fixed(advance, height), 1)
            .unwrap();
        let before = e.intrinsic_cache_hits;
        assert_eq!(
            e.flex_measure(id, 100, 3, Metrics::fixed(advance, height), 1)
                .unwrap(),
            measured
        );
        assert_eq!(e.intrinsic_cache_hits, before + 1);
    }
    e.nodes[id as usize].style.width = None;
    let before = e.intrinsic_cache_hits;
    e.flex_measure(id, 100, 3, Metrics::fixed(advance, height), 1)
        .unwrap();
    assert_eq!(
        e.intrinsic_cache_hits, before,
        "unresolved expression must not reuse a transient resolved-width entry"
    );
}

#[test]
fn natural_cache_does_not_reuse_relative_vertical_containing_block_work() {
    let mut nodes = vec![Node::EMPTY; 16];
    let mut rules = vec![Rule::EMPTY; 16];
    let mut paints = vec![Paint::EMPTY; 32];
    let mut strings = vec![0; 4096];
    let mut cache = vec![IntrinsicCache::EMPTY; 16];
    let mut e = Engine::new(&mut nodes, &mut rules, &mut paints, &mut strings)
        .with_intrinsic_cache(&mut cache);
    e.parse(b"<div id='parent' style='height:100px'><div id='child' style='position:relative;top:4000%'>x</div></div>",false,entity).unwrap();
    e.layout(300, Metrics::fixed(advance, height)).unwrap();
    let id = e.find_id("child").unwrap();
    let before = e.intrinsic_cache_hits;
    e.flex_measure(id, 100, 3, Metrics::fixed(advance, height), 2)
        .unwrap();
    e.flex_measure(id, 100, 3, Metrics::fixed(advance, height), 2)
        .unwrap();
    assert_eq!(e.intrinsic_cache_hits, before);
    e.nodes[e.find_id("parent").unwrap() as usize].style.height = Some(30000);
    assert_eq!(
        e.flex_measure(id, 100, 3, Metrics::fixed(advance, height), 2),
        Err(Error::LayoutSize)
    );
}

#[test]
fn image_dimensions_are_low_priority_hints_and_survive_intrinsic_metadata_updates() {
    with_engine(|e, _| {
        e.parse(b"<style>#styled{width:100px;height:auto}</style><img id='default' width='240' height='120'><img id='styled' width='240' height='120'>",false,entity).unwrap();
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        let styled = e.find_id("styled").unwrap();
        let default = e.find_id("default").unwrap();
        assert_eq!(
            (
                e.nodes[styled as usize].bounds.w,
                e.nodes[styled as usize].bounds.h
            ),
            (100, 50)
        );
        e.nodes[styled as usize].image.natural = [400, 400];
        e.nodes[default as usize].image.natural = [400, 400];
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(
            (
                e.nodes[styled as usize].bounds.w,
                e.nodes[styled as usize].bounds.h
            ),
            (100, 100)
        );
        assert_eq!(
            (
                e.nodes[default as usize].bounds.w,
                e.nodes[default as usize].bounds.h
            ),
            (240, 120)
        );
        e.set_style(styled, "width", "auto").unwrap();
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(
            (
                e.nodes[styled as usize].bounds.w,
                e.nodes[styled as usize].bounds.h
            ),
            (400, 400)
        );
    });
}

#[test]
fn single_cell_grid_layers_share_the_real_area_and_keep_partial_cascade() {
    with_engine(|e, _| {
        e.parse(
            include_bytes!("../../../tools/fixtures/layered-grid.html"),
            false,
            entity,
        )
        .unwrap();
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        for name in ["back", "front"] {
            assert_eq!(
                e.nodes[e.find_id(name).unwrap() as usize].bounds,
                BoxRect {
                    x: 0,
                    y: 0,
                    w: 180,
                    h: 100
                }
            );
        }
        assert!(e.paints[..e.paint_count]
            .iter()
            .any(|p| p.image && p.rect.w == 180 && p.rect.h == 100));
        let back = e.find_id("back").unwrap();
        e.set_style(back, "grid-area", "2/1").unwrap();
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(
            e.nodes[back as usize].bounds.y, 0,
            "important grid-row must survive the later area shorthand"
        );
        e.set_style(e.find_id("front").unwrap(), "grid-area", "1/1/2/2")
            .unwrap();
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[e.find_id("front").unwrap() as usize].bounds.y, 0);
    });
}

#[test]
fn unsupported_layer_placement_and_mixed_auto_flow_diagnose_and_recover() {
    with_engine(|e, _| {
        e.parse(b"<div style='display:grid;width:100px;height:100px'><div id='a' style='grid-area:1/1'></div><div id='b' style='grid-area:1/1'></div></div>", false, entity).unwrap();
        let b = e.find_id("b").unwrap();
        for area in ["auto", "2/1", "1/1/span 2/2", "named-area"] {
            e.set_style(b, "grid-area", area).unwrap();
            assert_eq!(
                e.layout(400, Metrics::fixed(advance, height)),
                Err(Error::GridSizing)
            );
        }
        e.set_style(b, "grid-area", "1/1").unwrap();
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[b as usize].bounds.h, 100);
    });
}

#[test]
fn zero_height_auto_grid_rows_still_receive_separate_stretched_tracks() {
    with_engine(|e, _| {
        e.parse(b"<div style='display:grid;width:180px;height:100px'><div id='a'></div><div id='b'></div></div>", false, entity).unwrap();
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        for (name, y) in [("a", 0), ("b", 50)] {
            assert_eq!(
                e.nodes[e.find_id(name).unwrap() as usize].bounds,
                BoxRect {
                    x: 0,
                    y,
                    w: 180,
                    h: 50
                }
            );
        }
    });
}

#[test]
fn absolute_flex_static_positions_use_content_box_and_leave_siblings_in_flow() {
    with_engine(|e, _| {
        e.parse(
            include_bytes!("../../../tools/fixtures/absolute-flex-clip.html"),
            false,
            entity,
        )
        .unwrap();
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        for (name, x, y) in [("row-child", 80, 40), ("column-child", 144, 140)] {
            let id = e.find_id(name).unwrap();
            assert_eq!(e.nodes[id as usize].bounds, BoxRect { x, y, w: 40, h: 20 });
        }
        assert_eq!(e.nodes[e.find_id("column").unwrap() as usize].bounds.y, 100);
        e.set_style(e.find_id("column-child").unwrap(), "left", "5px")
            .unwrap();
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        let rect = e.nodes[e.find_id("column-child").unwrap() as usize].bounds;
        assert_eq!((rect.x, rect.y), (11, 140));
    });
}

#[test]
fn nested_legacy_clips_filter_hits_without_moving_text_origins() {
    with_engine(|e, _| {
        e.parse(
            include_bytes!("../../../tools/fixtures/absolute-flex-clip.html"),
            false,
            entity,
        )
        .unwrap();
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        let clipped = e.find_id("clipped").unwrap();
        let paint = e.paints[..e.paint_count]
            .iter()
            .find(|p| p.node == clipped && p.text.len > 0)
            .unwrap();
        assert_eq!((paint.rect.x, paint.rect.y), (20, 210));
        assert_eq!(
            e.paint_clip(paint, 200),
            Some(BoxRect {
                x: 25,
                y: 10,
                w: 45,
                h: 25
            })
        );
        assert_eq!(e.hit_scrolled(24, 12, 200), None);
        assert_eq!(e.hit_scrolled(26, 12, 200), Some(clipped));
        let ignored = e.css_ignored;
        for invalid in [
            "rect(1px,,2px,3px,4px)",
            "rect(1px,2px,3px,)",
            "rect(99999px,auto,auto,auto)",
        ] {
            e.set_style(clipped, "clip", invalid).unwrap();
            e.layout(400, Metrics::fixed(advance, height)).unwrap();
            assert!(e.css_ignored > ignored);
            assert_eq!(e.hit_scrolled(24, 12, 200), None);
        }
        e.set_style(clipped, "clip", "auto").unwrap();
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.hit_scrolled(24, 12, 200), Some(clipped));
    });
}

#[test]
fn clipped_screen_reader_labels_and_fixed_descendants_keep_real_layout() {
    with_engine(|e, _| {
        e.parse(br#"<style>
            body {margin:0}
            #box {position:relative;display:flex;align-items:center;width:200px;height:44px}
            #hidden {position:absolute;width:1px;height:100%;clip:rect(1px,1px,1px,1px)}
            #visible {position:absolute;left:0;top:0;width:100px;height:40px;clip:rect(0px,10px,10px,0px)}
            #fixed {position:fixed;left:20px;top:20px;width:20px;height:20px;background:red}
            </style><div id='box'><a id='hidden' href='hidden'>hidden</a></div>
            <div id='visible'><a id='fixed' href='fixed'>fixed</a></div>"#, false, entity).unwrap();
        e.set_viewport(400, 300);
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        let hidden = e.find_id("hidden").unwrap();
        assert_eq!(e.nodes[hidden as usize].bounds.h, 44);
        let paint = e.paints[..e.paint_count]
            .iter()
            .find(|p| p.node == hidden)
            .unwrap();
        assert_eq!(e.paint_clip(paint, 0).unwrap().w, 0);
        assert_eq!(e.hit(1, 2), None);
        let fixed = e.find_id("fixed").unwrap();
        let paint = e.paints[..e.paint_count]
            .iter()
            .find(|p| p.node == fixed)
            .unwrap();
        assert!(paint.fixed);
        assert_eq!(e.paint_clip(paint, 200), None);
        assert_eq!(e.hit_scrolled(22, 22, 200), Some(fixed));
    });
}

#[test]
fn optional_intrinsic_cache_bounds_nested_work_and_resets_after_font_mutation() {
    let mut nodes = vec![Node::EMPTY; 64];
    let mut rules = vec![Rule::EMPTY; 32];
    let mut paints = vec![Paint::EMPTY; 256];
    let mut strings = vec![0; 8192];
    let mut cache = vec![IntrinsicCache::EMPTY; 64];
    let mut replacement = vec![IntrinsicCache::EMPTY; 64];
    let mut e = Engine::new(&mut nodes, &mut rules, &mut paints, &mut strings)
        .with_intrinsic_cache(&mut cache);
    let page = std::format!(
        "{}<span id='leaf'>content</span>{}",
        "<div style='display:flex'>".repeat(10),
        "</div>".repeat(10)
    );
    e.parse(page.as_bytes(), false, entity).unwrap();
    e.layout(300, Metrics::fixed(advance, height)).unwrap();
    assert!(e.intrinsic_cache_hits > 0);
    assert!(e.layout_work().0 < 20_000);
    let leaf = e.find_id("leaf").unwrap();
    e.set_style(leaf, "font-size", "24px").unwrap();
    e.layout(300, Metrics::fixed(advance, height)).unwrap();
    assert_eq!(e.nodes[leaf as usize].bounds.w, 98);
    e.set_style(leaf, "font-size", "10px").unwrap();
    e.set_style(leaf, "line-height", "30px").unwrap();
    e.layout(300, Metrics::fixed(advance, height)).unwrap();
    assert_eq!(
        (
            e.nodes[leaf as usize].bounds.w,
            e.nodes[leaf as usize].bounds.h
        ),
        (42, 30)
    );
    e.set_intrinsic_cache(&mut []);
    assert_eq!(e.layout(300, Metrics::fixed(advance, height)), Err(Error::LayoutOperations));
    let count = e.count;
    e.set_intrinsic_cache(&mut replacement[..count]);
    e.layout(300, Metrics::fixed(advance, height)).unwrap();
    assert!(e.intrinsic_cache_hits > 0);
    assert_eq!((e.nodes[leaf as usize].bounds.w, e.nodes[leaf as usize].bounds.h), (42, 30));
}

#[test]
fn intrinsic_cache_preserves_fixture_geometry_and_paints_across_resize() {
    let mut expected = None;
    for cached in [false, true] {
        let mut nodes = vec![Node::EMPTY; NODES];
        let mut rules = vec![Rule::EMPTY; RULES];
        let mut paints = vec![Paint::EMPTY; PAINTS];
        let mut strings = vec![0; STRINGS];
        let mut cache = vec![IntrinsicCache::EMPTY; NODES];
        let e = Engine::new(&mut nodes, &mut rules, &mut paints, &mut strings);
        let mut e = if cached {
            e.with_intrinsic_cache(&mut cache)
        } else {
            e
        };
        e.parse(
            include_bytes!("../../../tools/fixtures/intrinsic-grid.html"),
            false,
            entity,
        )
        .unwrap();
        let mut versions = std::vec::Vec::new();
        for width in ["330px", "100px"] {
            e.set_style(e.find_id("fit").unwrap(), "width", width)
                .unwrap();
            e.layout(400, Metrics::fixed(advance, height)).unwrap();
            versions.push((
                e.nodes[..e.count]
                    .iter()
                    .map(|n| n.bounds)
                    .collect::<std::vec::Vec<_>>(),
                e.paints[..e.paint_count]
                    .iter()
                    .map(|p| {
                        (
                            p.rect,
                            p.color,
                            p.text,
                            p.font,
                            p.node,
                            p.fixed,
                            p.owner,
                            p.image,
                            p.text_node,
                        )
                    })
                    .collect::<std::vec::Vec<_>>(),
            ));
        }
        if let Some(expected) = &expected {
            assert_eq!(versions, *expected);
        } else {
            expected = Some(versions);
        }
    }
}

#[test]
fn intrinsic_cache_keys_distinguish_explicit_zero_and_capacity_errors_recover() {
    let mut nodes = vec![Node::EMPTY; 16];
    let mut rules = vec![Rule::EMPTY; 16];
    let mut paints = vec![Paint::EMPTY; 32];
    let mut strings = vec![0; 4096];
    let mut cache = vec![IntrinsicCache::EMPTY; 16];
    let mut e = Engine::new(&mut nodes, &mut rules, &mut paints, &mut strings)
        .with_intrinsic_cache(&mut cache);
    e.parse(b"<span id='box'>xx</span>", false, entity).unwrap();
    e.layout(100, Metrics::fixed(advance, height)).unwrap();
    let id = e.find_id("box").unwrap();
    for (width, maximum, expected) in [
        (None, None, 16),
        (Some(0), None, 0),
        (None, Some(0), 0),
        (None, None, 16),
    ] {
        e.nodes[id as usize].style.width = width;
        e.nodes[id as usize].style.max_width = maximum;
        assert_eq!(
            e.flex_measure(id, 16384, 1, Metrics::fixed(advance, height), 1)
                .unwrap()
                .w,
            expected
        );
    }
    e.intrinsic_cache = &mut e.intrinsic_cache[..2];
    assert_eq!(
        e.layout(100, Metrics::fixed(advance, height)),
        Err(Error::IntrinsicCache)
    );
    assert_eq!(e.paint_count, 0);
    e.parse(b"<br>", false, entity).unwrap();
    e.layout(100, Metrics::fixed(advance, height)).unwrap();
}
#[test]
fn intrinsic_grid_real_tracks_and_alignment_match_independent_geometry() {
    with_engine(|e, _| {
        e.parse(
            include_bytes!("../../../tools/fixtures/intrinsic-grid.html"),
            false,
            entity,
        )
        .unwrap();
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        for (name, x, y, w, h) in [
            ("button", 0, 0, 38, 38),
            ("icon", 13, 14, 12, 10),
            ("after", 48, 0, 20, 20),
            ("e1", 0, 60, 23, 10),
            ("e2", 25, 60, 23, 10),
            ("e8", 175, 60, 23, 10),
            ("e9", 0, 72, 23, 10),
            ("f1", 0, 120, 105, 10),
            ("f2", 105, 120, 100, 10),
            ("wide", 0, 180, 40, 10),
            ("fill1", 0, 240, 103, 10),
            ("fill2", 113, 240, 103, 10),
            ("fit1", 0, 300, 160, 10),
            ("fit2", 170, 300, 160, 10),
            ("m1", 0, 360, 155, 10),
            ("m2", 165, 360, 77, 10),
            ("m3", 252, 360, 78, 10),
            ("center-item", 40, 430, 20, 10),
            ("content-item", 44, 480, 12, 10),
        ] {
            assert_eq!(
                e.nodes[e.find_id(name).unwrap() as usize].bounds,
                BoxRect { x, y, w, h },
                "{name}"
            );
        }
        let fit = e.find_id("fit").unwrap();
        e.set_style(fit, "width", "100px").unwrap();
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(
            e.nodes[e.find_id("fit2").unwrap() as usize].bounds,
            BoxRect {
                x: 0,
                y: 320,
                w: 100,
                h: 10
            }
        );
    });
}

#[test]
fn intrinsic_grid_auto_minima_and_max_content_fraction_are_not_indefinite_errors() {
    with_engine(|e, _| {
        e.parse(b"<div style='display:flex;width:300px;font-size:10px'><div id='g' style='display:grid;grid-template-columns:1fr 2fr'><span id='a'>xx yy</span><span id='b'>zz</span></div></div>",false,entity).unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        let g = e.find_id("g").unwrap();
        assert_eq!(e.nodes[g as usize].bounds.w, 90);
        assert_eq!(e.nodes[e.find_id("a").unwrap() as usize].bounds.w, 30);
        assert_eq!(e.nodes[e.find_id("b").unwrap() as usize].bounds.w, 60);
    });
}

#[test]
fn auto_column_uses_natural_minima_and_preserves_zero_minimum_basis_behavior() {
    with_engine(|e, _| {
        e.parse(b"<div id='col' style='display:flex;flex-direction:column;box-sizing:border-box;width:100px;padding:5px;border:1px solid red;gap:3px;background:red'><div id='a' style='height:10px;margin:2px'></div><div id='b' style='height:20px'></div></div><div id='next' style='height:5px'></div>",false,entity).unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        for (name, x, y, w, h) in [
            ("col", 0, 0, 100, 49),
            ("a", 8, 8, 84, 10),
            ("b", 6, 23, 88, 20),
            ("next", 0, 49, 200, 5),
        ] {
            assert_eq!(
                e.nodes[e.find_id(name).unwrap() as usize].bounds,
                BoxRect { x, y, w, h },
                "{name}"
            );
        }
        assert_eq!(
            e.paints[0].rect,
            e.nodes[e.find_id("col").unwrap() as usize].bounds
        );
        for (minimum, expected) in [
            ("", 20),
            ("min-height:0", 20),
            ("flex-basis:0px;min-height:0", 0),
        ] {
            let html=std::format!("<div style='display:flex;flex-direction:column;width:100px'><div id='auto' style='flex:1;{minimum}'><div style='height:20px'></div></div></div>");
            e.parse(html.as_bytes(), false, entity).unwrap();
            e.layout(200, Metrics::fixed(advance, height)).unwrap();
            assert_eq!(
                e.nodes[e.find_id("auto").unwrap() as usize].bounds.h,
                expected
            );
        }
    });
}

#[test]
fn auto_repeat_capacity_alignment_cascade_and_invalid_track_forms_are_explicit() {
    with_engine(|e, _| {
        for track in [
            "repeat(9,1fr)",
            "repeat(auto-fill,minmax(10px,1fr))",
            "minmax(10px,min-content)",
            "repeat(2,repeat(2,1fr))",
        ] {
            let html=std::format!("<div style='display:grid;width:200px;grid-template-columns:{track}'><div>x</div></div>");
            e.parse(html.as_bytes(), false, entity).unwrap();
            assert_eq!(
                e.layout(200, Metrics::fixed(advance, height)),
                Err(Error::GridSizing),
                "{track}"
            );
        }
        e.parse(b"<style>#g{justify-items:end!important;align-items:end}.g{place-items:center}</style><div id='g' class='g' style='display:grid;width:100px;height:30px'><div id='a' style='width:20px;height:10px'></div></div>",false,entity).unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(
            e.nodes[e.find_id("a").unwrap() as usize].bounds,
            BoxRect {
                x: 80,
                y: 20,
                w: 20,
                h: 10
            }
        );
    });
}
#[test]
#[ignore = "manual unchanged Apple resources via MINIK_FONT_SNAPSHOT and MINIK_FONT_CSS"]
fn retained_snapshot_font_catalog_probe() {
    let root = std::path::PathBuf::from(std::env::var("MINIK_FONT_SNAPSHOT").unwrap());
    let font_css = std::fs::read(std::env::var("MINIK_FONT_CSS").unwrap()).unwrap();
    let mut nodes = vec![Node::EMPTY; 8192];
    let mut rules = vec![Rule::EMPTY; 6144];
    let mut paints = vec![Paint::EMPTY; PAINTS];
    let mut strings = vec![0; 1024 * 1024];
    let mut attributes = vec![Attribute::EMPTY; 32768];
    let mut e = Engine::new(&mut nodes, &mut rules, &mut paints, &mut strings)
        .with_attributes(&mut attributes);
    e.parse_markup(
        &std::fs::read(root.join("page.html")).unwrap(),
        false,
        entity,
    )
    .unwrap();
    let mut sheet = 0;
    for id in 0..e.count {
        let n = e.nodes[id];
        if !n.stylesheet {
            continue;
        }
        if e.text(n.tag) == "style" {
            e.stylesheet(n.text).unwrap();
        } else if e.text(n.tag) == "link" {
            let bytes = if sheet == 3 {
                font_css.clone()
            } else {
                std::fs::read(root.join(std::format!("{sheet:02}.css"))).unwrap()
            };
            e.external_stylesheet_with_base(&bytes, "https://www.apple.com/")
                .unwrap();
            sheet += 1;
        }
    }
    e.set_viewport(1056, 446);
    e.compute();
    std::println!(
        "font catalog={}/{} error={:?} nodes={} rules={}",
        e.font_face_count,
        e.font_faces.len(),
        e.font_face_error,
        e.count,
        e.rule_count
    );
    for face in &e.font_faces[..e.font_face_count] {
        std::println!(
            "face family={} weight={}-{}",
            e.text(face.family),
            face.weight,
            face.weight_end
        );
    }
    let mut requested = std::collections::BTreeMap::new();
    for node in &e.nodes[..e.count] {
        if node.style.display == 0 || node.text.len == 0 {
            continue;
        }
        for family in crate::font::web::families(e.text(node.style.font_family)) {
            *requested
                .entry((std::string::String::from(family), node.style.font_weight))
                .or_insert(0usize) += 1;
        }
    }
    for ((family, weight), count) in requested
        .iter()
        .filter(|((family, _), _)| family.starts_with("SF Pro") || family.starts_with("Apple"))
    {
        std::println!("eligible family={family} weight={weight} nodes={count}");
    }
    for (id, node) in e.nodes[..e.count]
        .iter()
        .enumerate()
        .filter(|(_, n)| {
            matches!(e.text(n.tag), "h1" | "h2")
                || e.text(n.class).split_whitespace().any(|v| v == "button")
        })
        .take(24)
    {
        std::println!(
            "requested node={id} tag={} class={} family={} weight={} size64={}",
            e.text(node.tag),
            e.text(node.class),
            e.text(node.style.font_family),
            node.style.font_weight,
            node.style.font_size_fixed()
        );
    }
    assert_eq!(sheet, 9);
    for (family, weight) in [("SF Pro Display", 600), ("SF Pro Text", 400)] {
        assert!(
            e.font_faces[..e.font_face_count]
                .iter()
                .any(|face| e.text(face.family) == family && face.weight == weight),
            "missing {family} {weight}"
        );
    }
    assert_eq!(e.font_face_count, e.font_faces.len());
    assert!(
        !e.font_faces[..e.font_face_count]
            .iter()
            .any(|face| e.text(face.family) == "SF Pro Text" && face.weight == 600),
        "snapshot catalog-pressure expectation changed"
    );
}

#[test]
#[ignore = "manual retained unchanged page.html/site.css via MINIK_LAYOUT_SNAPSHOT"]
fn retained_snapshot_layout_probe() {
    let root = std::path::PathBuf::from(std::env::var("MINIK_LAYOUT_SNAPSHOT").unwrap());
    let page = std::fs::read(root.join("page.html")).unwrap();
    let apple = std::env::var_os("MINIK_LAYOUT_APPLE").is_some();
    let css = if apple {
        None
    } else {
        Some(std::fs::read(root.join("site.css")).unwrap())
    };
    let mut nodes = vec![Node::EMPTY; 8192];
    let mut rules = vec![Rule::EMPTY; 6144];
    let mut paints = vec![Paint::EMPTY; PAINTS];
    let mut strings = vec![0; 1024 * 1024];
    let mut attributes = vec![Attribute::EMPTY; 32768];
    let mut cache = vec![IntrinsicCache::EMPTY; 8192];
    let mut e = Engine::new(&mut nodes, &mut rules, &mut paints, &mut strings)
        .with_attributes(&mut attributes)
        .with_intrinsic_cache(&mut cache);
    e.set_scripting(std::env::var_os("MINIK_LAYOUT_SCRIPTING").is_some_and(|v| v == "1"));
    e.parse_markup(&page, false, entity).unwrap();
    let mut sheet = 0;
    for id in 0..e.count {
        let n = e.nodes[id];
        if !n.stylesheet {
            continue;
        }
        if e.text(n.tag) == "style" {
            e.stylesheet(n.text).unwrap();
        } else if e.text(n.tag) == "link" {
            if apple {
                let css = std::fs::read(root.join(std::format!("{sheet:02}.css"))).unwrap();
                if css.is_empty() {
                    assert_eq!(sheet, 3, "only retained font404 is empty");
                    std::println!("retained font stylesheet03 HTTP404, not loaded");
                } else {
                    e.external_stylesheet(&css).unwrap();
                }
                sheet += 1;
            } else {
                e.external_stylesheet(css.as_ref().unwrap()).unwrap();
            }
        }
    }
    if let Some(metadata) = std::env::var_os("MINIK_LAYOUT_IMAGE_INTRINSICS") {
        let metadata = metadata.to_str().expect("intrinsic metadata must be UTF-8");
        for image in metadata.split(';') {
            let fields: std::vec::Vec<_> = image.split(',').collect();
            assert_eq!(fields.len(), 3, "intrinsic metadata is node,width,height");
            let id: usize = if let Some(src) = fields[0].strip_prefix("src:") {
                let matches: std::vec::Vec<_> = (0..e.count)
                    .filter(|&id| {
                        e.text(e.nodes[id].tag) == "img" && e.text(e.nodes[id].href) == src
                    })
                    .collect();
                assert_eq!(
                    matches.len(),
                    1,
                    "intrinsic source selector must identify one image"
                );
                matches[0]
            } else {
                fields[0].parse().unwrap()
            };
            let width: u32 = fields[1].parse().unwrap();
            let height: u32 = fields[2].parse().unwrap();
            assert!(id < e.count && (1..=16384).contains(&width) && (1..=16384).contains(&height));
            assert!(matches!(e.text(e.nodes[id].tag), "img" | "svg"));
            e.nodes[id].image.natural = [width, height];
        }
    }
    e.set_viewport(1056, 446);
    if std::env::var_os("MINIK_LAYOUT_PROFILE").is_some() {
        let started = std::time::Instant::now();
        e.compute();
        std::println!("snapshot cascade elapsed={:?}", started.elapsed());
    }
    let started = std::time::Instant::now();
    let result = e.layout(1056, Metrics::fixed(advance, height));
    std::println!("snapshot layout including cascade elapsed={:?}", started.elapsed());
    if std::env::var_os("MINIK_LAYOUT_COMPARE").is_some() {
        let paints = std::format!("{:?}", &e.paints[..e.paint_count]);
        let bounds = e.nodes[..e.count].iter().map(|n| n.bounds).collect::<std::vec::Vec<_>>();
        let masks = e.rules[..e.rule_count].iter().map(|r| r.subject_masks)
            .collect::<std::vec::Vec<_>>();
        for rule in &mut e.rules[..e.rule_count] {
            let common = rule.subject_masks.iter().fold(u64::MAX, |common, &mask| common & mask);
            rule.subject_masks = [common; 4];
        }
        e.scoped_properties_disabled = true;
        let started = std::time::Instant::now();
        let baseline = e.layout(1056, Metrics::fixed(advance, height));
        std::println!("snapshot preceding filters/cache bypass elapsed={:?}", started.elapsed());
        assert_eq!(baseline, result);
        assert_eq!(paints, std::format!("{:?}", &e.paints[..e.paint_count]));
        assert_eq!(bounds, e.nodes[..e.count].iter().map(|n| n.bounds).collect::<std::vec::Vec<_>>());
        for (rule, masks) in e.rules[..e.rule_count].iter_mut().zip(masks) {
            rule.subject_masks = masks;
        }
        e.scoped_properties_disabled = false;
        std::println!("snapshot comparison: all paints and node bounds identical");
    }
    std::println!(
        "snapshot result={result:?} nodes={} rules={} paints={} work={:?} error_node={}",
        e.count,
        e.rule_count,
        e.paint_count,
        e.layout_work(),
        e.layout_error_node
    );
    std::println!("intrinsic cache hits={}", e.intrinsic_cache_hits);
    std::println!(
        "arena bytes node={} style={} paint={} intrinsic={} css_ignored={}",
        core::mem::size_of::<Node>(),
        core::mem::size_of::<Style>(),
        core::mem::size_of::<Paint>(),
        core::mem::size_of::<IntrinsicCache>(),
        e.css_ignored
    );
    if let Ok(selectors) = std::env::var("MINIK_LAYOUT_INSPECT") {
        for selector in selectors.split(';') {
            for id in (0..e.count)
                .filter(|&id| e.selector(id as u16, selector).is_some())
                .take(8)
            {
                let n = e.nodes[id];
                std::println!("inspect{id} selector={selector} bounds={:?} display={} width={:?} height={:?} margin={:?} padding={:?} position={} z={:?}",n.bounds,n.style.display,n.style.width,n.style.height,n.style.margin,n.style.padding,n.style.position,n.style.z_index);
                for rule in &e.rules[..e.rule_count] {
                    if rule.media.matches(1056, 446)
                        && e.text(rule.selector)
                            .split(',')
                            .any(|s| e.selector(id as u16, s.trim()).is_some())
                    {
                        std::println!(
                            "inspect matched {} {{{}}}",
                            e.text(rule.selector),
                            e.text(rule.declarations)
                        );
                    }
                }
            }
        }
    }
    for paint in e.paints[..e.paint_count]
        .iter()
        .filter(|p| p.image && e.text(e.nodes[p.node as usize].tag) == "img")
        .take(10)
    {
        let n = e.nodes[paint.node as usize];
        std::println!(
            "image{} rect={:?} class={} src={} position={} insets={:?}",
            paint.node,
            paint.rect,
            e.text(n.class),
            e.text(n.href),
            n.style.position,
            n.style.inset.map(|s| e.text(s))
        );
    }
    if e.layout_error_node != NONE {
        let id = e.layout_error_node;
        let n = e.nodes[id as usize];
        std::println!("node{} tag={} id={} class={} display={} width={:?} height={:?} grid={:?}/{} unsupported={}",id,e.text(n.tag),e.text(n.id),e.text(n.class),n.style.display,n.style.width,n.style.height,n.style.grid.columns,n.style.grid.count,n.style.grid.unsupported);
        let mut parent = n.parent;
        while parent != NONE {
            let p = e.nodes[parent as usize];
            std::println!(
                "ancestor{} {}.{} display={} width={:?} grid={:?}",
                parent,
                e.text(p.tag),
                e.text(p.class),
                p.style.display,
                p.style.width,
                p.style.grid.columns
            );
            parent = p.parent;
        }
        for rule in &e.rules[..e.rule_count] {
            if e.text(rule.selector)
                .split(',')
                .any(|s| e.selector(id, s.trim()).is_some())
            {
                std::println!(
                    "matched {} {{{}}}",
                    e.text(rule.selector),
                    e.text(rule.declarations)
                );
            }
        }
    }
    print_measurement_trace(&e);
    assert!(result.is_ok(), "{result:?}");
    assert!(e.paint_count > 100, "unchanged page must actually paint");
    assert!(e.layout_work().0 <= 20_000);
}
#[test]
fn positioned_boxes_use_real_containing_blocks_preserve_flow_and_fixed_paints() {
    with_engine(|e, _| {
        e.parse(
            include_bytes!("../../../tools/fixtures/positioned-layout.html"),
            false,
            entity,
        )
        .unwrap();
        e.set_viewport(400, 200);
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        for (name, rect) in [
            (
                "container",
                BoxRect {
                    x: 10,
                    y: 25,
                    w: 200,
                    h: 100,
                },
            ),
            (
                "normal",
                BoxRect {
                    x: 10,
                    y: 25,
                    w: 100,
                    h: 20,
                },
            ),
            (
                "absolute",
                BoxRect {
                    x: 100,
                    y: 35,
                    w: 40,
                    h: 20,
                },
            ),
            (
                "fixed",
                BoxRect {
                    x: 0,
                    y: 0,
                    w: 400,
                    h: 44,
                },
            ),
            (
                "fit",
                BoxRect {
                    x: 192,
                    y: 111,
                    w: 18,
                    h: 14,
                },
            ),
            (
                "after",
                BoxRect {
                    x: 0,
                    y: 120,
                    w: 400,
                    h: 10,
                },
            ),
            (
                "label",
                BoxRect {
                    x: 91,
                    y: 130,
                    w: 18,
                    h: 14,
                },
            ),
        ] {
            assert_eq!(
                e.nodes[e.find_id(name).unwrap() as usize].bounds,
                rect,
                "{name}"
            );
        }
        assert_eq!(e.hit(101, 36), e.find_id("fixed"));
        assert_eq!(e.hit_scrolled(101, 36, 100), e.find_id("fixed"));
        assert_eq!(e.hit_scrolled(92, 31, 100), e.find_id("fixed"));
        assert_eq!(e.hit_scrolled(92, 51, 80), e.find_id("label"));
        assert_eq!(e.hit(92, 131), e.find_id("label"));
        assert!(e.paints[..e.paint_count]
            .iter()
            .filter(|p| p.node == e.find_id("fixed").unwrap())
            .all(|p| p.fixed));
        let wrapped = e.find_id("wrapped").unwrap();
        let owner = e.nodes[wrapped as usize].first;
        let lines: std::vec::Vec<_> = e.paints[..e.paint_count]
            .iter()
            .filter(|p| p.owner == owner)
            .map(|p| (p.rect.x, p.rect.y, p.rect.w))
            .collect();
        assert_eq!(lines, [(16, 158, 18), (7, 172, 36)]);
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[e.find_id("fixed").unwrap() as usize].bounds.w, 300);
    });
}

#[test]
fn relative_lengths_calc_and_indefinite_percent_heights_recompute_after_mutation() {
    with_engine(|e, _| {
        e.parse(b"<style>html,body{font-size:10px} #out{width:200px;height:100px} #a{width:calc(50% + 2rem);height:50%} #b{width:10vw;height:10vh} #c{height:50%}</style><div id='out'><div id='a'></div></div><div id='b'></div><div><div id='c'>C</div></div>",false,entity).unwrap();
        e.set_viewport(400, 200);
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        let a = e.find_id("a").unwrap();
        let b = e.find_id("b").unwrap();
        assert_eq!(e.nodes[a as usize].bounds.w, 120);
        assert_eq!(e.nodes[a as usize].bounds.h, 50);
        assert_eq!(e.nodes[b as usize].bounds.w, 40);
        assert_eq!(e.nodes[b as usize].bounds.h, 20);
        assert_eq!(e.nodes[e.find_id("c").unwrap() as usize].bounds.h, 14);
        e.set_style(e.find_id("out").unwrap(), "width", "300px")
            .unwrap();
        e.set_viewport(500, 300);
        e.layout(500, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[a as usize].bounds.w, 170);
        assert_eq!(
            e.nodes[b as usize].bounds,
            BoxRect {
                x: 0,
                y: 100,
                w: 50,
                h: 30
            }
        );
        e.set_style(a, "width", "calc(100% - 100% + 10px)").unwrap();
        e.layout(500, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[a as usize].bounds.w, 10);
    });
}

#[test]
fn flex_limits_relative_children_and_out_of_flow_items_do_not_corrupt_targets() {
    with_engine(|e, _| {
        e.parse(b"<div id='row' style='display:flex;width:200px;min-height:40px;align-items:center'><a id='a' style='width:50px;max-width:60px;height:10px;flex-grow:1;min-width:0;position:relative;left:5px'></a><a id='b' style='width:50px;height:10px;flex-grow:1;min-width:0'></a><a id='fixed' style='position:fixed;left:0;top:0;width:10px;height:10px'></a></div>",false,entity).unwrap();
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[e.find_id("row").unwrap() as usize].bounds.h, 40);
        assert_eq!(
            e.nodes[e.find_id("a").unwrap() as usize].bounds,
            BoxRect {
                x: 5,
                y: 15,
                w: 60,
                h: 10
            }
        );
        assert_eq!(
            e.nodes[e.find_id("b").unwrap() as usize].bounds,
            BoxRect {
                x: 60,
                y: 15,
                w: 140,
                h: 10
            }
        );
    });
}

#[test]
fn positioning_stretches_insets_and_preserves_equal_z_context_tree_order() {
    with_engine(|e, _| {
        e.parse(b"<div style='position:relative;width:200px;height:100px'><a id='stretch' href='/s' style='position:absolute;left:10px;right:20px;top:5px;bottom:15px;background:red'></a></div><div style='position:fixed;left:0;top:0;width:20px;height:20px;z-index:0'><a href='/first' style='position:absolute;left:0;top:0;width:20px;height:20px;z-index:10;background:blue'></a></div><a id='last' href='/last' style='position:fixed;left:0;top:0;width:20px;height:20px;z-index:0;background:green'></a>",false,entity).unwrap();
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(
            e.nodes[e.find_id("stretch").unwrap() as usize].bounds,
            BoxRect {
                x: 10,
                y: 5,
                w: 170,
                h: 80
            }
        );
        assert_eq!(e.hit(1, 1), e.find_id("last"));
        let page = std::format!(
            "{}<span>deep</span>{}",
            "<div style='position:relative;z-index:1'>".repeat(5),
            "</div>".repeat(5)
        );
        e.parse(page.as_bytes(), false, entity).unwrap();
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        assert!(e.paints[..e.paint_count]
            .iter()
            .any(|p| e.text(p.text) == "deep"));
        e.parse(b"<div>recovered</div>", false, entity).unwrap();
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
    });
}

#[test]
fn signed_margins_auto_centering_and_grid_percent_sizes_have_real_geometry() {
    with_engine(|e, _| {
        e.parse(b"<div id='center' style='width:100px;height:20px;margin:0 auto'></div><div id='negative' style='height:20px;margin-left:-5px'></div><div style='display:grid;width:200px;height:40px;grid-template-columns:1fr'><a id='item' style='width:50%;height:50%;margin:auto'></a></div>",false,entity).unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(
            e.nodes[e.find_id("center").unwrap() as usize].bounds,
            BoxRect {
                x: 100,
                y: 0,
                w: 100,
                h: 20
            }
        );
        assert_eq!(
            e.nodes[e.find_id("negative").unwrap() as usize].bounds.x,
            -5
        );
        assert_eq!(
            e.nodes[e.find_id("item").unwrap() as usize].bounds,
            BoxRect {
                x: 50,
                y: 50,
                w: 100,
                h: 20
            }
        );
        e.set_style(
            e.find_id("center").unwrap(),
            "height",
            "calc(1000000px + 1000000px)",
        )
        .unwrap();
        assert_eq!(
            e.layout(300, Metrics::fixed(advance, height)),
            Err(Error::LayoutSize)
        );
        e.parse(b"<div>Recovered</div>", false, entity).unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
    });
}

#[test]
fn pathological_grid_recursion_reports_stack_budget_before_native_stack_overflow() {
    with_engine(|e, _| {
        let page = std::format!(
            "{}<span>content</span>{}",
            "<div style='display:grid;width:100px;min-width:0'>".repeat(24),
            "</div>".repeat(24)
        );
        e.parse(page.as_bytes(), false, entity).unwrap();
        assert_eq!(
            e.layout(300, Metrics::fixed(advance, height)),
            Err(Error::LayoutStack)
        );
        e.parse(
            b"<div style='display:grid;width:100px'><span>recovered</span></div>",
            false,
            entity,
        )
        .unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
    });
}
#[test]
fn background_alpha_aliases_clamp_and_opaque_overrides_do_not_retain_transparency() {
    with_engine(|e, _| {
        e.parse(
            br#"<style>
        #opaque {width:20px;height:20px;background:rgba(1,2,3,.1);background:rgba(1 2 3)}
        #red {width:20px;height:20px;background:rgb(255,0,0,200%)}
        #green {width:20px;height:20px;background:#00ff0040}
        #invalid {background:blue;background:rgb(1,2,3 / .5)}
        #border {width:140px;height:140px;border:100px solid red;border-radius:70px}
        </style><div id="opaque"></div><div id="red"></div><div id="green"></div>
        <div id="invalid"></div><div id="border"></div>"#,
            false,
            entity,
        )
        .unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        for (color, alpha) in [(0x010203, 255), (0xff0000, 255), (0x00ff00, 64)] {
            assert!(e.paints[..e.paint_count]
                .iter()
                .any(|p| p.color == color && p.alpha == alpha && p.stroke == 0));
        }
        assert_eq!(
            e.nodes[e.find_id("invalid").unwrap() as usize]
                .style
                .background,
            Some(0x0000ff)
        );
        assert!(e.css_ignored > 0);
        assert!(e.paints[..e.paint_count]
            .iter()
            .any(|p| p.color == 0xff0000 && p.stroke == 64));
    });
}

#[test]
fn translucent_backgrounds_and_rounded_borders_preserve_cascade_and_all_layout_modes() {
    with_engine(|e, _| {
        e.parse(br#"<style>
        #round {width:40px;height:40px;background:rgba(255,0,0,.5)!important;border:6px solid #00ff00;border-radius:10px}
        .round {background:blue;border-radius:20px}
        #round {background:rgba(255,0,0,nope);border-radius:-2px}
        #flex {display:flex;width:40px;height:40px;background:rgb(0 255 0 / 25%);border-radius:8px;border:2px solid blue}
        #grid {display:grid;width:40px;height:40px;background:#00f8;border-radius:9px;border:2px solid green}
        #column {display:flex;flex-direction:column;width:40px;background:#f008;border-radius:7px;border:2px solid green}
        #clear {background:rgba(255,0,0,-.5)}
        </style><div id="round" class="round"></div><div id="flex"></div><div id="grid"></div><div id="column"><span>X</span></div><div id="clear"></div>"#, false, entity).unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        for (id, color, alpha, radius, stroke) in [
            ("round", 0xff0000, 128, 10, 6),
            ("flex", 0x00ff00, 64, 8, 2),
            ("grid", 0x0000ff, 136, 9, 2),
            ("column", 0xff0000, 136, 7, 2),
        ] {
            let node = e.find_id(id).unwrap() as usize;
            assert_eq!(e.nodes[node].style.background, Some(color));
            assert_eq!(e.nodes[node].style.background_alpha, Some(alpha));
            assert_eq!(e.nodes[node].style.border_radius, radius);
            assert!(e.paints[..e.paint_count]
                .iter()
                .any(|p| p.color == color && p.alpha == alpha && p.radius == radius));
            assert!(e.paints[..e.paint_count]
                .iter()
                .any(|p| p.radius == radius && p.stroke == stroke));
        }
        assert_eq!(
            e.nodes[e.find_id("clear").unwrap() as usize]
                .style
                .background,
            None
        );
        assert!(e.css_ignored >= 2);
        e.parse(b"<div id='fresh'>fresh</div>", false, entity)
            .unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        let fresh = e.nodes[e.find_id("fresh").unwrap() as usize].style;
        assert_eq!(fresh.background_alpha, None);
        assert_eq!(fresh.border_radius, 0);
    });
}

#[test]
fn typography_cascades_and_keeps_line_boxes_and_utf8_hit_geometry() {
    with_engine(|e, _| {
        e.parse(
            br#"<style>
            body { font-family: "SF Pro Display", sans-serif; font-weight: 600; line-height: 1.25 }
            #hero { line-height:60px; font-size:56px }
            #hero { font-weight:400 }
            #hero { font-weight:600 !important }
            #child { font-size:24px }
            #absolute { line-height:125%; font-size:16px }
            #absolute span { font-size:24px }
            </style><a id="hero" href="/next">AB</a><div id="child">C</div>
            <div id="absolute"><span id="nested">D</span></div>"#,
            false,
            entity,
        )
        .unwrap();
        e.layout(
            1000,
            Metrics {
                advance: crate::ui::web_text_advance,
                height: crate::ui::web_text_height,
                fonts: None,
            },
        )
        .unwrap();
        let hero = e.find_id("hero").unwrap();
        let style = e.nodes[hero as usize].style;
        assert_eq!(style.font, 56);
        assert_eq!(style.font_weight, 600);
        assert_eq!(e.text(style.font_family), "\"SF Pro Display\", sans-serif");
        let paint = e.paints[..e.paint_count]
            .iter()
            .find(|p| p.node == hero && p.font != 0)
            .unwrap();
        assert_eq!((paint.rect.w, paint.rect.h), (68, 60));
        assert!(paint.rect.contains(paint.rect.x + 67, paint.rect.y + 59));
        assert_eq!(e.nodes[paint.text_node as usize].style.font_weight, 600);
        let child = e.find_id("child").unwrap();
        assert_eq!(e.nodes[child as usize].style.line_height.pixels(24, 30), 30);
        let nested = e.find_id("nested").unwrap();
        assert_eq!(
            e.nodes[nested as usize].style.line_height,
            fonts::LineHeight::Pixels(20)
        );
        e.parse(b"<p id='fresh'>fresh</p>", false, entity).unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        let fresh = e.nodes[e.find_id("fresh").unwrap() as usize].style;
        assert_eq!(fresh.font_family, Span::default());
        assert_eq!(fresh.font_weight, 400);
        assert_eq!(fresh.line_height, fonts::LineHeight::Normal);
    });
}

#[test]
fn invalid_font_metadata_preserves_inherited_values_and_reports_ignored_css() {
    with_engine(|e, _| {
        e.parse(
            br#"<div style="font-weight:700;line-height:32px;font-family:monospace">
            <span id="child" style="font-weight:1001;line-height:-2;font-family:a,,b">AB</span>
            </div>"#,
            false,
            entity,
        )
        .unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        let child = e.nodes[e.find_id("child").unwrap() as usize].style;
        assert_eq!(child.font_weight, 700);
        assert_eq!(child.line_height, fonts::LineHeight::Pixels(32));
        assert_eq!(e.text(child.font_family), "monospace");
        assert!(e.css_ignored >= 3);
    });
}

#[test]
fn responsive_grid_geometry_and_interaction_follow_tracks_and_flow() {
    with_engine(|e, _| {
        e.parse(
            include_bytes!("../../../tools/fixtures/responsive-grid.html"),
            false,
            entity,
        )
        .unwrap();
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        for (name, rect) in [
            (
                "a",
                BoxRect {
                    x: 0,
                    y: 0,
                    w: 96,
                    h: 20,
                },
            ),
            (
                "b",
                BoxRect {
                    x: 106,
                    y: 0,
                    w: 194,
                    h: 30,
                },
            ),
            (
                "c",
                BoxRect {
                    x: 0,
                    y: 40,
                    w: 96,
                    h: 40,
                },
            ),
            (
                "after",
                BoxRect {
                    x: 0,
                    y: 80,
                    w: 400,
                    h: 10,
                },
            ),
        ] {
            assert_eq!(
                e.nodes[e.find_id(name).unwrap() as usize].bounds,
                rect,
                "{name}"
            );
        }
        assert_eq!(e.hit(107, 1), e.find_id("b"));
        e.layout(350, Metrics::fixed(advance, height)).unwrap();
        for (name, y, h) in [("a", 0, 20), ("b", 30, 30), ("c", 70, 40)] {
            assert_eq!(
                e.nodes[e.find_id(name).unwrap() as usize].bounds,
                BoxRect { x: 0, y, w: 300, h }
            );
        }
        assert_eq!(e.nodes[e.find_id("after").unwrap() as usize].bounds.y, 110);
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[e.find_id("b").unwrap() as usize].bounds.x, 106);
    });
}

#[test]
fn media_nested_conditions_recompute_cascade_without_readmitting_rules() {
    with_engine(|e, _| {
        e.parse(b"<style>#a{height:10px} @media(max-width:400px){#a{height:20px!important} @media(min-height:600px){#a{width:80px}}} @media print{#a{height:999px}} #a{height:30px}</style><div id='a'></div>",false,entity).unwrap();
        assert_eq!(e.rule_count, 5);
        assert_eq!(e.css_ignored, 0);
        e.set_viewport(400, 600);
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        let a = e.find_id("a").unwrap() as usize;
        assert_eq!(
            e.nodes[a].bounds,
            BoxRect {
                x: 0,
                y: 0,
                w: 80,
                h: 20
            }
        );
        e.set_viewport(400, 599);
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[a].bounds.w, 400);
        e.layout(401, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[a].bounds.h, 30);
        assert_eq!(e.rule_count, 5);
        e.external_stylesheet(b"@media(min-width:401px){#a{height:40px}}")
            .unwrap();
        e.layout(401, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[a].bounds.h, 40);
    });
}

#[test]
fn scoped_variables_use_per_element_cascade_and_definition_scope_after_mutation() {
    with_engine(|e, _| {
        e.parse(b"<style>:root{--h:10px;--alias:var(--h)} .local{--h:20px} #a{height:var(--h)} #b{height:var(--alias)} .local{--h:30px!important}</style><div class='local'><div id='a'></div><div id='b'></div></div>",false,entity).unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        let a = e.find_id("a").unwrap();
        let b = e.find_id("b").unwrap();
        assert_eq!(e.nodes[a as usize].bounds.h, 30);
        assert_eq!(e.nodes[b as usize].bounds.h, 10);
        e.set_style(a, "--h", "40px").unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[a as usize].bounds.h, 40);
        e.set_style(a, "--h", "var(--h)").unwrap();
        e.set_style(a, "height", "var(--h, 50px)").unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[a as usize].bounds.h, 50);
    });
}

#[test]
fn structural_selectors_combinators_and_backtracking_ignore_text_siblings() {
    with_engine(|e, _| {
        e.parse(b"<div class='a'><div class='b'><div><div class='b'><i id='target'></i></div></div></div><span id='first'></span>text<span id='last'></span></div>",false,entity).unwrap();
        let target = e.find_id("target").unwrap();
        let first = e.find_id("first").unwrap();
        let last = e.find_id("last").unwrap();
        assert_eq!(e.selector(target, ".a > .b i"), Some(21));
        assert_eq!(e.selector(last, ".a > span:last-child"), Some(21));
        assert_eq!(e.selector(last, "#first + span:nth-child(3)"), Some(111));
        assert_eq!(e.selector(last, ".b ~ span"), Some(11));
        assert_eq!(e.selector(first, "span:first-child"), None);
        assert_eq!(e.selector(target, "i:only-child:empty"), Some(21));
    });
}

#[test]
fn grid_explicit_unsupported_placement_is_an_error_not_fake_auto_placement() {
    with_engine(|e, _| {
        for (container, child) in [
            ("", "grid-column:2"),
            ("grid-template-columns:repeat(9,1fr)", ""),
            ("grid-auto-flow:column", ""),
            ("grid-template-columns:1fr", "grid-column:2"),
        ] {
            let page = std::format!(
                "<div style='display:grid;{container}'><div style='{child}'>item</div></div>"
            );
            e.parse(page.as_bytes(), false, entity).unwrap();
            assert_eq!(
                e.layout(300, Metrics::fixed(advance, height)),
                Err(Error::GridSizing)
            );
            if child.is_empty() {
                assert!(e.css_ignored > 0);
            }
        }
        e.parse(
            b"<div style='display:grid;grid-column:2'><div>item</div></div>",
            false,
            entity,
        )
        .unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
    });
}

#[test]
fn optional_attribute_arena_matches_values_and_reports_exhaustion() {
    let mut nodes = vec![Node::EMPTY; 32];
    let mut rules = vec![Rule::EMPTY; 8];
    let mut paints = vec![Paint::EMPTY; 32];
    let mut strings = vec![0; 8192];
    let mut attributes = vec![Attribute::EMPTY; 24];
    let mut e = Engine::new(&mut nodes, &mut rules, &mut paints, &mut strings)
        .with_attributes(&mut attributes);
    e.parse(b"<style>[data-label='a,b'][data-state~='ready']{height:20px} [DATA-LANG|='en' i]{width:90px}</style><div id='a' data-label='a,b' data-state='new ready' data-lang='EN-us' empty></div>",false,entity).unwrap();
    e.layout(300, Metrics::fixed(advance, height)).unwrap();
    let a = e.find_id("a").unwrap();
    assert_eq!(
        e.nodes[a as usize].bounds,
        BoxRect {
            x: 0,
            y: 0,
            w: 90,
            h: 20
        }
    );
    for selector in [
        "[empty]",
        "[data-label^='a']",
        "[data-label$='b']",
        "[data-label*=',']",
        "[data-lang='EN-us' s]",
    ] {
        assert_eq!(e.selector(a, selector), Some(10), "{selector}");
    }
    assert_eq!(e.selector(a, "[data-label*='']"), None);
    assert_eq!(e.selector(a, "[data-lang='en-us' s]"), None);
    let changed = e.store(b"changed").unwrap();
    e.nodes[a as usize].id = changed;
    assert_eq!(e.selector(a, "[id='changed']"), Some(10));
    assert_eq!(e.selector(a, "[id='a']"), None);
    e.set_attribute(a, "data-state", "old").unwrap();
    e.set_attribute(a, "new-flag", "").unwrap();
    e.set_attribute(a, "id", "").unwrap();
    assert_eq!(e.selector(a, "[data-state~='ready']"), None);
    assert_eq!(e.selector(a, "[new-flag]"), Some(10));
    assert_eq!(e.selector(a, "[id='']"), Some(10));
    let page = std::format!("<div {}></div>", "a='x' ".repeat(25));
    e.parse(page.as_bytes(), false, entity).unwrap();
    assert_eq!(e.attribute(1, "a"), Some("x"));
    let used = e.used;
    assert_eq!(e.set_attribute(1, "a", "changed"), Err(Error::Attributes));
    assert_eq!(e.remove_attribute(1, "a"), Err(Error::Attributes));
    assert_eq!(e.used, used);
    assert_eq!(e.attribute(1, "a"), Some("x"));
    e.parse(b"<div id='recovered'></div>", false, entity)
        .unwrap();
    assert_eq!(e.attribute_count, 1);
    assert_eq!(
        e.attribute(e.find_id("recovered").unwrap(), "id"),
        Some("recovered")
    );
    with_engine(|e, _| {
        e.parse(
            b"<style>[data-x]{height:999px}</style><div data-x></div>",
            false,
            entity,
        )
        .unwrap();
        assert_eq!(e.rule_count, 0);
        assert!(e.css_ignored > 0);
    });
}

#[test]
fn retained_attribute_overflow_preserves_body_rendering_queries_and_reset() {
    let mut nodes = vec![Node::EMPTY; 512];
    let mut rules = vec![Rule::EMPTY; 128];
    let mut paints = vec![Paint::EMPTY; 4096];
    let mut strings = vec![0; 98304];
    let mut attributes = vec![Attribute::EMPTY; 128];
    let mut e = Engine::new(&mut nodes, &mut rules, &mut paints, &mut strings)
        .with_attributes(&mut attributes);
    let page = std::format!(
        "<head>{}</head><body><a id='visible' href='/next' DATA-LABEL='a&amp;b' empty>visible</a>{}</body>",
        "<meta name='description' content='head'>".repeat(65),
        "<p data-state='ready'>body</p>".repeat(300)
    );
    e.set_scripting(true);
    assert_eq!(
        e.parse_markup(page.as_bytes(), false, entity),
        Err(Error::Nodes)
    );
    assert_eq!(e.count, 512);
    let visible = e.find_id("visible").unwrap();
    assert_eq!(e.attribute(visible, "data-label"), Some("a&b"));
    assert_eq!(e.attribute(visible, "empty"), Some(""));
    assert_eq!(e.attribute(visible, "missing"), None);
    assert_eq!(e.selector(visible, "[data-label='a&b'][empty]"), Some(20));
    assert_eq!(e.attribute(visible, "href"), Some("/next"));
    e.layout(1056, Metrics::fixed(advance, height)).unwrap();
    assert!(e.paints[..e.paint_count]
        .iter()
        .any(|p| e.text(p.text) == "visible"));
    let used = e.used;
    assert_eq!(
        e.set_attribute(visible, "data-label", "wrong"),
        Err(Error::Attributes)
    );
    assert_eq!(e.remove_attribute(visible, "empty"), Err(Error::Attributes));
    assert_eq!(e.used, used);
    assert_eq!(e.attribute(visible, "data-label"), Some("a&b"));
    e.parse_markup(b"<p id='fresh'>fresh</p>", false, entity)
        .unwrap();
    assert_eq!(e.attribute_count, 1);
    assert_eq!(e.find_id("visible"), None);
    assert_eq!(e.attribute(e.find_id("fresh").unwrap(), "empty"), None);
}

#[test]
fn packed_attribute_storage_exhaustion_is_explicit_and_recovers() {
    let mut nodes = vec![Node::EMPTY; 16];
    let mut rules = vec![Rule::EMPTY; 8];
    let mut paints = vec![Paint::EMPTY; 16];
    let mut strings = vec![0; 256];
    let mut attributes = vec![Attribute::EMPTY; 1];
    let mut e = Engine::new(&mut nodes, &mut rules, &mut paints, &mut strings)
        .with_attributes(&mut attributes);
    let html = std::format!("<p a='x' b='{}'>body</p>", "y".repeat(256));
    assert_eq!(
        e.parse_markup(html.as_bytes(), false, entity),
        Err(Error::Strings)
    );
    e.parse_markup(b"<p a='x' b='y' empty>body</p>", false, entity)
        .unwrap();
    assert_eq!(e.attribute(1, "b"), Some("y"));
    assert_eq!(e.attribute(1, "empty"), Some(""));
    assert_eq!(e.attribute(1, "missing"), None);
    assert_eq!(e.set_attribute(1, "b", "z"), Err(Error::Attributes));
    assert_eq!(e.attribute(1, "b"), Some("y"));
}

#[test]
#[ignore = "manual unchanged HTML default-budget proof via MINIK_ATTRIBUTE_SNAPSHOT"]
fn retained_attribute_default_snapshot_probe() {
    let html = std::fs::read(std::env::var("MINIK_ATTRIBUTE_SNAPSHOT").unwrap()).unwrap();
    let mut nodes = vec![Node::EMPTY; 512];
    let mut rules = vec![Rule::EMPTY; 192];
    let mut paints = vec![Paint::EMPTY; 4096];
    let mut strings = vec![0; 98304];
    let mut attributes = vec![Attribute::EMPTY; 128];
    let mut e = Engine::new(&mut nodes, &mut rules, &mut paints, &mut strings)
        .with_attributes(&mut attributes);
    e.set_scripting(true);
    assert_eq!(e.parse_markup(&html, false, entity), Err(Error::Nodes));
    assert_eq!(e.count, 512);
    for id in 0..e.count {
        if e.nodes[id].stylesheet && e.text(e.nodes[id].tag) == "style" {
            e.stylesheet(e.nodes[id].text).unwrap();
        }
    }
    e.layout(1056, Metrics::fixed(advance, height)).unwrap();
    assert!(e.paint_count > 0);
    assert!(e.nodes[..e.count].iter().any(|n| e.text(n.tag) == "body"));
    let links = e.nodes[..e.count]
        .iter()
        .filter(|n| e.text(n.tag) == "a" && n.href.len > 0)
        .count();
    assert!(links > 0);
    std::eprintln!("attribute snapshot: nodes={} paints={} links={} arena={} strings={}/98304 Node={} Engine={}",
        e.count, e.paint_count, links, e.attribute_count, e.used,
        core::mem::size_of::<Node>(), core::mem::size_of::<Engine>());
}

#[test]
fn min_content_grid_and_structural_has_center_a_real_content_group() {
    with_engine(|e, _| {
        e.parse(b"<style>#ctas{font-family:serif;font-weight:600}.ctas{display:grid;width:200px;justify-content:center;column-gap:10px}.ctas:has(:nth-child(2)){grid-template-columns:min-content min-content}</style><div id='ctas' class='ctas'><a id='a' href='/a'>ABC</a><a id='b' href='/b'>DE</a></div>",false,entity).unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.css_ignored, 0);
        let ctas = e.find_id("ctas").unwrap();
        assert_eq!(e.text(e.nodes[ctas as usize].style.font_family), "serif");
        assert_eq!(e.nodes[ctas as usize].style.font_weight, 600);
        assert_eq!(
            e.nodes[e.find_id("a").unwrap() as usize].bounds,
            BoxRect {
                x: 75,
                y: 0,
                w: 24,
                h: 18
            }
        );
        assert_eq!(
            e.nodes[e.find_id("b").unwrap() as usize].bounds,
            BoxRect {
                x: 109,
                y: 0,
                w: 16,
                h: 18
            }
        );
        let ctas = e.find_id("ctas").unwrap();
        assert_eq!(e.selector(ctas, ".ctas:has(:nth-child(3))"), None);
        e.set_text(ctas, e.nodes[e.find_id("a").unwrap() as usize].text)
            .unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[ctas as usize].style.grid.count, 1);
    });
}

#[test]
fn pathological_selector_backtracking_returns_an_explicit_resource_error() {
    with_engine(|e, _| {
        let page = std::format!(
            "<style>.missing {} i{{height:10px}}</style>{}<i></i>{}",
            ".a ".repeat(10),
            "<div class='a'>".repeat(20),
            "</div>".repeat(20)
        );
        e.parse(page.as_bytes(), false, entity).unwrap();
        assert_eq!(
            e.layout(300, Metrics::fixed(advance, height)),
            Err(Error::SelectorOperations)
        );
        e.parse(b"<div>Recovered</div>", false, entity).unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
    });
}

#[test]
fn fractional_pixel_values_rgb_and_media_boundaries_are_not_integer_only() {
    with_engine(|e, _| {
        e.parse(b"<style>#a{width:20.5px;height:10.25px;color:rgb(29,29,31);background:rgb(100% 50% 0%)} @media(max-width:400.5px){#a{height:30px}} @media(min-width:400.5px){#a{height:40px}}</style><div id='a'>A</div>",false,entity).unwrap();
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        let a = e.find_id("a").unwrap() as usize;
        assert_eq!(e.nodes[a].bounds.w, 21);
        assert_eq!(e.nodes[a].bounds.h, 30);
        assert_eq!(e.nodes[a].style.color, 0x1d1d1f);
        assert_eq!(e.nodes[a].style.background, Some(0xff8000));
        e.layout(401, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[a].bounds.h, 40);
        e.set_style(a as u16, "width", "2147483.647px").unwrap();
        assert_eq!(
            e.layout(401, Metrics::fixed(advance, height)),
            Err(Error::LayoutSize)
        );
        e.set_style(a as u16, "width", "21px").unwrap();
        e.layout(401, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[a].bounds.w, 21);
    });
}

#[test]
fn flex_geometry_matches_independent_browser_fixture_and_hitboxes() {
    with_engine(|e, _| {
        e.parse(
            include_bytes!("../../../tools/fixtures/flex.html"),
            false,
            entity,
        )
        .unwrap();
        e.layout(500, Metrics::fixed(advance, height)).unwrap();
        for (id, expected) in [
            (
                "a",
                BoxRect {
                    x: 10,
                    y: 50,
                    w: 40,
                    h: 20,
                },
            ),
            (
                "b",
                BoxRect {
                    x: 115,
                    y: 45,
                    w: 60,
                    h: 30,
                },
            ),
            (
                "c",
                BoxRect {
                    x: 240,
                    y: 40,
                    w: 50,
                    h: 40,
                },
            ),
            (
                "d",
                BoxRect {
                    x: 0,
                    y: 120,
                    w: 53,
                    h: 20,
                },
            ),
            (
                "e",
                BoxRect {
                    x: 53,
                    y: 120,
                    w: 67,
                    h: 20,
                },
            ),
            (
                "f",
                BoxRect {
                    x: 80,
                    y: 185,
                    w: 20,
                    h: 20,
                },
            ),
            (
                "g",
                BoxRect {
                    x: 80,
                    y: 215,
                    w: 20,
                    h: 20,
                },
            ),
        ] {
            let node = e.find_id(id).unwrap() as usize;
            assert_eq!(e.nodes[node].bounds, expected, "{id}");
        }
        let a = e.find_id("a").unwrap();
        assert!(e.paints[..e.paint_count]
            .iter()
            .any(|p| p.node == a && p.rect.contains(11, 51)));
    });
}

#[test]
fn flex_growth_auto_margins_hidden_items_and_unsafe_overflow_are_real() {
    with_engine(|e, _| {
        e.parse(b"<style>.row{display:flex;width:200px;height:40px;gap:0} .row div{height:20px;min-width:0} #a{width:40px;flex-grow:1} #b{width:60px;flex-grow:3} #hidden{display:none}</style><div class='row'><div id='a'>A</div><div id='hidden'>hidden</div><div id='b'>B</div></div>",false,entity).unwrap();
        e.layout(500, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[e.find_id("a").unwrap() as usize].bounds.w, 65);
        assert_eq!(
            e.nodes[e.find_id("b").unwrap() as usize].bounds,
            BoxRect {
                x: 65,
                y: 0,
                w: 135,
                h: 20
            }
        );
        e.parse(b"<div style='display:flex;width:200px;height:40px'><div id='a' style='width:40px;height:20px'>A</div><div id='b' style='width:40px;height:20px;margin-left:auto'>B</div></div>",false,entity).unwrap();
        e.layout(500, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[e.find_id("b").unwrap() as usize].bounds.x, 160);
        e.parse(b"<div style='display:flex;width:200px;height:40px;justify-content:center'><div id='a' style='width:150px;height:20px;flex-shrink:0'>A</div><div id='b' style='width:150px;height:20px;flex-shrink:0'>B</div></div>",false,entity).unwrap();
        e.layout(500, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[e.find_id("a").unwrap() as usize].bounds.x, -50);
        assert_eq!(e.nodes[e.find_id("b").unwrap() as usize].bounds.x, 100);
    });
}

#[test]
fn unsupported_wrapping_or_alignment_does_not_claim_flex_layout() {
    with_engine(|e, _| {
        for property in [
            "flex-wrap:wrap",
            "flex-direction:sideways",
            "align-items:baseline",
            "justify-content:safe center",
        ] {
            let page = std::format!(
                "<div id='out' style='display:flex;{property}'><p>Preserved</p></div>"
            );
            e.parse(page.as_bytes(), false, entity).unwrap();
            e.layout(300, Metrics::fixed(advance, height)).unwrap();
            assert_eq!(
                e.nodes[e.find_id("out").unwrap() as usize].style.display,
                2,
                "{property}"
            );
            assert!(e.css_ignored > 0);
        }
        e.parse(b"<div id='out' style='display:flex;flex-wrap:wrap;flex-wrap:nowrap;gap:4px invalid'><p>Preserved</p></div>",false,entity).unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[e.find_id("out").unwrap() as usize].style.display, 3);
        assert_eq!(
            e.nodes[e.find_id("out").unwrap() as usize].style.flex.gap,
            [0; 2]
        );
        e.parse(b"<div id='out' style='display:flex;flex-direction:row-reverse!important;flex-direction:row'>Preserved</div>",false,entity).unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[e.find_id("out").unwrap() as usize].style.display, 3);
        assert_eq!(
            e.nodes[e.find_id("out").unwrap() as usize]
                .style
                .flex
                .direction,
            2
        );
    });
}

#[test]
fn flex_measurement_does_not_consume_or_overwrite_the_real_paint_budget() {
    let mut nodes = [Node::EMPTY; 32];
    let mut rules = [Rule::EMPTY; 8];
    let mut paints = [Paint::EMPTY; 3];
    let mut strings = [0; 4096];
    let mut e = Engine::new(&mut nodes, &mut rules, &mut paints, &mut strings);
    e.parse(b"<p>Before</p><div style='display:flex;width:200px;height:40px'><span>A</span><span>B</span></div>",false,entity).unwrap();
    e.layout(300, Metrics::fixed(advance, height)).unwrap();
    assert_eq!(e.paint_count, 3);
    assert_eq!(e.text(e.paints[0].text), "Before");
    assert_eq!(e.text(e.paints[1].text), "A");
    assert_eq!(e.text(e.paints[2].text), "B");
}

#[test]
fn pathological_nested_flex_exhausts_bounded_work_and_can_reset() {
    with_engine(|e, _| {
        let page = std::format!(
            "{}<span>content</span>{}",
            "<div style='display:flex'>".repeat(10),
            "</div>".repeat(10)
        );
        e.parse(page.as_bytes(), false, entity).unwrap();
        assert_eq!(
            e.layout(300, Metrics::fixed(advance, height)),
            Err(Error::LayoutOperations)
        );
        assert_eq!(e.layout_work().0, 20_001);
        e.parse(
            b"<div style='display:flex;width:100px'><span>Recovered</span></div>",
            false,
            entity,
        )
        .unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert!(e.paints[..e.paint_count]
            .iter()
            .any(|p| e.text(p.text) == "Recovered"));
        let page = std::format!(
            "{}<span>{}</span>{}",
            "<div style='display:flex'>".repeat(4),
            "a".repeat(20_001),
            "</div>".repeat(4)
        );
        e.parse(page.as_bytes(), false, entity).unwrap();
        assert_eq!(
            e.layout(300, Metrics::fixed(advance, height)),
            Err(Error::LayoutMeasurements)
        );
    });
}

#[test]
fn flex_automatic_minimum_preserves_words_across_inline_nodes_and_zero_sizes() {
    with_engine(|e, _| {
        e.parse(b"<div style='display:flex;width:30px;font-size:16px'><div id='item'><span>ABCD</span><span>EFGH</span></div></div>",false,entity).unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(
            e.nodes[e.find_id("item").unwrap() as usize].bounds.w,
            8 * advance(16)
        );
        e.parse(b"<div style='display:flex;width:0px;height:20px'><div id='item' style='width:80px;min-width:0;height:20px'>A</div></div>",false,entity).unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[e.find_id("item").unwrap() as usize].bounds.w, 0);
        e.parse(b"<div style='display:flex;width:150px;height:20px;font-size:16px'><div id='a' style='flex-grow:1;flex-basis:0px'>ABCDEFGH</div><div id='b' style='width:100px;min-width:0'>B</div></div>",false,entity).unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[e.find_id("a").unwrap() as usize].bounds.w, 72);
        assert_eq!(e.nodes[e.find_id("b").unwrap() as usize].bounds.w, 78);
    });
}

#[test]
fn indefinite_flex_auto_bases_use_content_contributions_without_artificial_free_space() {
    with_engine(|e, _| {
        e.parse(b"<div style='display:flex;font-size:16px'><div id='nested' style='display:flex'><span id='item' style='flex:1'>AB CD</span></div></div>",false,entity).unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[e.find_id("nested").unwrap() as usize].bounds.w, 5 * advance(16));
        assert_eq!(e.nodes[e.find_id("item").unwrap() as usize].bounds.w, 5 * advance(16));
        e.parse(b"<div style='display:flex;font-size:16px'><div id='nested' style='display:flex;flex-direction:column;justify-content:space-between'><p id='item' style='flex:auto;margin:0'>AB CD</p><span>EF</span></div></div>",false,entity).unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[e.find_id("nested").unwrap() as usize].bounds.w, 5 * advance(16));
        assert_eq!(e.nodes[e.find_id("nested").unwrap() as usize].bounds.h, 2 * height(16));
        e.parse(b"<div style='display:flex'><div style='display:flex'><span style='flex:2'>A</span></div></div>",false,entity).unwrap();
        assert_eq!(e.layout(300, Metrics::fixed(advance, height)), Err(Error::FlexSizing));
        e.parse(b"<div style='display:flex'><div style='display:flex'><span style='flex-basis:10px'>A</span></div></div>",false,entity).unwrap();
        assert_eq!(e.layout(300, Metrics::fixed(advance, height)), Err(Error::FlexSizing));
        e.parse(b"<div style='display:flex'><div style='display:flex;width:100px;min-width:0'><span style='flex:1'>A</span></div></div>",false,entity).unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
    });
}

#[test]
fn host_markup_keeps_dom_complete_despite_invalid_or_exhausted_inline_css() {
    with_engine(|e, _| {
        e.parse_markup(b"<style>p{</style><p id='out'>Preserved</p>", false, entity)
            .unwrap();
        let source = e.nodes[..e.count]
            .iter()
            .find(|n| e.text(n.tag) == "style")
            .unwrap()
            .text;
        assert_eq!(e.stylesheet(source), Err(Error::Stylesheet));
        assert!(e.find_id("out").is_some());
        let page = std::format!(
            "<style>{}</style><p id='out'>Preserved</p>",
            "p{color:red}".repeat(RULES + 1)
        );
        e.parse_markup(page.as_bytes(), false, entity).unwrap();
        let source = e.nodes[..e.count]
            .iter()
            .find(|n| e.text(n.tag) == "style")
            .unwrap()
            .text;
        assert_eq!(e.stylesheet(source), Err(Error::Rules));
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert!(e.paints[..e.paint_count]
            .iter()
            .any(|p| e.text(p.text) == "Preserved" && p.color == 0xff0000));
        e.parse(
            b"<style media='print'>p{display:none}</style><p>Preserved</p>",
            false,
            entity,
        )
        .unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert!(e.paints[..e.paint_count]
            .iter()
            .any(|p| e.text(p.text) == "Preserved"));
        let css = std::format!("@media screen{{{}{} }}", "{".repeat(32), "}".repeat(32));
        assert_eq!(
            e.external_stylesheet(css.as_bytes()),
            Err(Error::StylesheetDepth)
        );
        let css = std::format!("@media screen{{{}{} }}", "{".repeat(31), "}".repeat(31));
        assert_eq!(e.external_stylesheet(css.as_bytes()), Ok(()));
    });
}
#[test]
fn utf8_storage_preserves_js_code_unit_queries_without_invalid_spans() {
    with_engine(|e, v| {
        e.parse(b"<p id='out'>before</p>", false, entity).unwrap();
        script(e,v,"let s='Aá😀Z';if(s.length!==5||s[0]!=='A'||s[1]!=='á'||s[4]!=='Z'||s[5]!==undefined){missing();}document.getElementById('out').textContent=s[1];".as_bytes()).unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert!(e.paints[..e.paint_count]
            .iter()
            .any(|p| e.text(p.text) == "á"));
        assert_eq!(script(e, v, b"s[2];"), Err(js::Error::Unsupported));
        assert_eq!(script(e, v, b"s[3];"), Err(js::Error::Unsupported));
        v.reset();
        let source = std::format!(
            "let s='{}';let n=0;while(n<25){{n++;s.length;}}",
            "a".repeat(1000)
        );
        assert_eq!(script(e, v, source.as_bytes()), Err(js::Error::Operations));
    });
}
#[test]
fn contiguous_unicode_runs_share_capacity_without_changing_spaces_or_wrapping() {
    let mut nodes = [Node::EMPTY; 32];
    let mut rules = [Rule::EMPTY; 8];
    let mut paints = [Paint::EMPTY; 1];
    let mut strings = [0; 1024];
    let mut e = Engine::new(&mut nodes, &mut rules, &mut paints, &mut strings);
    e.parse("<p>uno guía diagnóstico</p>".as_bytes(), false, entity)
        .unwrap();
    e.layout(300, Metrics::fixed(advance, height)).unwrap();
    assert_eq!(e.text(e.paints[0].text), "uno guía diagnóstico");
    assert_eq!(
        e.layout(40, Metrics::fixed(advance, height)),
        Err(Error::Paint)
    );
    e.parse(b"<p>uno  dos</p>", false, entity).unwrap();
    assert_eq!(
        e.layout(300, Metrics::fixed(advance, height)),
        Err(Error::Paint)
    );
}
#[test]
fn invisible_backgrounds_do_not_exhaust_real_text_paint_capacity() {
    let mut nodes = [Node::EMPTY; 32];
    let mut rules = [Rule::EMPTY; 8];
    let mut paints = [Paint::EMPTY; 8];
    let mut strings = [0; 1024];
    let mut e = Engine::new(&mut nodes, &mut rules, &mut paints, &mut strings);
    e.parse("<div>x</div>".repeat(8).as_bytes(), false, entity)
        .unwrap();
    e.layout(300, Metrics::fixed(advance, height)).unwrap();
    assert_eq!(
        e.paints[..e.paint_count]
            .iter()
            .filter(|p| e.text(p.text) == "x")
            .count(),
        8
    );
}
#[test]
fn external_css_is_ordered_bounded_and_does_not_flatten_at_rules() {
    with_engine(|e, _| {
        e.parse(
            b"<p id='out' class='box'>Hello</p><style>#out{color:red}</style>",
            false,
            entity,
        )
        .unwrap();
        e.external_stylesheet(b"/*outer*/@media print{#out{display:none}}@font-face{src:url('a}b')} :root{--ink:blue}.box{padding:14px;color:var(--ink)}").unwrap();
        let later = e.store(b"#out{color:#1a2b3c}").unwrap();
        e.stylesheet(later).unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        let out = e.find_id("out").unwrap() as usize;
        assert_eq!(e.nodes[out].style.color, 0x1a2b3c);
        assert_eq!(e.nodes[out].style.padding, [14; 4]);
        assert_ne!(e.nodes[out].style.display, 0);
        assert!(e.css_ignored >= 1);
        assert_eq!(e.font_face_error, Some(crate::font::Error::Malformed));
        assert_eq!(
            e.external_stylesheet(b"p{color:red"),
            Err(Error::Stylesheet)
        );
        assert_eq!(
            e.external_stylesheet(b"p{color:\xff}"),
            Err(Error::Encoding)
        );
        for _ in e.rule_count..RULES {
            e.external_stylesheet(b"p{color:red}").unwrap();
        }
        assert_eq!(e.external_stylesheet(b"p{color:blue}"), Err(Error::Rules));
    });
}
#[test]
fn font_faces_keep_redirect_bases_ranges_media_and_reset_errors() {
    with_engine(|e, _| {
        e.parse(b"<p>AB</p>", false, entity).unwrap();
        e.external_stylesheet_with_base(b"@media(min-width:500px){@font-face{font-family:'Genuine';font-weight:400 700;src:url('font;a.woff2') format('woff2');unicode-range:U+00??}}",
                    "https://example.org/fonts/final.css").unwrap();
        assert_eq!(e.font_face_count, 1);
        let face = e.font_faces[0];
        assert_eq!(e.text(face.family), "Genuine");
        assert_eq!(e.text(face.base), "https://example.org/fonts/final.css");
        assert!(face.active(600, 400));
        assert!(!face.active(400, 400));
        let source = crate::font::web::source(e.text(face.sources)).unwrap();
        assert_eq!(source.url, "font;a.woff2");
        assert_eq!((face.weight, face.weight_end), (400, 700));
        assert!(crate::font::web::in_ranges(e.text(face.ranges), 'Á'));
        assert!(!crate::font::web::in_ranges(e.text(face.ranges), '中'));
        e.external_stylesheet(b"@font-face{font-family:X;src:url(x);unicode-range:U+?A}")
            .unwrap();
        assert_eq!(e.font_face_error, Some(crate::font::Error::Malformed));
        for _ in 1..crate::font::web::DESCRIPTORS {
            e.external_stylesheet(b"@font-face{font-family:X;src:url(x)}")
                .unwrap();
        }
        e.font_face_error = None;
        e.external_stylesheet(b"@font-face{font-family:X;src:url(x)}")
            .unwrap();
        assert_eq!(e.font_face_error, Some(crate::font::Error::FontLimit));
        e.parse(b"<p>New</p>", false, entity).unwrap();
        assert_eq!(e.font_face_count, 0);
        assert_eq!(e.font_face_error, None);
    });
}
#[test]
fn genuine_font_provider_changes_width_wrap_and_unicode_link_geometry() {
    struct Provider<'a>(crate::font::Font<'a>);
    impl TextMetrics for Provider<'_> {
        fn advance(
            &self,
            f: &str,
            w: u16,
            s: u16,
            c: char,
        ) -> Result<Option<i32>, crate::font::Error> {
            self.advance_fixed(f, w, s * 64, c)
        }
        fn height(&self, f: &str, w: u16, s: u16) -> Result<Option<i32>, crate::font::Error> {
            self.height_fixed(f, w, s * 64)
        }
        fn advance_fixed(
            &self,
            f: &str,
            w: u16,
            s: u16,
            c: char,
        ) -> Result<Option<i32>, crate::font::Error> {
            if !crate::font::web::family_matches(f, "Genuine") || !self.0.has_glyph(c) {
                return Ok(None);
            }
            let size = f32::from(s) / 64.;
            Ok(Some(
                (self.0.design_at(w, size)?.advance_at(c, size)? * 64. + 0.5) as i32,
            ))
        }
        fn height_fixed(&self, f: &str, w: u16, s: u16) -> Result<Option<i32>, crate::font::Error> {
            if !crate::font::web::family_matches(f, "Genuine") {
                return Ok(None);
            }
            let size = f32::from(s) / 64.;
            let (a, d, g) = self.0.design_at(w, size)?.line_metrics_at(size)?;
            Ok(Some(libm::ceilf(a - d + g) as i32))
        }
    }
    let bytes = crate::font::tests::fixture();
    let provider = Provider(crate::font::Font::parse(&bytes).unwrap());
    with_engine(|e, _| {
        e.parse(b"<div style=\"width:70px;font-family:'Genuine',monospace;font-size:20.125px;line-height:1.5;letter-spacing:-.69696px\"><a id='link' href='/x'>AA BB</a></div>",
                    false,entity).unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.paint_count, 1);
        let metrics = Metrics {
            fonts: Some(&provider),
            ..Metrics::fixed(advance, height)
        };
        e.layout(300, metrics).unwrap();
        assert_eq!(e.paint_count, 2);
        let link = e.find_id("link").unwrap();
        let style = e.nodes[link as usize].style;
        assert_eq!(style.font_size_fixed(), 20 * 64 + 8);
        assert_eq!(
            metrics
                .width(style, e.text(style.font_family), "AA")
                .unwrap(),
            43
        );
        assert_eq!(
            metrics
                .width(style, e.text(style.font_family), "BB")
                .unwrap(),
            27
        );
        for paint in &e.paints[..e.paint_count] {
            assert_eq!(paint.rect.h, 30);
            assert_eq!(e.hit(paint.rect.x + 1, paint.rect.y + 1), Some(link));
        }
        assert!(e.paints[1].rect.y >= e.paints[0].rect.y + 30);
        assert!(
            metrics
                .scalar(style, e.text(style.font_family), 'Á')
                .unwrap()
                > metrics
                    .scalar(style, e.text(style.font_family), 'B')
                    .unwrap()
        );
    });
}
#[test]
fn root_variables_fallback_priority_cycles_and_scoped_rejection_are_explicit() {
    with_engine(|e, _| {
        e.parse(b"<style>:root{--ink:red!important;--cycle:var(--cycle)}:root{--ink:blue}p{color:var(--ink)}.local{--ink:green;color:var(--ink)}.fallback{background:var(--absent,#abcdef)}</style><p id='one'>a</p><p id='two' class='local'>b</p><p id='three' class='fallback' style='color:var(--cycle)'>c</p>",false,entity).unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(
            e.nodes[e.find_id("one").unwrap() as usize].style.color,
            0xff0000
        );
        assert_ne!(
            e.nodes[e.find_id("two").unwrap() as usize].style.color,
            0xff0000
        );
        assert_eq!(
            e.nodes[e.find_id("three").unwrap() as usize]
                .style
                .background,
            Some(0xabcdef)
        );
        assert!(e.css_ignored >= 2);
    });
}
#[test]
fn utf8_scalars_and_inline_box_spaces_survive_without_splitting_codepoints() {
    with_engine(|e, _| {
        e.parse(
            "<p>Guía <span style='padding:1px'>Diagnóstico</span> año</p>".as_bytes(),
            false,
            entity,
        )
        .unwrap();
        e.layout(40, Metrics::fixed(advance, height)).unwrap();
        for paint in &e.paints[..e.paint_count] {
            assert!(core::str::from_utf8(
                &e.strings[paint.text.start as usize..(paint.text.start + paint.text.len) as usize]
            )
            .is_ok());
        }

        assert!(e.paints[..e.paint_count]
            .iter()
            .any(|p| e.text(p.text).contains('í')));
        let s = e.store("á\u{1b}ñ".as_bytes()).unwrap();
        assert_eq!(e.text(s), "á?ñ");
        assert_eq!(e.parse(b"<p>\xff</p>", false, entity), Err(Error::Encoding));
        e.parse(
            b"<p>a <span style='padding:1px'>b</span></p>",
            false,
            entity,
        )
        .unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        let a = e.paints[..e.paint_count]
            .iter()
            .find(|p| e.text(p.text) == "a")
            .unwrap();
        let b = e.paints[..e.paint_count]
            .iter()
            .find(|p| e.text(p.text) == "b")
            .unwrap();
        assert!(b.rect.x > a.rect.x + a.rect.w + 1);
    });
}
#[test]
fn html_references_preserve_unicode_text_attributes_and_unknown_names() {
    with_engine(|e, _| {
        e.parse(b"<p id='cop&copy;'>&ldquo;Gu&iacute;a&rdquo; &mdash; &#233; &#x2019; &#x1F600; &unknown; &#xD800; &#x+E9;</p>", false, entity).unwrap();
        let node = e.find_id("cop\u{a9}").unwrap();
        let text = e.nodes[e.nodes[node as usize].first as usize].text;
        assert_eq!(
            e.text(text),
            "\u{201c}Gu\u{ed}a\u{201d} \u{2014} \u{e9} \u{2019} \u{1f600} &unknown; &#xD800; &#x+E9;"
        );
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert!(e.paints[..e.paint_count]
            .iter()
            .any(|p| e.text(p.text).contains('\u{201c}')));
    });
}

#[test]
fn legacy_stylesheet_delimiters_preserve_rules_strings_and_real_errors() {
    with_engine(|e, _| {
        e.parse(
            b"<style><!-- /* legacy */ #box{color:red} --></style><p id='box'>x</p>",
            false,
            entity,
        )
        .unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        let node = e.find_id("box").unwrap() as usize;
        assert_eq!(e.nodes[node].style.color, 0xff0000);
        e.external_stylesheet(b"<!--#box{color:blue;content:'<!-- -->'}-->")
            .unwrap();
        assert_eq!(e.rule_count, 2);
        assert!(e.text(e.rules[1].declarations).contains("'<!-- -->'"));
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[node].style.color, 0x0000ff);
        assert_eq!(
            e.external_stylesheet(b"<!--#box{color:red}/*"),
            Err(Error::Stylesheet)
        );
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert_eq!(e.nodes[node].style.color, 0xff0000);
    });
}

#[test]
fn stylesheet_rel_and_unused_attribute_storage_keep_real_dom_errors() {
    with_engine(|e, _| {
        let html = std::format!(
            "<link rel='preload STYLESHEET' href='a.css'><p data-unused='{}'>ok</p>",
            "x".repeat(STRINGS)
        );
        e.parse(html.as_bytes(), false, entity).unwrap();
        assert!(e.nodes.iter().take(e.count).any(|n| n.stylesheet));
        assert!(e.used < 100);
        e.parse(b"<link media='print' rel='stylesheet' href='a.css'><link disabled rel='stylesheet' href='b.css'><link rel='alternate stylesheet' href='c.css'><link media='screen' rel='stylesheet' href='d.css'>",false,entity).unwrap();
        assert_eq!(
            e.nodes[..e.count].iter().filter(|n| n.stylesheet).count(),
            1
        );
        let html = "<p>x</p>".repeat(NODES);
        assert_eq!(e.parse(html.as_bytes(), false, entity), Err(Error::Nodes));
        assert_eq!(e.count, NODES);
    });
}
use super::*;

#[test]
fn transparent_inherited_text_keeps_geometry_without_opaque_text_or_border_paints() {
    with_engine(|e, _| {
        e.parse(b"<div id='hidden' style='color:transparent;border:2px solid transparent;width:180px'>Invisible <span>inherited</span></div><div id='visible'>Visible</div>", false, entity).unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        let hidden = e.find_id("hidden").unwrap();
        let visible = e.find_id("visible").unwrap();
        assert!(e.nodes[hidden as usize].bounds.h > 0);
        assert!(e.nodes[visible as usize].bounds.y >= e.nodes[hidden as usize].bounds.h);
        let paints = &e.paints[..e.paint_count];
        assert!(paints.iter().filter(|p| e.text(p.text).contains("Invisible") || e.text(p.text).contains("inherited")).all(|p| p.alpha == 0));
        assert!(paints.iter().any(|p| e.text(p.text).contains("Visible")));
        assert!(!paints.iter().any(|p| p.node == hidden && p.text.len == 0));
        e.parse(b"<a id='hidden' href='/go' style='color:transparent'>Clickable</a>", false, entity).unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        let link = e.find_id("hidden").unwrap();
        let paint = &e.paints[..e.paint_count].iter().find(|p| p.node == link).unwrap();
        assert_eq!(paint.alpha, 0);
        assert_eq!(e.hit(paint.rect.x + 1, paint.rect.y + 1), Some(link));
    });
}

#[test]
fn images_preserve_picture_sources_geometry_and_link_hitboxes() {
    with_engine(|e, _| {
        e.parse(b"<a id='link' href='/go'><picture><source srcset='small 1x, large 2x' media='(max-width:734px)'><img id='photo' src='fallback' width='80' height='40' style='object-fit:cover'></picture></a>", false, |_| None).unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        let photo = e.find_id("photo").unwrap();
        let node = e.nodes[photo as usize];
        assert_eq!(node.bounds.w, 80);
        assert_eq!(node.bounds.h, 40);
        assert_eq!(node.style.object_fit, 2);
        assert!(e.paints[..e.paint_count]
            .iter()
            .any(|p| p.image && p.node == photo));
        assert_eq!(
            e.hit(node.bounds.x + 1, node.bounds.y + 1),
            e.find_id("link")
        );
        let source = e.nodes[node.parent as usize].first;
        assert_eq!(
            e.text(e.nodes[source as usize].image.srcset),
            "small 1x, large 2x"
        );
        assert_eq!(
            e.text(e.nodes[source as usize].image.media),
            "(max-width:734px)"
        );
        e.parse(b"<p>Reset</p>", false, |_| None).unwrap();
        assert!(e.nodes[..e.count].iter().all(|n| n.image.srcset.len == 0));
    });
}
use std::{vec, vec::Vec};

fn entity(b: &[u8]) -> Option<u8> {
    match b {
        b"amp" => Some(b'&'),
        _ => None,
    }
}
fn advance(size: u16) -> i32 {
    i32::from(size) * 3 / 5
}
fn height(size: u16) -> i32 {
    i32::from(size) + 4
}
pub(super) fn with_engine(f: impl FnOnce(&mut Engine<'_>, &mut js::Vm<'_>)) {
    with_engine_strings(STRINGS, f)
}
fn with_engine_strings(capacity: usize, f: impl FnOnce(&mut Engine<'_>, &mut js::Vm<'_>)) {
    with_engine_options(capacity, 0, f)
}
fn with_dom(f: impl FnOnce(&mut Engine<'_>, &mut js::Vm<'_>)) {
    with_engine_options(STRINGS, 128, f)
}
fn with_engine_options(
    capacity: usize,
    attributes: usize,
    f: impl FnOnce(&mut Engine<'_>, &mut js::Vm<'_>),
) {
    let mut nodes = vec![Node::EMPTY; NODES];
    let mut rules = vec![Rule::EMPTY; RULES];
    let mut paints = vec![Paint::EMPTY; PAINTS];
    let mut strings = vec![0; capacity];
    let mut attributes = vec![Attribute::EMPTY; attributes];
    let mut ast = vec![js::Ast::EMPTY; js::ASTS];
    let mut bindings = vec![js::Binding::EMPTY; js::BINDINGS];
    let mut objects = vec![js::Object::EMPTY; js::OBJECTS];
    let mut properties = vec![js::Property::EMPTY; js::PROPERTIES];
    let mut timers = vec![js::Timer::EMPTY; js::TIMERS];
    let mut listeners = vec![js::Listener::EMPTY; js::LISTENERS];
    let mut events = vec![(NONE, Span::default()); js::EVENTS];
    let mut actions = vec![media::MediaAction::EMPTY; media::ACTIONS];
    f(
        &mut Engine::new(&mut nodes, &mut rules, &mut paints, &mut strings)
            .with_attributes(&mut attributes),
        &mut js::Vm::new(
            &mut ast,
            &mut bindings,
            js::Storage::new(
                &mut objects,
                &mut properties,
                &mut timers,
                &mut listeners,
                &mut events,
                &mut actions,
            )
            .unwrap(),
        ),
    );
}
pub(super) fn script(e: &mut Engine<'_>, v: &mut js::Vm<'_>, s: &[u8]) -> Result<(), js::Error> {
    let source = e.store(s).unwrap();
    v.run(e, source)
}
#[test]
fn script_metadata_keeps_data_modules_and_external_presence_distinct() {
    with_engine(|e, _| {
        e.parse_markup(
            br#"<script></script>
<script type="">empty</script>
<script type="TEXT/JAVASCRIPT">classic</script>
<script type="application/json" src="/data.json">json</script>
<script type="application/ld+json">linked</script>
<script type=" MoDuLe " src="/main.js" defer>module</script>
<script src="" async="false" defer="false">external</script>
<script src="/first.js" src="/second.js" type="application/json" type="text/javascript">first</script>
<script language="JavaScript1.5">legacy</script>
<script language="python" type="">override</script>
<script type="text/javascript; charset=utf-8">not-mime-essence</script>
<script href="/not-src.js" defer async>inline</script>"#,
            false,
            entity,
        )
        .unwrap();
        let nodes: Vec<_> = e.nodes[..e.count]
            .iter()
            .filter(|n| e.text(n.tag) == "script")
            .collect();
        assert_eq!(nodes.len(), 12);
        assert_eq!(
            nodes.iter().map(|n| n.script.kind).collect::<Vec<_>>(),
            vec![
                js::ScriptKind::Classic,
                js::ScriptKind::Classic,
                js::ScriptKind::Classic,
                js::ScriptKind::Data,
                js::ScriptKind::Data,
                js::ScriptKind::Module,
                js::ScriptKind::Classic,
                js::ScriptKind::Data,
                js::ScriptKind::Classic,
                js::ScriptKind::Classic,
                js::ScriptKind::Data,
                js::ScriptKind::Classic,
            ]
        );
        assert!(nodes[6].script.external);
        assert_eq!(nodes[6].href.len, 0);
        assert!(nodes[6].script.asynchronous && nodes[6].script.deferred);
        assert!(!nodes[6].script.deferred_classic());
        assert_eq!(e.text(nodes[7].href), "/first.js");
        assert!(!nodes[11].script.external);
        assert!(!nodes[11].script.deferred_classic());
        assert_eq!(e.external_omitted, 2);
    });
}

#[test]
fn typed_script_execution_rejects_modules_async_and_preserves_data_before_effects() {
    with_engine(|e, v| {
        e.parse_markup(
            br#"<p id="out">original</p>
<script type="application/json">{invalid JSON and JavaScript}</script>
<script type="module">document.getElementById('out').textContent='bad';</script>
<script src="/async.js" async>document.getElementById('out').textContent='bad';</script>"#,
            false,
            entity,
        )
        .unwrap();
        let scripts: Vec<_> = e.nodes[..e.count]
            .iter()
            .copied()
            .filter(|n| e.text(n.tag) == "script")
            .collect();
        assert_eq!(v.run_script(e, scripts[0].script, scripts[0].text), Ok(()));
        for node in &scripts[1..] {
            assert_eq!(
                v.run_script(e, node.script, node.text),
                Err(js::Error::Unsupported)
            );
        }
        assert_eq!(
            e.text(e.nodes[e.nodes[e.find_id("out").unwrap() as usize].first as usize].text),
            "original"
        );
        script(e, v, b"let preserved=7;").unwrap();
        assert_eq!(
            script(e, v, b"preserved=0;import thing from './thing.js';"),
            Err(js::Error::Unsupported)
        );
        script(e, v, b"if(preserved!==7){missing();}").unwrap();
    });
}

#[test]
fn classic_script_order_retains_external_callback_roots_and_resets_navigation() {
    with_engine(|e, v| {
        e.parse_markup(
            br#"<button id="go">go</button>
<script src="/deferred.js" defer></script>
<script>let order='inline';</script>
<script src="/ordinary.js"></script>
<script defer>order+=' inline-defer';</script>
<script src="/second.js" defer></script>"#,
            false,
            entity,
        )
        .unwrap();
        let scripts: Vec<_> = e.nodes[..e.count]
            .iter()
            .copied()
            .filter(|n| e.text(n.tag) == "script")
            .collect();
        for deferred in [false, true] {
            for node in &scripts {
                if node.script.deferred_classic() != deferred {
                    continue;
                }
                let source = if node.script.external {
                    let bytes: &[u8] = match e.text(node.href) {
                        "/ordinary.js" => b"order+=' ordinary';document.getElementById('go').addEventListener('click',function(){order+=' click';});",
                        "/deferred.js" => b"order+=' deferred';",
                        "/second.js" => b"order+=' second';",
                        _ => unreachable!(),
                    };
                    e.store_script(bytes).unwrap()
                } else {
                    node.text
                };
                v.run_script(e, node.script, source).unwrap();
            }
        }
        script(
            e,
            v,
            b"if(order!=='inline ordinary inline-defer deferred second'){missing();}",
        )
        .unwrap();
        let go = e.find_id("go").unwrap();
        v.callback(e, NONE - 1, go).unwrap();
        script(
            e,
            v,
            b"if(order!=='inline ordinary inline-defer deferred second click'){missing();}",
        )
        .unwrap();
        v.reset();
        e.parse_markup(b"<button id='go'>new page</button>", false, entity)
            .unwrap();
        v.callback(e, NONE - 1, e.find_id("go").unwrap()).unwrap();
        assert_eq!(script(e, v, b"order;"), Err(js::Error::Reference));
    });
}

#[test]
fn script_storage_is_byte_exact_and_capacity_failure_is_atomic() {
    with_engine(|e, _| {
        let source = b"let value='raw\x01';\n";
        let span = e.store_script(source).unwrap();
        assert_eq!(e.text(span).as_bytes(), source);
        let used = e.used;
        assert_eq!(e.store_script(b"\xff"), Err(Error::Encoding));
        assert_eq!(e.used, used);
        assert_eq!(e.store_script(&vec![b'a'; STRINGS]), Err(Error::Strings));
        assert_eq!(e.used, used);
        e.parse_markup(b"<script>let value='raw\x01';\n</script>", false, entity)
            .unwrap();
        let node = e.nodes[..e.count]
            .iter()
            .find(|n| e.text(n.tag) == "script")
            .unwrap();
        assert_eq!(e.text(node.text).as_bytes(), source);
    });
}
#[test]
fn source_check_reports_first_rejection_without_effects_or_callback_retirement() {
    with_engine(|e, v| {
        e.parse_markup(b"<button id='go'>go</button>", false, entity)
            .unwrap();
        script(e, v, b"let calls=0;document.getElementById('go').addEventListener('click',function(){calls++;});").unwrap();
        let source = e
            .store_script(b"calls=99;import value from './value.js';")
            .unwrap();
        let diagnostic = v.check_source(e, source).unwrap_err();
        assert_eq!(diagnostic.error, js::Error::Unsupported);
        assert_eq!(diagnostic.offset, 9);
        assert!(diagnostic.ast_nodes > 0);
        let supported = e.store_script(b"calls=99;missing();").unwrap();
        for _ in 0..1000 {
            assert!(v.check_source(e, supported).unwrap() > 0);
        }
        script(e, v, b"if(calls!==0){missing();}").unwrap();
        let go = e.find_id("go").unwrap();
        v.callback(e, NONE - 1, go).unwrap();
        script(e, v, b"if(calls!==1){missing();}").unwrap();
    });
}

#[test]
fn data_script_text_content_reads_retained_source_without_display_copy_budget() {
    with_engine(|e, v| {
        let json = std::format!(
            "<script id='data' type='application/json'>{{\"payload\":\"{}\"}}</script>",
            "x".repeat(35841)
        );
        e.parse_markup(json.as_bytes(), false, entity).unwrap();
        let used = e.used;
        script(e, v, b"const data=document.getElementById('data');const content=data.textContent;if(content[0]!=='{'){missing();}").unwrap();
        assert!(e.used < used + 1024);
        assert_eq!(script(e, v, b"content.length;"), Err(js::Error::Operations));
        script(
            e,
            v,
            b"data.textContent='{}';if(data.textContent!=='{}'){missing();}",
        )
        .unwrap();
    });
}

#[test]
#[ignore = "host-only unchanged-source grammar fit diagnostic; needs MINIK_JS_SOURCE"]
fn javascript_source_fit_probe() {
    let path = std::env::var("MINIK_JS_SOURCE").expect("explicit unchanged source path");
    let source = std::fs::read(path).unwrap();
    assert!(source.len() <= 1024 * 1024, "host-only probe input limit");
    let module = match std::env::var("MINIK_JS_MODULE") {
        Ok(mode) => {
            assert_eq!(mode, "1");
            true
        }
        Err(std::env::VarError::NotPresent) => false,
        Err(error) => panic!("invalid module probe setting: {error}"),
    };
    with_engine_strings(1024 * 1024, |e, v| {
        let span = e.store_script(&source).unwrap();
        std::println!("JS_SOURCE_MODE module={module}");
        match if module { v.check_module_source(e, span) } else { v.check_source(e, span) } {
            Ok(nodes) => std::println!("JS_SOURCE_PROBE bytes={} ast={} accepted_grammar=true default_strings={} host_only=true", source.len(), nodes, STRINGS),
            Err(diagnostic) => std::println!("JS_SOURCE_PROBE bytes={} ast={} error={:?} offset={} default_strings={} host_only=true", source.len(), diagnostic.ast_nodes, diagnostic.error, diagnostic.offset, STRINGS),
        }
    });
}
#[test]
#[ignore = "host-only independent runtime oracle; needs MINIK_JS_SOURCE and MINIK_JS_EXPECTED"]
fn javascript_async_runtime_oracle_probe() {
    let path = std::env::var("MINIK_JS_SOURCE").expect("explicit oracle source path");
    let expected = std::env::var("MINIK_JS_EXPECTED").expect("independent oracle result");
    let source = std::fs::read(path).unwrap();
    assert!(source.len() <= 4096, "bounded runtime oracle source");
    with_engine(|e, v| {
        e.parse(b"<p id='out'>Waiting</p>", false, entity).unwrap();
        let result = v.run_external_classic(e, &source);
        assert!(matches!(result, Ok(()) | Err(Error::JavaScript(js::Error::Rejection))), "{result:?}");
        for now in [8, 16, 24, 32] {
            let result = v.pump(e, now);
            assert!(matches!(result, Ok(()) | Err(js::Error::Rejection)), "{result:?}");
        }
        let out = e.find_id("out").unwrap();
        let child = e.nodes[out as usize].first;
        assert_ne!(child, NONE);
        assert_eq!(e.text(e.nodes[child as usize].text), expected);
        std::println!(
            "HOST_JS_LAYOUT vm={} value={} object={} property={} ast={} bindings={}",
            core::mem::size_of::<js::Vm<'_>>(),
            core::mem::size_of::<js::Value>(),
            core::mem::size_of::<js::Object>(),
            core::mem::size_of::<js::Property>(),
            core::mem::size_of::<js::Ast>(),
            core::mem::size_of::<js::Binding>(),
        );
    });
}
#[test]
fn external_parse_failure_retires_only_fresh_source_and_preserves_runtime_roots() {
    with_engine(|e, v| {
        e.parse_markup(
            b"<script id='data' type='application/json'>{original}</script><p id='out'>original</p><button id='go'>go</button>",
            false, entity,
        ).unwrap();
        v.run_external_classic(e, b"let calls=0;document.getElementById('go').addEventListener('click',function(){calls++;});").unwrap();
        let used = e.used;
        let malformed = std::format!(
            "{}calls=99;import value from './value.js';",
            " ".repeat(40000)
        );
        for _ in 0..8 {
            assert_eq!(
                v.run_external_classic(e, malformed.as_bytes()),
                Err(Error::JavaScript(js::Error::Unsupported))
            );
            assert_eq!(e.used, used);
        }
        assert_eq!(
            v.run_external_classic(e, "1;".repeat(js::ASTS).as_bytes()),
            Err(Error::JavaScript(js::Error::Ast))
        );
        assert_eq!(e.used, used);
        assert_eq!(v.run_external_classic(e, b"\xff"), Err(Error::Encoding));
        assert_eq!(e.used, used);
        assert_eq!(
            v.run_external_classic(e, &vec![b' '; STRINGS]),
            Err(Error::Strings)
        );
        assert_eq!(e.used, used);
        v.run_external_classic(e, b"if(calls!==0||document.getElementById('data').textContent!=='{original}'){missing();}").unwrap();
        let resident = e.used;
        assert_eq!(v.run_external_classic(e, b"document.getElementById('go').addEventListener('click',function(){document.getElementById('out').textContent='Runtime root';});missing();"), Err(Error::JavaScript(js::Error::Reference)));
        assert!(e.used > resident);
        let before_runtime_syntax = e.used;
        assert_eq!(
            v.run_external_classic(e, b"document.getElementById('go').addEventListener('click',function(){calls+=10;});return;"),
            Err(Error::JavaScript(js::Error::Syntax))
        );
        assert!(e.used > before_runtime_syntax);
        let runtime_used = e.used;
        assert_eq!(
            v.run_external_classic(e, malformed.as_bytes()),
            Err(Error::JavaScript(js::Error::Unsupported))
        );
        assert_eq!(e.used, runtime_used);
        v.run_external_classic(e, b"let later='overwrite only retired source';")
            .unwrap();
        let go = e.find_id("go").unwrap();
        v.callback(e, NONE - 1, go).unwrap();
        script(e, v, b"if(calls!==11||document.getElementById('out').textContent!=='Runtime root'||document.getElementById('data').textContent!=='{original}'){missing();}").unwrap();
    });
}
#[test]
fn nested_dom_cascade_individual_specificity_and_geometry() {
    with_engine(|e, _| {
        e.parse(br##"<style>div{background:#eee;padding:4px;color:blue}.card p{color:red;margin:3px}#title{color:#123456}p{padding:2px} #title{font-size:21px}</style><div class="card"><p id="title" style="color:green">Hello &amp; nested <span>world</span></p><p>Second</p></div>"##,false,entity).unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        let title = e.find_id("title").unwrap();
        assert_eq!(e.nodes[title as usize].style.color, 0x008000);
        assert_eq!(e.nodes[title as usize].style.padding, [2; 4]);
        assert_eq!(e.nodes[title as usize].style.font, 21);
        let words: Vec<_> = e.paints[..e.paint_count]
            .iter()
            .filter(|p| p.font > 0)
            .map(|p| (e.text(p.text), p.rect, p.color))
            .collect();
        assert_eq!(words[0].0, "Hello & nested");
        assert!(words.iter().any(|p| p.0 == "world" && p.2 == 0x008000));
        assert!(words[0].1.x >= 9 && words[0].1.y >= 9);
        assert!(words.last().unwrap().1.y > words[0].1.y);
        assert!(e.paints[..e.paint_count]
            .iter()
            .any(|p| p.font == 0 && p.color == 0xeeeeee && p.rect.h > 0));
    });
}
#[test]
fn javascript_functions_loops_dom_creation_and_real_callback() {
    with_engine(|e, v| {
        e.parse(
            b"<div id='out'>before</div><button id='go'>Change</button>",
            false,
            entity,
        )
        .unwrap();
        script(
            e,
            v,
            br##"
            let total=0;
            function sum(n) { let i=0; while(i<n){ total=total+i; i++; } return total; }
            let result=sum(5);
            if(result===10){document.getElementById('out').textContent='Sum '+result;}
            let child=document.createElement('p'); child.textContent='Created';
            document.body.appendChild(child);
            document.getElementById('go').addEventListener('click',function(target){
                total=total+1;document.getElementById('out').textContent='Clicked '+total;
                document.getElementById('out').style.backgroundColor='#24a060';
            });
        "##,
        )
        .unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert!(e.paints[..e.paint_count]
            .iter()
            .any(|p| e.text(p.text) == "Sum 10"));
        let go = e.find_id("go").unwrap();
        v.callback(e, e.nodes[go as usize].callback, go).unwrap();
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert!(e.paints[..e.paint_count]
            .iter()
            .any(|p| e.text(p.text) == "Clicked 11"));
        assert!(e.paints[..e.paint_count]
            .iter()
            .any(|p| p.color == 0x24a060 && p.font == 0));
        assert!(e.paints[..e.paint_count]
            .iter()
            .any(|p| e.text(p.text) == "Created"));
    });
}
#[test]
fn javascript_parses_before_effects_and_enforces_limits() {
    with_engine(|e, v| {
        e.parse(b"<p id='out'>Original</p>", false, entity).unwrap();
        assert_eq!(
            script(
                e,
                v,
                b"document.getElementById('out').textContent='bad'; let = ;"
            ),
            Err(js::Error::Syntax)
        );
        e.layout(300, Metrics::fixed(advance, height)).unwrap();
        assert!(e.paints[..e.paint_count]
            .iter()
            .any(|p| e.text(p.text) == "Original"));
        assert_eq!(script(e, v, b"while(true){}"), Err(js::Error::Operations));
        assert_eq!(script(e, v, b"missing=1;"), Err(js::Error::Reference));
        assert_eq!(
            script(e, v, b"document.cookie;"),
            Err(js::Error::Unsupported)
        );
        assert_eq!(script(e, v, b"let z=1/0;"), Err(js::Error::Arithmetic));
        assert_eq!(
            script(e, v, b"function recur(){return recur();} recur();"),
            Err(js::Error::Recursion)
        );
    });
}
#[test]
fn js_for_const_and_selector_mutation() {
    with_engine(|e, v| {
        e.parse(b"<p class='target'>old</p>", false, entity)
            .unwrap();
        script(e,v,b"let n=0; for(let i=0;i<4;i++){n+=i;} const p=document.querySelector('.target'); p.textContent='Value '+n;").unwrap();
        e.layout(200, Metrics::fixed(advance, height)).unwrap();
        assert!(e.paints[..e.paint_count]
            .iter()
            .any(|p| e.text(p.text) == "Value 6"));
        assert_eq!(script(e, v, b"p=1;"), Err(js::Error::Type));
        script(
            e,
            v,
            b"let outer=1;{let outer=2;const fixed=3;} if(outer!==1){missing();}",
        )
        .unwrap();
        assert_eq!(script(e, v, b"i;"), Err(js::Error::Reference));
        assert_eq!(
            script(e, v, b"let fractional=3/2;"),
            Err(js::Error::Arithmetic)
        );
    });
}
#[test]
fn malformed_and_arena_bounds_are_errors_not_silent_success() {
    with_engine(|e, _| {
        assert_eq!(e.parse(b"<p title='oops>", false, entity), Err(Error::Html));
        let mut page = Vec::new();
        for _ in 0..33 {
            page.extend_from_slice(b"<div>");
        }
        assert_eq!(e.parse(&page, false, entity), Err(Error::Depth));
        page.clear();
        for _ in 0..600 {
            page.extend_from_slice(b"<p>x</p>");
        }
        assert_eq!(e.parse(&page, false, entity), Err(Error::Nodes));
    });
}

#[test]
fn objects_arrays_aliases_index_mutation_and_decimal_arithmetic() {
    with_engine(|e, v| {
        e.parse(b"<p id='out'></p>", false, entity).unwrap();
        script(
            e,
            v,
            br#"
                    let state={playlist:['first','second'],position:1.25};
                    let alias=state.playlist;
                    alias.push('third');
                    alias[0]='changed';
                    let last=alias.pop();
                    if(state.playlist.length!==2 || state.playlist[0]!=='changed' ||
                       last!=='third' || state.position+0.5!==1.75){missing();}
                    state['position']=2.5;
                    if(state.position!==2.5 || state.missing!==undefined){missing();}
                    let escaped={'a\nb':9};
                    if(escaped['a\nb']!==9){missing();}
                    document.getElementById('out').textContent=state.position;
                    let order=0;
                    function index(){order=order*10+1;return 0;}
                    function rhs(){order=order*10+2;return 3;}
                    let values=[10];
                    values[index()]+=rhs();
                    if(order!==12 || values[0]!==13){missing();}
                    order=0;
                    let old=values[index()]++;
                    if(order!==1 || old!==13 || values[0]!==14){missing();}
                "#,
        )
        .unwrap();
        assert_eq!(
            script(e, v, b"alias.length=1000;"),
            Err(js::Error::Unsupported)
        );
        assert_eq!(script(e, v, b"alias[256]=1;"), Err(js::Error::Properties));
        assert_eq!(
            script(e, v, b"let invalid=1.0/0;"),
            Err(js::Error::Arithmetic)
        );
        assert_eq!(
            script(e, v, b"let integer=3/2;"),
            Err(js::Error::Arithmetic)
        );
    });
}

#[test]
fn object_property_limits_and_parse_before_effects() {
    with_engine(|e, v| {
        e.parse(b"<p></p>", false, entity).unwrap();
        assert_eq!(
            script(e, v, b"let changed={a:1}; let bad={a:};"),
            Err(js::Error::Syntax)
        );
        assert_eq!(script(e, v, b"changed;"), Err(js::Error::Reference));
        assert_eq!(
            script(e, v, b"let i=0;while(i<65){({});i++;}"),
            Err(js::Error::Objects)
        );
        v.reset();
        assert_eq!(
            script(e, v, b"let obj={};let i=0;while(i<257){obj[i]=i;i++;}"),
            Err(js::Error::Properties)
        );
    });
}

#[test]
fn timers_are_deferred_cancelled_and_bounded_per_turn() {
    with_engine(|e, v| {
        e.parse(b"<p></p>", false, entity).unwrap();
        script(
            e,
            v,
            br#"
                    let count=0;
                    let cancelled=setTimeout(function(){count=99;},0);
                    clearTimeout(cancelled);
                    setTimeout(function(){
                        count++;
                        setTimeout(function(){count++;},0);
                    },10);
                    requestAnimationFrame(function(time){
                        if(time!==16){missing();}
                        count+=10;
                    });
                    if(count!==0){missing();}
                "#,
        )
        .unwrap();
        v.pump(e, 9).unwrap();
        script(e, v, b"if(count!==0){missing();}").unwrap();
        v.pump(e, 10).unwrap();
        script(e, v, b"if(count!==1){missing();}").unwrap();
        v.pump(e, 16).unwrap();
        script(e, v, b"if(count!==12){missing();}").unwrap();
        assert_eq!(v.pump(e, 15), Err(js::Error::Arithmetic));
        assert_eq!(script(e, v, b"setTimeout('text',0);"), Err(js::Error::Type));
        assert_eq!(
            script(e, v, b"setTimeout(function(){},0.5);"),
            Err(js::Error::Type)
        );
        script(e, v, b"setTimeout(function(){missing();},0);").unwrap();
        v.reset();
        v.pump(e, 17).unwrap();
        assert_eq!(
            script(
                e,
                v,
                b"let i=0;while(i<17){setTimeout(function(){},100);i++;}"
            ),
            Err(js::Error::Timers)
        );
    });
}

#[test]
fn repeated_callbacks_reclaim_only_non_escaping_call_scopes() {
    with_engine(|e, v| {
        e.parse(b"<button id='go'>Go</button>", false, entity)
            .unwrap();
        script(e, v, br#"
                    let frames=0;
                    function draw(time){let local=frames;frames=local+1;requestAnimationFrame(draw);}
                    requestAnimationFrame(draw);
                    function closure(n){let captured=n;return function(){return captured;};}
                    let kept=closure(7);
                    function install(){let captured=9;document.getElementById('go').onclick=function(){frames=captured;};}
                    install();
                "#).unwrap();
        for frame in 1..=1000 {
            v.pump(e, frame * 16).unwrap();
        }
        script(e, v, b"if(frames!==1000 || kept()!==7){missing();}").unwrap();
        let go = e.find_id("go").unwrap();
        v.callback(e, e.nodes[go as usize].callback, go).unwrap();
        script(e, v, b"if(frames!==9 || kept()!==7){missing();}").unwrap();
    });
}

#[test]
fn media_example_is_parsed_and_wired_to_the_typed_host_queue() {
    with_engine(|e, v| {
        e.parse(include_bytes!("../../examples/media.html"), false, entity)
            .unwrap();
        for i in 0..e.count {
            if e.text(e.nodes[i].tag) == "script" {
                v.run(e, e.nodes[i].text).unwrap();
            }
        }
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        let action = v.take_media_action().unwrap();
        assert_eq!(action.node, e.find_id("video").unwrap());
        assert_eq!(action.kind, media::MediaActionKind::Load);
        assert_eq!(e.text(action.source), "clip.mpg");
        let nodes = e.count;
        let snapshot = media::MediaSnapshot {
            generation: action.generation,
            node: action.node,
            current_time_ms: 1250,
            ready_state: 4,
            ..media::MediaSnapshot::EMPTY
        };
        for now in 0..1000 {
            v.update_media(e, snapshot, media::MediaEvent::TimeUpdate)
                .unwrap();
            v.pump(e, now).unwrap();
        }
        assert_eq!(e.count, nodes);
    });
}
#[test]
fn source_replacement_inside_event_retires_pending_dispatch_without_underflow() {
    with_engine(|e, v| {
        e.parse(b"<video id='v' src='clip.mpg'></video>", false, entity)
            .unwrap();
        script(
            e,
            v,
            br#"
                    let video=document.getElementById('v');
                    let count=0;
                    video.addEventListener('ended',function(){count++;video.src='new.mpg';});
                    video.addEventListener('ended',function(){count=100;});
                    video.load();
                "#,
        )
        .unwrap();
        let load = v.take_media_action().unwrap();
        let snapshot = media::MediaSnapshot {
            generation: load.generation,
            node: load.node,
            ended: true,
            ..media::MediaSnapshot::EMPTY
        };
        v.update_media(e, snapshot, media::MediaEvent::Ended)
            .unwrap();
        v.update_media(e, snapshot, media::MediaEvent::Ended)
            .unwrap();
        v.pump(e, 0).unwrap();
        script(e, v, b"if(count!==1){missing();}").unwrap();
        assert_eq!(
            v.take_media_action().unwrap().kind,
            media::MediaActionKind::Load
        );
    });
}

#[test]
fn click_listeners_identity_removal_and_gesture_does_not_escape_to_timer() {
    with_engine(|e, v| {
        e.parse(
            b"<button id='go'>Go</button><video id='v' src='clip.mpg'></video>",
            false,
            entity,
        )
        .unwrap();
        script(
            e,
            v,
            br#"
                    let go=document.getElementById('go');
                    let video=document.getElementById('v');
                    let calls=0;
                    function removed(event){calls=100;}
                    go.addEventListener('click',removed);
                    go.addEventListener('click',removed);
                    go.removeEventListener('click',removed);
                    go.addEventListener('click',function(event){
                        if(event.target!==go || event.type!=='click'){missing();}
                        calls++;
                        video.play();
                        setTimeout(function(){video.play();},0);
                    });
                "#,
        )
        .unwrap();
        let go = e.find_id("go").unwrap();
        v.callback(e, e.nodes[go as usize].callback, go).unwrap();
        script(e, v, b"if(calls!==1){missing();}").unwrap();
        assert_eq!(
            v.take_media_action().unwrap().kind,
            media::MediaActionKind::Play
        );
        assert_eq!(v.pump(e, 0), Err(js::Error::Gesture));
        assert!(v.take_media_action().is_none());
    });
}

#[test]
fn video_source_layout_native_actions_and_real_completion_events() {
    with_engine(|e, v| {
        e.parse(b"<video id='v' controls width='280' height='160'><source src='clip.mpg'></video><p id='out'>waiting</p>", false, entity).unwrap();
        e.layout(400, Metrics::fixed(advance, height)).unwrap();
        let video = e.find_id("v").unwrap();
        assert_eq!(e.nodes[video as usize].bounds.w, 280);
        assert_eq!(e.nodes[video as usize].bounds.h, 160);
        assert!(e.nodes[video as usize].controls);
        script(
            e,
            v,
            br#"
                    let video=document.getElementById('v');
                    if(video.currentSrc!=='clip.mpg' || video.paused!==true){missing();}
                    video.addEventListener('timeupdate',function(event){
                        if(event.target!==video || event.type!=='timeupdate'){missing();}
                        document.getElementById('out').textContent=video.currentTime;
                    });
                    video.load();
                    video.currentTime=1.25;
                    video.volume=0.5;
                    video.muted=true;
                "#,
        )
        .unwrap();
        let load = v.take_media_action().unwrap();
        assert_eq!(load.kind, media::MediaActionKind::Load);
        assert_eq!(e.text(load.source), "clip.mpg");
        let seek = v.take_media_action().unwrap();
        assert_eq!(seek.kind, media::MediaActionKind::Seek);
        assert_eq!(seek.time_ms, 1250);
        let volume = v.take_media_action().unwrap();
        assert_eq!(volume.volume_milli, 500);
        let muted = v.take_media_action().unwrap();
        assert_eq!(muted.volume_milli, 500);
        assert!(muted.muted);
        script(
            e,
            v,
            b"if(video.currentTime!==0 || video.volume!==1){missing();}",
        )
        .unwrap();
        assert_eq!(script(e, v, b"video.play();"), Err(js::Error::Gesture));
        let source = e.store(b"video.play();").unwrap();
        v.run_user_script(e, source).unwrap();
        let play = v.take_media_action().unwrap();
        assert_eq!(play.kind, media::MediaActionKind::Play);
        assert_eq!(play.volume_milli, 500);
        assert!(play.muted);
        let snapshot = media::MediaSnapshot {
            generation: load.generation,
            node: video,
            current_time_ms: 1250,
            duration_ms: 5000,
            volume_milli: 500,
            paused: false,
            ready_state: 4,
            ..media::MediaSnapshot::EMPTY
        };
        v.update_media(e, snapshot, media::MediaEvent::TimeUpdate)
            .unwrap();
        let out = e.find_id("out").unwrap();
        assert_eq!(
            e.text(e.nodes[e.nodes[out as usize].first as usize].text),
            "waiting"
        );
        v.pump(e, 100).unwrap();
        assert_eq!(
            e.text(e.nodes[e.nodes[out as usize].first as usize].text),
            "1.25"
        );
        script(
            e,
            v,
            b"if(video.duration!==5 || video.volume!==0.5 || video.paused){missing();}",
        )
        .unwrap();
        assert_eq!(
            script(e, v, b"video.currentTime=0.0001;"),
            Err(js::Error::Arithmetic)
        );
        assert_eq!(
            script(e, v, b"video.volume=1.1;"),
            Err(js::Error::Arithmetic)
        );
        script(e, v, b"video.src='other.mpg';").unwrap();
        assert!(!v
            .update_media(e, snapshot, media::MediaEvent::Ended)
            .unwrap());
        let replacement = v.take_media_action().unwrap();
        assert_ne!(replacement.generation, snapshot.generation);
        assert_eq!(e.text(replacement.source), "other.mpg");
        v.reset();
        e.parse(b"<video id='v' src='new.mpg'></video>", false, entity)
            .unwrap();
        v.pump(e, 101).unwrap();
        assert!(v.take_media_action().is_none());
        assert!(!v
            .update_media(e, snapshot, media::MediaEvent::Error)
            .unwrap());
    });
}

#[test]
fn media_action_listener_event_budgets_and_backend_errors_are_visible() {
    with_engine(|e, v| {
        e.parse(b"<video id='v' src='clip.mpg'></video>", false, entity)
            .unwrap();
        script(
            e,
            v,
            b"let video=document.getElementById('v');video.load();",
        )
        .unwrap();
        v.take_media_action().unwrap();
        assert_eq!(
            script(e, v, b"let i=0;while(i<17){video.pause();i++;}"),
            Err(js::Error::Media)
        );
        while v.take_media_action().is_some() {}
        let video = e.find_id("v").unwrap();
        let snapshot = media::MediaSnapshot {
            generation: v.generation(),
            node: video,
            error: 4,
            ..media::MediaSnapshot::EMPTY
        };
        for _ in 0..js::EVENTS {
            v.update_media(e, snapshot, media::MediaEvent::Error)
                .unwrap();
        }
        assert_eq!(
            v.update_media(e, snapshot, media::MediaEvent::Error),
            Err(js::Error::Events)
        );
        v.pump(e, 0).unwrap();
        script(e, v, b"if(video.error.code!==4){missing();}").unwrap();
        assert_eq!(
            script(
                e,
                v,
                b"let j=0;while(j<33){video.addEventListener('ended',function(){});j++;}"
            ),
            Err(js::Error::Listeners)
        );
        assert_eq!(
            script(e, v, b"fetch('clip.mpg');"),
            Err(js::Error::Reference)
        );
    });
}

#[test]
fn object_spread_evaluates_once_in_order_and_preserves_shallow_references() {
    with_engine(|e, v| {
        script(
            e,
            v,
            br#"
            let nested={value:1};let source={x:1,nested:nested};
            let order=0;
            function get(){order=order*10+2;return source;}
            function first(){order=order*10+1;return 0;}
            function last(){order=order*10+3;return 4;}
            let copy={x:first(),...get(),x:last()};
            copy.nested.value=9;copy.x=5;
            if(order!==123 || copy===source || copy.nested!==nested ||
               source.nested.value!==9 || source.x!==1 || copy.x!==5){missing();}
            let values=[7,8];values.extra='yes';values['+9']=11;values['09']=12;
            if(values.length!==2){missing();}
            let plain={...values,...'ab',...null,...undefined,...true,...12,...1.5};
            if(plain[0]!=='a' || plain[1]!=='b' || plain.extra!=='yes' ||
               plain.length!==undefined || plain.push!==undefined ||
               plain['+9']!==11 || plain['09']!==12){missing();}
            let keys={'2147483647':1,'+1':2,'01':3,'1':4};
            let copied={...keys};copied[2147483647]=5;copied[1]=6;
            if(copied['2147483647']!==5 || copied['1']!==6 ||
               copied['+1']!==2 || copied['01']!==3){missing();}
        "#,
        )
        .unwrap();
    });
}


#[test]
fn shorthand_looks_up_each_value_in_order_and_keeps_reference_identity() {
    with_engine(|e, v| {
        script(
            e,
            v,
            br#"
            let nested={value:1};let x=1;let a=2;
            let callback=function(){return nested.value;};
            function advance(){x=3;return 0;}
            let copied={nested,callback,x,step:advance(),x,...{x:9,a:8},a,x};
            copied.nested.value=7;
            if(copied.x!==3 || copied.a!==2 || copied.nested!==nested ||
               copied.callback!==callback || copied.callback()!==7){missing();}
            x=5;if(copied.x!==3){missing();}
            let __proto__=nested;let own={__proto__};
            if(own.__proto__!==nested){missing();}
        "#,
        )
        .unwrap();
    });
}


#[test]
fn default_parameters_evaluate_per_call_only_for_undefined_in_source_order() {
    with_engine(|e, v| {
        script(e,v,br#"
            let order=0;function step(n){order=order*10+n;return n;}
            function choose(a=step(1),b=step(2),c=a){return {a,b,c};}
            let first=choose();if(order!==12 || first.a!==1 || first.b!==2 || first.c!==1){missing();}
            order=0;let second=choose(undefined,9);if(order!==1 || second.b!==9 || second.c!==1){missing();}
            order=0;let explicit=choose(null,false,0);
            if(order!==0 || explicit.a!==null || explicit.b!==false || explicit.c!==0){missing();}
            function fresh(value={items:[1]}){return value;}
            let left=fresh();let right=fresh();left.items.push(2);
            if(left===right || left.items===right.items || right.items.length!==1){missing();}
            function numeric(value=3,){return value;}
            for(let i=0;i<300;i++){if(numeric()!==3){missing();}}
            let expression=function(value=5,other=value){return other;};
            function contextual(let=4){return let;}
            if(expression()!==5 || expression(null)!==null || contextual()!==4){missing();}
            function plain(value){var value=4;return value;}
            if(plain(2)!==4){missing();}
        "#).unwrap();
    });
}


#[test]
fn default_closures_keep_parameters_separate_from_hoisted_body_bindings() {
    with_engine(|e, v| {
        script(
            e,
            v,
            br#"
            let value=12;function outer(){return 7;}
            function independent(a=value,get=function(){return a;}){
                var a=9;let local=3;return get()+a+hoisted();
                function hoisted(){return local;}
            }
            if(independent()!==24){missing();}
            function scope(a=outer()){function outer(){return 99;}return a;}
            if(scope()!==7){missing();}
            function retained(a=1,get=function(){return a;}){
                if(false){var a=9;}a=8;return get;
            }
            let get=retained();if(get()!==1){missing();}
            function copy(a=3){var a;return a;}if(copy()!==3){missing();}
            function last(a=1){return fn();function fn(){return 2;}function fn(){return 4;}}
            if(last()!==4){missing();}
            function replaced(a=1){fn=8;function fn(){return 2;}return fn;}
            if(replaced()!==8){missing();}
            function lexical(a=1){let before=after;let after=2;return before;}
        "#,
        )
        .unwrap();
        assert_eq!(script(e, v, b"lexical();"), Err(js::Error::Reference));
    });
}


#[test]
fn parameter_tdz_includes_supplied_later_arguments_and_writes() {
    with_engine(|e, v| {
        script(
            e,
            v,
            br#"
            let later=99;let progress=0;
            function read(a=later,later=2){return a+later;}
            function self(a=a){return a;}
            function write(a=(later=3),later=2){return a;}
            function effect(a=(progress=1),b=later,later=2){return b;}
        "#,
        )
        .unwrap();
        for source in [
            b"read();".as_slice(),
            b"read(undefined,4);",
            b"self();",
            b"write();",
            b"effect();",
        ] {
            assert_eq!(script(e, v, source), Err(js::Error::Reference));
        }
        script(
            e,
            v,
            b"if(progress!==1 || later!==99 || read(4)!==6){missing();}",
        )
        .unwrap();
        assert_eq!(
            script(
                e,
                v,
                b"function recursive(a=recursive()){return a;}recursive();"
            ),
            Err(js::Error::Recursion)
        );
        assert_eq!(
            script(
                e,
                v,
                b"function spin(){while(true){}}function wait(a=spin()){return a;}wait();"
            ),
            Err(js::Error::Operations)
        );
    });
    with_engine(|e, v| {
        let parameters = (0..129)
            .map(|i| std::format!("p{i}"))
            .collect::<std::vec::Vec<_>>()
            .join(",");
        let source =
            std::format!("let prior=1;function limited(first=1,{parameters}){{}}limited();");
        assert_eq!(script(e, v, source.as_bytes()), Err(js::Error::Bindings));
        script(e, v, b"if(prior!==1){missing();}").unwrap();
    });
    for (unary, expected) in [(28, Ok(())), (29, Err(js::Error::Recursion))] {
        with_engine(|e, v| {
            let source = std::format!(
                "function exact(value={}true){{return value;}}exact();",
                "!".repeat(unary)
            );
            assert_eq!(script(e, v, source.as_bytes()), expected);
            script(e, v, b"if(exact(true)!==true){missing();}").unwrap();
        });
    }
}


#[test]
fn invalid_default_parameter_forms_fail_before_script_effects() {
    for (source, error) in [
        (b"function f(a=){}".as_slice(), js::Error::Syntax),
        (b"function f(a=1,a){}", js::Error::Syntax),
        (b"function f(a=1,,b){}", js::Error::Syntax),
        (b"function f(true=1){}", js::Error::Syntax),
        (b"function f(extends=1){}", js::Error::Syntax),
        (b"function f(a=1){let a=2;}", js::Error::Syntax),
        (b"function f(a=1){'use strict';}", js::Error::Syntax),
        (
            b"function f(a=1){function value(){}let value=2;}",
            js::Error::Syntax,
        ),
        (
            b"function f(a=1){let value=2;if(false){var value=3;}}",
            js::Error::Syntax,
        ),
        (b"function f(a=1,...rest){}", js::Error::Unsupported),
        (b"function f({a}=1){}", js::Error::Unsupported),
        (b"function f([a]=1){}", js::Error::Unsupported),
        (
            b"function f(a=1){async function later(x=1){}}",
            js::Error::Unsupported,
        ),
    ] {
        with_engine(|e, v| {
            let mut program = b"let prior=1;".to_vec();
            program.extend_from_slice(source);
            assert_eq!(script(e, v, &program), Err(error), "{source:?}");
            assert_eq!(script(e, v, b"prior;"), Err(js::Error::Reference));
        });
    }
}


#[test]
fn arrows_return_expressions_or_blocks_and_keep_live_lexical_closures() {
    with_engine(|e, v| {
        script(
            e,
            v,
            br#"
            let offset=1;let add=x=>x+offset;let pair=(a,b)=>a+b;
            let nested=x=>y=>x+y;let object=()=>({offset});
            if(add(2)!==3 || pair(2,4)!==6 || nested(3)(4)!==7 || object().offset!==1){missing();}
            offset=7;if(add(2)!==9){missing();}
            let block=x=>{var x;return later();function later(){return x+1;}};
            if(block(3)!==4){missing();}
            let empty=()=>{};if(empty()!==undefined || add.prototype!==undefined){missing();}
            let first=()=>1;let second=()=>1;if(first===second){missing();}
            function callbacks(arguments){return ()=>arguments;}
            let lexical=callbacks(9);if(lexical(3)!==9){missing();}
            function defaults(fn=x=>x+1){return fn(3);}if(defaults()!==4){missing();}
            let async=()=>4;if(async()!==4){missing();}
        "#,
        )
        .unwrap();
        assert_eq!(
            script(e, v, b"let absent=()=>arguments;absent(2);"),
            Err(js::Error::Unsupported)
        );
    });
}


#[test]
fn templates_cook_text_and_interpolate_primitives_left_to_right() {
    with_engine(|e, v| {
        e.parse(b"<p id='out'>Original</p>", false, entity).unwrap();
        script(e,v,br#"
            let count=0;
            let value=`A${count=count+1}B${count=count+1}C${true}/${null}/${undefined}/${1.25}/${-0.0}`;
            if(value!=='A1B2Ctrue/null/undefined/1.25/0' || count!==2){missing();}
            if(`${1+2}${3+4}`!=='37' || `prefix`!=='prefix' || ``!==''){missing();}
            document.getElementById('out').textContent=`\b\0\f\v\x41\u0042\u{43}\q\\\`\${raw}`+'!';
        "#).unwrap();
        let out = e.find_id("out").unwrap();
        assert_eq!(
            e.text(e.nodes[e.nodes[out as usize].first as usize].text)
                .as_bytes(),
            b"\x08\0\x0c\x0bABCq\\`${raw}!"
        );
        script(
            e,
            v,
            b"document.getElementById('out').textContent=`one\r\ntwo\rthree\\\r\nfour\\\nfive`;",
        )
        .unwrap();
        assert_eq!(
            e.text(e.nodes[e.nodes[out as usize].first as usize].text),
            "one\ntwo\nthreefourfive"
        );
    });
}


#[test]
fn nullish_assignment_reads_references_once_and_preserves_values_identity_and_order() {
    with_engine(|e, v| {
        e.parse(b"<p id='out'>Original</p>", false, entity).unwrap();
        script(e,v,br"
            let writes=0;function source(){writes++;return 7;}
            let a=null;let first=a ??= source();let second=a ??= missing();
            let zero=0;let falseValue=false;let empty='';let nan=NaN;
            zero ??= missing();falseValue ??= missing();empty ??= missing();nan ??= missing();
            const fixed=9;let kept=fixed ??= missing();
            if(first!==7 || second!==7 || writes!==1 || zero!==0 || falseValue!==false
                || empty!=='' || nan===nan || kept!==9){missing();}
            let object={value:3};let left;let right=null;let nested=left ??= right ??= object;
            if(left!==object || right!==object || nested!==object){missing();}
            (left) ??= missing();let fn=()=>4;let functionValue;functionValue ??= fn;
            if(functionValue!==fn){missing();}
            let original={slot:null};let current=original;let bases=0;let keys=0;let key='slot';
            function base(){bases++;return current;}function index(){keys++;return key;}
            function change(){current={slot:9};key='other';return 8;}
            let assigned=base()[index()] ??= change();
            if(assigned!==8 || original.slot!==8 || current.slot!==9 || bases!==1 || keys!==1){missing();}
            let skip=base().slot ??= missing();if(skip!==9 || bases!==2){missing();}
            let array=[];let at=0;array[at++] ??= 5;if(at!==1 || array[0]!==5 || array.length!==1){missing();}
            let value;function update(){value=6;return 4;}value ??= update();if(value!==4){missing();}
            let conditional;conditional ??= false ? missing() : 2;
            let nullish;nullish ??= null ?? 3;let precedence=true ? nullish ??= missing() : 9;
            let re;re ??= /[)]/;let template=`${true ? (false ? 0 : (nullish ??= missing())) : 0}`;
            if(conditional!==2 || nullish!==3 || precedence!==3 || !re.test(')') || template!=='3'){missing();}
            document.getElementById('out').textContent=`Assign ${first}/${assigned}/${conditional}`;
        ").unwrap();
        let out = e.find_id("out").unwrap();
        assert_eq!(
            e.text(e.nodes[e.nodes[out as usize].first as usize].text),
            "Assign 7/8/2"
        );
    });
}


#[test]
fn nullish_assignment_tdz_const_invalid_targets_and_unsupported_constructs_keep_real_effects() {
    for (source,error,text) in [
        ("document.getElementById('out').textContent='Before';value ??= (document.getElementById('out').textContent='bad');let value=null;",
            js::Error::Reference,"Before"),
        ("document.getElementById('out').textContent='Before';unknown ??= (document.getElementById('out').textContent='bad');",
            js::Error::Reference,"Before"),
        ("const value=null;document.getElementById('out').textContent='Before';value ??= (document.getElementById('out').textContent='After');",
            js::Error::Type,"After"),
        ("document.getElementById('out').textContent='Before';let nil=null;nil.value ??= (document.getElementById('out').textContent='bad');",
            js::Error::Type,"Before"),
        ("document.getElementById('out').textContent='bad';let nil=null;nil?.value ??= 7;",js::Error::Syntax,"Original"),
        ("document.getElementById('out').textContent='bad';(1+2) ??= 7;",js::Error::Syntax,"Original"),
        ("document.getElementById('out').textContent='bad';(true ? 1 : 2) ??= 7;",js::Error::Syntax,"Original"),
        ("document.getElementById('out').textContent='bad';missing() ??= 7;",js::Error::Syntax,"Original"),
        ("document.getElementById('out').textContent='bad';let value;value ??= ;",js::Error::Syntax,"Original"),
        ("document.getElementById('out').textContent='bad';let value;value &&= 7;",js::Error::Unsupported,"Original"),
        ("document.getElementById('out').textContent='bad';let value;value ||= 7;",js::Error::Unsupported,"Original"),
        ("document.getElementById('out').textContent='bad';let object={get value(){return 7;}};object.value ??= 8;",
            js::Error::Unsupported,"Original"),
    ] {
        with_engine(|e,v| {
            e.parse(b"<p id='out'>Original</p>",false,entity).unwrap();
            assert_eq!(script(e,v,source.as_bytes()),Err(error),"{source}");
            let out=e.find_id("out").unwrap();
            assert_eq!(e.text(e.nodes[e.nodes[out as usize].first as usize].text),text,"{source}");
        });
    }
}


#[test]
fn nullish_assignment_keeps_recursion_operation_and_reset_limits() {
    with_engine(|e, v| {
        assert_eq!(
            script(
                e,
                v,
                b"let value;function recurse(){return value ??= recurse();}recurse();"
            ),
            Err(js::Error::Recursion)
        );
        v.reset();
        assert_eq!(
            script(
                e,
                v,
                b"let value=7;for(var i=0;i<30000;i++){value ??= missing();}"
            ),
            Err(js::Error::Operations)
        );
        v.reset();
        for _ in 0..4 {
            script(
                e,
                v,
                b"let object={value:7};let alias;alias ??= object;if(alias!==object){missing();}",
            )
            .unwrap();
            v.reset();
        }
    });
}


#[test]
fn conditionals_choose_once_preserve_truthiness_identity_and_expression_precedence() {
    with_engine(|e, v| {
        e.parse(b"<p id='out'>Original</p>", false, entity).unwrap();
        script(
            e,
            v,
            br"
            let effects='';function value(label,result){effects=effects+label;return result;}
            let first=value('a',true) ? value('b',7) : missing();
            let second=value('c',false) ? missing() : value('d',9);
            function choose(test){return test ? 1 : 2;}
            if(choose(false)!==2 || choose(0)!==2 || choose('')!==2 || choose(null)!==2
                || choose(undefined)!==2 || choose(NaN)!==2 || choose(0.0)!==2
                || choose(-0.0)!==2 || choose(-2.5)!==1 || choose([])!==1
                || choose({})!==1 || choose('x')!==1 || effects!=='abcd'){missing();}
            let object={value:3};let alias=true ? object : missing();let fn=()=>4;
            let same=false ? missing() : fn;if(alias!==object || same!==fn){missing();}
            let right=true ? 0 : true ? 1 : 2;let nested=true ? false ? 1 : 2 : 3;
            let nullish=null ?? false ? missing() : 4;let logical=false || true ? 5 : missing();
            let arithmetic=1+2*3===7 ? 6 : missing();let assigned;
            assigned=false ? missing() : 8;let slot=0;
            let branch=true ? slot=2 : slot=3;
            if(right!==0 || nested!==2 || nullish!==4 || logical!==5 || arithmetic!==6
                || assigned!==8 || branch!==2 || slot!==2){missing();}
            let fields={value:false ? 1 : 2,next:3};let list=[true ? 4 : 5,6];
            function parameter(value=false ? missing() : 7){return value;}
            let arrow=true ? ()=>7 : ()=>missing();
            let re=(true ? /[)]/ : null);let template=`${true ? /[}]/.test('}') : false}`;
            if(fields.value!==2 || fields.next!==3 || list[0]!==4 || list[1]!==6
                || parameter()!==7 || arrow()!==7 || !re.test(')') || template!=='true'){missing();}
            document.getElementById('out').textContent=`Conditional ${first}/${second}/${nested}`;
        ",
        )
        .unwrap();
        let out = e.find_id("out").unwrap();
        assert_eq!(
            e.text(e.nodes[e.nodes[out as usize].first as usize].text),
            "Conditional 7/9/2"
        );
    });
}


#[test]
fn conditional_missing_branches_and_invalid_targets_reject_before_real_effects() {
    for expression in [
        "true ? : 2",
        "true ? 1",
        "true ? 1 :",
        "true ? 1 : ;",
        "true ? 1 : false ? : 2",
        "(true ? 1 : 2)=3",
        "(true ? 1 : 2)++",
    ] {
        with_engine(|e, v| {
            e.parse(b"<p id='out'>Original</p>", false, entity).unwrap();
            let source =
                std::format!("document.getElementById('out').textContent='bad';{expression};");
            assert_eq!(
                script(e, v, source.as_bytes()),
                Err(js::Error::Syntax),
                "{expression}"
            );
            let out = e.find_id("out").unwrap();
            assert_eq!(
                e.text(e.nodes[e.nodes[out as usize].first as usize].text),
                "Original"
            );
        });
    }
    with_engine(|e, v| {
        e.parse(b"<p id='out'>Original</p>", false, entity).unwrap();
        assert_eq!(
            script(
                e,
                v,
                b"document.getElementById('out').textContent='Before';false ? 1 : missing();"
            ),
            Err(js::Error::Reference)
        );
        let out = e.find_id("out").unwrap();
        assert_eq!(
            e.text(e.nodes[e.nodes[out as usize].first as usize].text),
            "Before"
        );
        v.reset();
        assert_eq!(
            script(
                e,
                v,
                b"document.getElementById('out').textContent='bad';true ? 1 : async ()=>2;"
            ),
            Err(js::Error::Unsupported)
        );
        assert_eq!(
            e.text(e.nodes[e.nodes[out as usize].first as usize].text),
            "Before"
        );
    });
}


#[test]
fn conditionals_keep_operation_recursion_and_reset_limits() {
    with_engine(|e, v| {
        e.parse(b"<p id='out'>Original</p>", false, entity).unwrap();
        let source = std::format!(
            "document.getElementById('out').textContent='bad';{}1{};",
            "true ? ".repeat(35),
            " : 2".repeat(35)
        );
        assert_eq!(script(e, v, source.as_bytes()), Err(js::Error::Recursion));
        let out = e.find_id("out").unwrap();
        assert_eq!(
            e.text(e.nodes[e.nodes[out as usize].first as usize].text),
            "Original"
        );
        v.reset();
        assert_eq!(
            script(
                e,
                v,
                b"function recurse(){return true ? recurse() : missing();}recurse();"
            ),
            Err(js::Error::Recursion)
        );
        v.reset();
        assert_eq!(
            script(e, v, b"for(var i=0;i<30000;i++){i ? 1 : 2;}"),
            Err(js::Error::Operations)
        );
        v.reset();
        for _ in 0..4 {
            script(e,v,b"let object={value:7};let alias=true ? object : missing();if(alias!==object){missing();}").unwrap();
            v.reset();
        }
    });
}


#[test]
fn nullish_coalescing_preserves_values_identity_precedence_and_short_circuit_effects() {
    with_engine(|e, v| {
        e.parse(b"<p id='out'>Original</p>", false, entity).unwrap();
        script(e,v,br"
            let effects='';function value(label,result){effects=effects+label;return result;}
            let a=value('a',null) ?? value('b',7);
            let b=value('c',false) ?? value('bad',8);
            let c=value('d',0) ?? missing();let d=value('e','') ?? missing();
            let object={value:3};let same=object ?? missing();let fn=()=>4;
            let functionValue=fn ?? missing();let nan=NaN ?? missing();
            if(a!==7 || b!==false || c!==0 || d!=='' || same!==object
                || functionValue!==fn || nan===nan || effects!=='abcde'){missing();}
            let fallback=undefined ?? null ?? value('f',9);
            let sum=null ?? 1+2*3;let equality=null ?? 1===1;let assigned;
            assigned=null ?? 5;
            if(fallback!==9 || sum!==7 || equality!==true || assigned!==5 || effects!=='abcdef'){missing();}
            if((null ?? (false || 7))!==7 || ((null ?? false) || 2)!==2
                || (null ?? (true && 5))!==5 || (0 && (null ?? 4))!==0
                || ('keep' ?? (null ?? missing()))!=='keep'){missing();}
            let re=(null ?? /[)]/);if(!re.test(')')){missing();}
            let template=`${(null ?? /[}]/).test('}')}`;if(template!=='true'){missing();}
            let nil=null;let [defaulted=null ?? 8]=[];
            function parameter(value=null ?? 4){return value;}
            if((nil?.value ?? 5)!==5 || (object?.value ?? missing())!==3
                || defaulted!==8 || parameter()!==4){missing();}
            document.getElementById('out').textContent=`Nullish ${a}/${fallback}/${sum}`;
        ").unwrap();
        let out = e.find_id("out").unwrap();
        assert_eq!(
            e.text(e.nodes[e.nodes[out as usize].first as usize].text),
            "Nullish 7/9/7"
        );
    });
}


#[test]
fn nullish_mixing_and_assignment_reject_before_effects_and_rhs_errors_remain_real() {
    for expression in [
        "null ?? false || 7",
        "false || null ?? 7",
        "null ?? true && 7",
        "true && null ?? 7",
        "null ?? false || null ?? 7",
    ] {
        with_engine(|e, v| {
            e.parse(b"<p id='out'>Original</p>", false, entity).unwrap();
            let source = std::format!(
                "document.getElementById('out').textContent='bad';let x={expression};"
            );
            assert_eq!(
                script(e, v, source.as_bytes()),
                Err(js::Error::Syntax),
                "{expression}"
            );
            let out = e.find_id("out").unwrap();
            assert_eq!(
                e.text(e.nodes[e.nodes[out as usize].first as usize].text),
                "Original"
            );
        });
    }
    with_engine(|e, v| {
        e.parse(b"<p id='out'>Original</p>", false, entity).unwrap();
        assert_eq!(
            script(
                e,
                v,
                b"document.getElementById('out').textContent='bad';let x; x &&= 7;"
            ),
            Err(js::Error::Unsupported)
        );
        let out = e.find_id("out").unwrap();
        assert_eq!(
            e.text(e.nodes[e.nodes[out as usize].first as usize].text),
            "Original"
        );
        assert_eq!(
            script(
                e,
                v,
                b"document.getElementById('out').textContent='Before';null ?? missing();"
            ),
            Err(js::Error::Reference)
        );
        assert_eq!(
            e.text(e.nodes[e.nodes[out as usize].first as usize].text),
            "Before"
        );
    });
}


#[test]
fn nullish_coalescing_keeps_operation_recursion_and_reset_limits() {
    with_engine(|e, v| {
        assert_eq!(
            script(
                e,
                v,
                b"function recurse(){return null ?? recurse();}recurse();"
            ),
            Err(js::Error::Recursion)
        );
        v.reset();
        assert_eq!(
            script(e, v, b"for(var i=0;i<30000;i++){null ?? i;}"),
            Err(js::Error::Operations)
        );
        v.reset();
        for _ in 0..4 {
            script(e,v,b"let object={value:7};let alias=object ?? missing();if(alias!==object){missing();}").unwrap();
            v.reset();
        }
    });
}


#[test]
fn array_declarations_evaluate_once_and_bind_holes_defaults_and_kinds_left_to_right() {
    with_engine(|e, v| {
        script(e,v,br"
            let input=[undefined,null,false,0,''];let calls=0;
            function source(){calls++;return input;}
            let [first=7,second=8,third=9,fourth=10,fifth=11]=source();
            if(calls!==1 || first!==7 || second!==null || third!==false || fourth!==0 || fifth!==''){missing();}
            let [,hole,,last=3]=[1,2];if(hole!==2 || last!==3){missing();}
            let [country='US',language='en']=['GB'];if(country!=='GB' || language!=='en'){missing();}
            let [earlier=1,later=earlier+1]=[];if(earlier!==1 || later!==2){missing();}
            const [fixed=4]=[];if(fixed!==4){missing();}
            var [before=after,after=2]=[];if(before!==undefined || after!==2){missing();}
            var [duplicate,duplicate]=[3,4];if(duplicate!==4){missing();}
            let [a,b,c='end']='ab';if(a!=='a' || b!=='b' || c!=='end'){missing();}
            let []=source();if(calls!==2){missing();}
            function fresh(){let [object={value:1}]=[];return object;}
            let one=fresh();let two=fresh();if(one===two || one.value!==1){missing();}
            function separated(value=9){var [value]=[2];return value;}
            if(separated()!==2){missing();}
            function ordinary(value){let [other=3]=[];var [value]=[2];return value+other;}
            if(ordinary(1)!==5){missing();}
        ").unwrap();
        assert_eq!(script(e, v, b"fixed=5;"), Err(js::Error::Type));
    });
}


#[test]
fn array_declaration_iteration_observes_mutations_but_exhaustion_is_sticky() {
    with_engine(|e, v| {
        script(
            e,
            v,
            br"
            let live=[undefined];function append(){live.push(2);return 1;}
            let [first=append(),second]=live;if(first!==1 || second!==2){missing();}
            let empty=[];function add(){empty.push(4);return 3;}
            let [done=add(),stillDone=8]=empty;
            if(done!==3 || stillDone!==8 || empty[0]!==4){missing();}
            let sparse=[1];sparse[2]=3;let [a,b=2,c]=sparse;
            if(a!==1 || b!==2 || c!==3){missing();}
            let read;function retain(){let [value=7,fn=()=>value]=[];read=fn;}
            retain();if(read()!==7){missing();}
            for(let [index=0]=[];index<3;index++){if(index<0){missing();}}
        ",
        )
        .unwrap();
    });
}


#[test]
fn array_declaration_tdz_errors_and_unsupported_patterns_preserve_real_effects() {
    for (source,error,text) in [
        ("let later=99;{let [first=later,later=2]=[];}",js::Error::Reference,"Original"),
        ("let [first=(document.getElementById('out').textContent='Before'),second=later,later=2]=[];",
            js::Error::Reference,"Before"),
        ("let [value=value]=[];",js::Error::Reference,"Original"),
        ("let [value]=value;",js::Error::Reference,"Original"),
        ("function source(){document.getElementById('out').textContent='Before';return null;}let [value]=source();",
            js::Error::Type,"Before"),
        ("document.getElementById('out').textContent='Before';let []=undefined;",
            js::Error::Type,"Before"),
        ("document.getElementById('out').textContent='Before';let [value]=new Set([1]);",
            js::Error::Unsupported,"Before"),
        ("document.getElementById('out').textContent='Before';let [value]={'0':1,length:1};",
            js::Error::Unsupported,"Before"),
        ("document.getElementById('out').textContent='bad';let [a,a]=[];",js::Error::Syntax,"Original"),
        ("document.getElementById('out').textContent='bad';var [a];",js::Error::Syntax,"Original"),
        ("document.getElementById('out').textContent='bad';let [a=]=[];",js::Error::Syntax,"Original"),
        ("document.getElementById('out').textContent='bad';let [a,...rest]=[];",js::Error::Unsupported,"Original"),
        ("document.getElementById('out').textContent='bad';let [[a]]=[];",js::Error::Unsupported,"Original"),
        ("document.getElementById('out').textContent='bad';let [{a}]=[];",js::Error::Unsupported,"Original"),
        ("document.getElementById('out').textContent='bad';let {a}={a:1};",js::Error::Unsupported,"Original"),
        ("document.getElementById('out').textContent='bad';let a;[a]=[1];",js::Error::Unsupported,"Original"),
        ("document.getElementById('out').textContent='bad';function fn([a]){}",js::Error::Unsupported,"Original"),
        ("document.getElementById('out').textContent='bad';function fn(a){let [a]=[];}",js::Error::Syntax,"Original"),
        ("document.getElementById('out').textContent='bad';function fn(){let a;var [a]=[];}",js::Error::Syntax,"Original"),
        ("document.getElementById('out').textContent='bad';function fn(){let a;{var [a]=[];}}",js::Error::Syntax,"Original"),
    ] {
        with_engine(|e,v| {
            e.parse(b"<p id='out'>Original</p>",false,entity).unwrap();
            assert_eq!(script(e,v,source.as_bytes()),Err(error),"{source}");
            let out=e.find_id("out").unwrap();
            assert_eq!(e.text(e.nodes[e.nodes[out as usize].first as usize].text),text,"{source}");
        });
    }
    with_engine(|e, v| {
        assert_eq!(
            script(e, v, b"let [first=1,second=missing()]=[];"),
            Err(js::Error::Reference)
        );
        script(e, v, b"if(first!==1){missing();}").unwrap();
        assert_eq!(script(e, v, b"second;"), Err(js::Error::Reference));
    });
}


#[test]
fn array_declarations_keep_operation_recursion_binding_and_reset_quotas() {
    with_engine(|e, v| {
        assert_eq!(
            script(
                e,
                v,
                b"function recurse(){let [value=recurse()]=[];return value;}recurse();"
            ),
            Err(js::Error::Recursion)
        );
        v.reset();
        assert_eq!(
            script(e, v, b"for(var i=0;i<30000;i++){var [value]= 'a';}"),
            Err(js::Error::Operations)
        );
        v.reset();
        let names: std::string::String = (0..129).map(|i| std::format!("name{i},")).collect();
        let source = std::format!("let [{names}]=[];");
        assert_eq!(script(e, v, source.as_bytes()), Err(js::Error::Bindings));
        v.reset();
        script(e, v, b"let [value=3]=[];setTimeout(()=>missing(),1);").unwrap();
        v.reset();
        v.pump(e, 1).unwrap();
        script(e, v, b"let [fresh=4]=[];if(fresh!==4){missing();}").unwrap();
    });
}


#[test]
fn optional_chains_skip_only_nullish_bases_keys_and_call_arguments() {
    with_engine(|e, v| {
        script(
            e,
            v,
            br"
            let effects=0;let nil=null;let absent=undefined;
            if(nil?.x.y[effects++].fn(effects++)!==undefined
                || absent?.[effects++].x(effects++)!==undefined || effects!==0){missing();}
            let object={nested:{value:7},fn:value=>value+1};
            if(object?.nested.value!==7 || object?.['nested'].value!==7
                || object?.fn(3)!==4 || object?.missing?.value!==undefined){missing();}
            if(new URL('https://example.org')?.href!=='https://example.org/'
                || new Set()?.size!==0){missing();}
            if((0)?.[effects++]!==undefined || false?.[effects++]!==undefined
                || ''?.[effects++]!==undefined || effects!==3 || ''?.length!==0
                || 'abc'?.[0]!=='a' || 'abc'?.['1']!=='b'){missing();}
            let reads=0;function get(){reads++;return object;}
            if(get()?.nested.value!==7 || reads!==1){missing();}
            let fallback=nil?.x || 'fallback';
            if(fallback!=='fallback' || (nil?.x)!==undefined
                || (nil?.x)?.y!==undefined){missing();}
            let calls=0;let called={fn:()=>{calls++;return null;}};
            if(called?.fn()?.x.y!==undefined || calls!==1){missing();}
        ",
        )
        .unwrap();
    });
}


#[test]
fn optional_chain_grouping_receiver_and_live_callbacks_remain_real() {
    with_engine(|e, v| {
        e.parse(
            b"<video id='video' src='clip.mpg'></video><p id='out'>Original</p>",
            false,
            entity,
        )
        .unwrap();
        script(e,v,br"
            let set=new Set([1]);let gets=0;function get(){gets++;return set;}
            if(!get()?.add(2).has(2) || gets!==1 || !(set?.['add'])(3).has(3)
                || set.size!==3){missing();}
            let video=document.getElementById('video');video?.pause();
            document.getElementById('none')?.play();
            let current={value:1};let read=()=>current?.value;
            setTimeout(()=>{current=null;document.getElementById('out').textContent=`Optional ${read()}`;},1);
        ").unwrap();
        assert_eq!(
            v.take_media_action().unwrap().kind,
            media::MediaActionKind::Pause
        );
        assert!(v.take_media_action().is_none());
        v.pump(e, 1).unwrap();
        let out = e.find_id("out").unwrap();
        assert_eq!(
            e.text(e.nodes[e.nodes[out as usize].first as usize].text),
            "Optional undefined"
        );
    });
}


#[test]
fn optional_chain_errors_do_not_hide_undefined_values_or_invalid_targets() {
    for (source, error, text) in [
        (
            "let value=null;document.getElementById('out').textContent='Before';(value?.x).y;",
            js::Error::Type,
            "Before",
        ),
        (
            "let value={};document.getElementById('out').textContent='Before';value?.missing.next;",
            js::Error::Type,
            "Before",
        ),
        (
            "document.getElementById('out').textContent='Before';false?.missing.next;",
            js::Error::Type,
            "Before",
        ),
        (
            "document.getElementById('out').textContent='Before';unknown?.x;",
            js::Error::Reference,
            "Before",
        ),
        ("value?.x;let value=1;", js::Error::Reference, "Original"),
        (
            "let value=null;document.getElementById('out').textContent='bad';value?.x=1;",
            js::Error::Syntax,
            "Original",
        ),
        (
            "let value=null;document.getElementById('out').textContent='bad';value?.x++;",
            js::Error::Syntax,
            "Original",
        ),
        (
            "document.getElementById('out').textContent='bad';new Set?.();",
            js::Error::Syntax,
            "Original",
        ),
        (
            "let value=null;document.getElementById('out').textContent='bad';value?.();",
            js::Error::Unsupported,
            "Original",
        ),
        (
            "let value={fn:()=>1};document.getElementById('out').textContent='bad';value.fn?.();",
            js::Error::Unsupported,
            "Original",
        ),
        (
            "let value={};value?.missing(document.getElementById('out').textContent='Before');",
            js::Error::Type,
            "Before",
        ),
        (
            "let value=null;(value?.fn)(document.getElementById('out').textContent='Before');",
            js::Error::Type,
            "Before",
        ),
    ] {
        with_engine(|e, v| {
            e.parse(b"<p id='out'>Original</p>", false, entity).unwrap();
            assert_eq!(script(e, v, source.as_bytes()), Err(error), "{source}");
            let out = e.find_id("out").unwrap();
            assert_eq!(
                e.text(e.nodes[e.nodes[out as usize].first as usize].text),
                text,
                "{source}"
            );
        });
    }
}


#[test]
fn optional_chains_reuse_existing_limits_and_reset_retires_callbacks() {
    with_engine(|e, v| {
        assert_eq!(
            script(e, v, b"let recurse=()=>recurse()?.value;recurse();"),
            Err(js::Error::Recursion)
        );
        v.reset();
        assert_eq!(
            script(e, v, b"let object={};for(let i=0;i<30000;i++){object?.x;}"),
            Err(js::Error::Operations)
        );
        v.reset();
        let mut source = b"let value=null;value".to_vec();
        source.extend_from_slice(b"?.x");
        for _ in 0..40 {
            source.extend_from_slice(b".x");
        }
        source.extend_from_slice(b";");
        assert_eq!(script(e, v, &source), Err(js::Error::Recursion));
        v.reset();
        script(e, v, b"let value=null;setTimeout(()=>missing()?.x,1);").unwrap();
        v.reset();
        v.pump(e, 1).unwrap();
        script(
            e,
            v,
            b"let fresh={value:2};if(fresh?.value!==2){missing();}",
        )
        .unwrap();
    });
}


#[test]
fn sets_use_same_value_zero_identity_and_real_non_array_metadata() {
    with_engine(|e, v| {
        script(e, v, br"
            let set=new Set([NaN,NaN,-0.0,0,1,1.0,'1',null,undefined,true,false]);
            if(set.size!==8 || !set.has(NaN) || !set.has(0.0) || !set.has(1.0)
                || set.has('missing') || set.length!==undefined || set[0]!==undefined){missing();}
            if(NaN || NaN===NaN){missing();}
            let gets=0;let keys=0;function get(){gets++;return set;}function key(){keys++;return 'add';}
            get()[key()](9);if(gets!==1 || keys!==1 || set.size!==9){missing();}
            let a={value:1};let b={value:1};let fn=()=>1;
            let objects=new Set([a,a,b,fn,fn,()=>1]);
            if(objects.size!==4 || !objects.has(a) || objects.has({value:1})){missing();}
            if(objects.add(a)!==objects || objects.size!==4){missing();}
            objects.extra='yes';let spread={...objects};
            if(spread.extra!=='yes' || spread.size!==undefined || spread[0]!==undefined){missing();}
            let holes=[1];holes[2]=2;let copied=new Set(holes);
            if(copied.size!==3 || !copied.has(undefined)){missing();}
            let text=new Set('aba');let order='';text.forEach(value=>{order+=value;});
            if(order!=='ab' || new Set(null).size!==0 || new Set(undefined).size!==0
                || new Set().size!==0){missing();}
            let clone=new Set(objects);
            if(clone===objects || clone.size!==4 || !clone.has(a) || clone.extra!==undefined){missing();}
            let nanCount=0;set.forEach((value,key,owner)=>{
                if(owner!==set){missing();}if(value!==value){nanCount++;if(key===key){missing();}}
                else {if(value!==key){missing();}}
            });
            if(nanCount!==1){missing();}
        ").unwrap();
    });
}


#[test]
fn set_iteration_preserves_order_under_deletion_reinsertion_clear_and_nested_callbacks() {
    with_engine(|e, v| {
        script(
            e,
            v,
            br"
            let set=new Set([1,2,3]);let order='';let reinserted=false;
            set.forEach((value,key,owner)=>{
                order+=value;
                if(value===1){if(!owner.delete(2) || owner.delete(2)){missing();}owner.add(4);}
                if(value===3 && !reinserted){reinserted=true;owner.delete(3);owner.add(3);}
            });
            if(order!=='1343' || set.size!==3){missing();}
            let clone=new Set(set);let cloned='';clone.forEach(value=>{cloned+=value;});
            if(cloned!=='143'){missing();}
            set.clear();set.add(1).add(2);order='';
            set.forEach((value,key,owner)=>{
                order+=value;if(value===1){owner.clear();owner.add(9);}
            });
            if(order!=='19' || set.size!==1 || !set.has(9) || set.has(1)){missing();}
            let nested=0;set.forEach(()=>{clone.forEach(value=>{nested+=value;});});
            if(nested!==8){missing();}
            function retained(n){let result=new Set();result.add(()=>n);return result;}
            let first=retained(3);let second=retained(4);let total=0;
            first.forEach(fn=>{total+=fn();});second.forEach(fn=>{total+=fn();});
            if(total!==7){missing();}
            let calls=0;set.add(9,calls++);set.has(9,calls++);set.delete(88,calls++);
            set.clear(calls++);if(calls!==4 || set.size!==0){missing();}
            if(set.add()!==set || !set.has() || !set.delete() || set.size!==0){missing();}
        ",
        )
        .unwrap();
    });
}


#[test]
fn set_dispatch_scope_unsupported_inputs_and_methods_preserve_prefix_effects() {
    for (source, expected, text) in [
        ("new Set((document.getElementById('out').textContent='bad'));let Set=1;",
            js::Error::Reference,"Original"),
        ("function attempt(){new Set((document.getElementById('out').textContent='bad'));let Set=1;}attempt();",
            js::Error::Reference,"Original"),
        ("{new Set((document.getElementById('out').textContent='bad'));let Set=1;}",
            js::Error::Reference,"Original"),
        ("new URL((document.getElementById('out').textContent='bad'));let URL=1;",
            js::Error::Reference,"Original"),
        ("let Set=()=>1;new Set((document.getElementById('out').textContent='Before'));",
            js::Error::Unsupported,"Before"),
        ("let Alias=Set;document.getElementById('out').textContent='bad';new Alias();",
            js::Error::Unsupported,"Original"),
        ("Set((document.getElementById('out').textContent='Before'));",js::Error::Type,"Before"),
        ("new Set((document.getElementById('out').textContent='Before'),missing());",
            js::Error::Reference,"Before"),
        ("document.getElementById('out').textContent='Before';new Set({'0':1,length:1});",
            js::Error::Unsupported,"Before"),
        ("document.getElementById('out').textContent='Before';new Set(2);",
            js::Error::Unsupported,"Before"),
        ("let set=new Set();document.getElementById('out').textContent='Before';let add=set.add;",
            js::Error::Unsupported,"Before"),
        ("let set=new Set();document.getElementById('out').textContent='Before';set.values();",
            js::Error::Unsupported,"Before"),
        ("let set=new Set();document.getElementById('out').textContent='Before';set.size=2;",
            js::Error::Unsupported,"Before"),
        ("let set=new Set();document.getElementById('out').textContent='Before';set.forEach(1);",
            js::Error::Type,"Before"),
        ("let set=new Set();document.getElementById('out').textContent='Before';set.forEach(()=>1,{});",
            js::Error::Unsupported,"Before"),
        ("let set=new Set();document.getElementById('out').textContent='Before';set.add(document.createElement);",
            js::Error::Unsupported,"Before"),
    ] {
        with_engine(|e, v| {
            e.parse(b"<p id='out'>Original</p>",false,entity).unwrap();
            assert_eq!(script(e,v,source.as_bytes()),Err(expected),"{source}");
            let out=e.find_id("out").unwrap();
            assert_eq!(e.text(e.nodes[e.nodes[out as usize].first as usize].text),text,"{source}");
        });
    }
}


#[test]
fn set_arenas_operation_recursion_and_reset_limits_are_real() {
    with_engine(|e, v| {
        script(e, v, b"let set=new Set();").unwrap();
        for start in (0..js::PROPERTIES).step_by(64) {
            let source: std::string::String = (start..start + 64)
                .map(|i| std::format!("set.add({i});"))
                .collect();
            script(e, v, source.as_bytes()).unwrap();
        }
        script(e, v, b"if(set.size!==256){missing();}set.add(255);").unwrap();
        script(e,v,b"let visited=0;set.forEach(value=>{visited++;return ()=>value;});if(visited!==256){missing();}").unwrap();
        assert_eq!(script(e, v, b"set.add(256);"), Err(js::Error::Properties));
        script(
            e,
            v,
            b"if(set.size!==256 || set.has(256)){missing();}set.delete(0);set.add(256);",
        )
        .unwrap();
        script(e, v, b"set.clear();set.add(1);if(set.size!==1){missing();}").unwrap();
        v.reset();
        assert_eq!(script(e, v, b"set.has(1);"), Err(js::Error::Reference));
        script(e, v, b"let fresh=new Set();if(fresh.size!==0){missing();}").unwrap();
    });
    with_engine(|e, v| {
        assert_eq!(
            script(e, v, b"for(let i=0;i<65;i++){new Set();}"),
            Err(js::Error::Objects)
        );
    });
    with_engine(|e, v| {
        assert_eq!(
            script(
                e,
                v,
                b"let set=new Set([1]);set.forEach(value=>{set.delete(value);set.add(value);});"
            ),
            Err(js::Error::Operations)
        );
    });
    for source in [
        &b"let recurse=()=>new Set(recurse());recurse();"[..],
        &b"let set=new Set([1]);let recurse=()=>set.forEach(recurse);recurse();"[..],
    ] {
        with_engine(|e, v| assert_eq!(script(e, v, source), Err(js::Error::Recursion)));
    }
}


#[test]
fn url_constructor_matches_supported_standard_resolution_and_normalization() {
    for (input, base, expected) in [
        (
            "https://EXAMPLE.com:443/a/b/../c?x#top",
            None,
            "https://example.com/a/c?x#top",
        ),
        ("http://Example.com:80", None, "http://example.com/"),
        ("https://example.com:0/a", None, "https://example.com:0/a"),
        ("https://example.com:/a", None, "https://example.com/a"),
        (
            "https://example.com:08443/a",
            None,
            "https://example.com:8443/a",
        ),
        ("https://127.0.0.1/a", None, "https://127.0.0.1/a"),
        (
            "https://example.com/a//b/./c/..",
            None,
            "https://example.com/a//b/",
        ),
        (
            "https://example.com/%41?x=%2e#part",
            None,
            "https://example.com/%41?x=%2e#part",
        ),
        (
            "clip.mpg",
            Some("https://example.com/dir/page?old#before"),
            "https://example.com/dir/clip.mpg",
        ),
        (
            "../clip?frame=3#part",
            Some("https://example.com/a/b/page"),
            "https://example.com/a/clip?frame=3#part",
        ),
        (
            "/root",
            Some("https://example.com/a/page"),
            "https://example.com/root",
        ),
        (
            "//OTHER.com:443/x",
            Some("https://example.com/a"),
            "https://other.com/x",
        ),
        (
            "?next=a:b",
            Some("https://example.com/a/page?old#before"),
            "https://example.com/a/page?next=a:b",
        ),
        (
            "#next",
            Some("https://example.com/a/page?old#before"),
            "https://example.com/a/page?old#next",
        ),
        (
            "#",
            Some("https://example.com/a/page?old#before"),
            "https://example.com/a/page?old#",
        ),
        (
            "",
            Some("https://example.com/a/page?old#before"),
            "https://example.com/a/page?old",
        ),
        (
            "./",
            Some("https://example.com/a/page"),
            "https://example.com/a/",
        ),
        (
            "../..",
            Some("https://example.com/a/page"),
            "https://example.com/",
        ),
    ] {
        with_engine(|e, v| {
            e.parse(b"<p id='out'>Original</p>", false, entity).unwrap();
            let base = base.map_or(std::string::String::from("undefined"), |b| {
                std::format!("'{b}'")
            });
            let source = std::format!(
                "document.getElementById('out').textContent=new URL('{input}',{base}).href;"
            );
            script(e, v, source.as_bytes()).unwrap();
            let out = e.find_id("out").unwrap();
            assert_eq!(
                e.text(e.nodes[e.nodes[out as usize].first as usize].text),
                expected,
                "{input}"
            );
        });
    }
}


#[test]
fn url_constructor_uses_real_identity_scope_and_explicit_readonly_surface() {
    with_engine(|e, v| {
        script(e,v,br#"
            let base=new URL('https://example.com/dir/page');
            let first=new URL('../image',base);let second=new URL(first);
            if(first===second || first.href!==second.href || first.href!=='https://example.com/image'){missing();}
            first.extra=3;let copy={...first};if(copy.extra!==3 || copy.href!==undefined){missing();}
            let effects=0;new URL('https://example.com/',undefined,effects=effects+1);
            if(effects!==1){missing();}
            let make=(input='clip')=>new URL(input,base);if(make().href!=='https://example.com/dir/clip'){missing();}
            if(new URL(null,base).href!=='https://example.com/dir/null'){missing();}
        "#).unwrap();
        assert_eq!(
            script(e, v, b"first.href='https://other.com';"),
            Err(js::Error::Unsupported)
        );
        assert_eq!(
            script(e, v, b"first.pathname;"),
            Err(js::Error::Unsupported)
        );
        assert_eq!(
            script(e, v, b"URL('https://example.com');"),
            Err(js::Error::Type)
        );
        assert_eq!(
            script(
                e,
                v,
                b"base.toString=()=>{effects=99;return 'https://other.org';};new URL(base);"
            ),
            Err(js::Error::Unsupported)
        );
        script(e, v, b"if(effects!==1){missing();}").unwrap();
        assert_eq!(script(e,v,b"let URL=function(){return 1;};new URL('https://example.com/',undefined,effects=effects+1);"),Err(js::Error::Unsupported));
        script(e, v, b"if(effects!==2){missing();}").unwrap();
    });
    with_engine(|e, v| {
        assert_eq!(
            script(
                e,
                v,
                b"for(let i=0;i<65;i++){new URL('https://example.com');}"
            ),
            Err(js::Error::Objects)
        );
    });
    with_engine(|e, v| {
        assert_eq!(
            script(
                e,
                v,
                b"let recurse=()=>new URL(recurse(),'https://example.com');recurse();"
            ),
            Err(js::Error::Recursion)
        );
    });
    for length in [1023, 1024] {
        with_engine(|e, v| {
            let mut source = b"new URL('https://example.org#".to_vec();
            source.extend(vec![b'x'; length - b"https://example.org#".len()]);
            source.extend_from_slice(b"');");
            assert_eq!(
                script(e, v, &source),
                if length == 1023 {
                    Ok(())
                } else {
                    Err(js::Error::String)
                }
            );
        });
    }
}


#[test]
fn invalid_or_unsupported_url_inputs_never_become_success_values() {
    for (source, error) in [
        (b"new URL();".as_slice(), js::Error::Url),
        (b"new URL('relative');", js::Error::Url),
        (b"new URL('https://');", js::Error::Url),
        (b"new URL('https://example.com:65536');", js::Error::Url),
        (b"new URL('https://example.com:bad');", js::Error::Url),
        (b"new URL('https://example.com','bad');", js::Error::Url),
        (b"new URL('ftp://example.com');", js::Error::Unsupported),
        (
            b"new URL('https://user:pass@example.com');",
            js::Error::Unsupported,
        ),
        (b"new URL('https://[::1]/');", js::Error::Unsupported),
        (
            b"new URL('https://xn--bcher-kva.example/');",
            js::Error::Unsupported,
        ),
        (b"new URL('http://127.1/');", js::Error::Unsupported),
        (b"new URL('http://0177.0.0.1/');", js::Error::Unsupported),
        (b"new URL('http://0x7f000001/');", js::Error::Unsupported),
        (
            b"new URL('https://example.com/%2e%2e/a');",
            js::Error::Unsupported,
        ),
        (
            b"new URL('https://example.com/a b');",
            js::Error::Unsupported,
        ),
        (
            b"new URL({value:1},'https://example.com');",
            js::Error::Unsupported,
        ),
    ] {
        with_engine(|e, v| {
            let mut program = b"let before=1;".to_vec();
            program.extend_from_slice(source);
            assert_eq!(script(e, v, &program), Err(error), "{source:?}");
            script(e, v, b"if(before!==1){missing();}").unwrap();
        });
    }
    with_engine(|e, v| {
        assert_eq!(
            script(e, v, b"let before=1;new Thing();"),
            Err(js::Error::Unsupported)
        );
        assert_eq!(script(e, v, b"before;"), Err(js::Error::Reference));
    });
}


#[test]
fn module_window_location_is_actual_document_context_and_retires_on_reset() {
    with_engine(|e, v| {
        e.parse(b"<p id='out'>Original</p>", false, entity).unwrap();
        v.set_document_url(e, "https://example.org/a/page.html?x=1").unwrap();
        let root = v.prepare_module(
            e,
            "https://example.org/a/root.js",
            b"let source=new URL('../image.svg',window.location);document.getElementById('out').textContent=source.href;",
        ).unwrap();
        v.link_module_graph(e, root).unwrap();
        assert_eq!(v.evaluate_module(e, root), Ok(()));
        let out = e.find_id("out").unwrap();
        assert_eq!(
            e.text(e.nodes[e.nodes[out as usize].first as usize].text),
            "https://example.org/image.svg"
        );
        v.reset();
        assert_eq!(
            script(e, v, b"window.location;"),
            Err(js::Error::Unsupported)
        );
        assert_eq!(v.module_len(), 0);
        assert_eq!(v.evaluate_module(e, root), Err(js::Error::Modules));
    });
}


#[test]
fn nested_templates_preserve_braces_regex_and_arrow_default_scopes() {
    with_engine(|e, v| {
        script(
            e,
            v,
            br#"
            let name='x';
            let nested=`outer${`inner${({value:3}).value}`}end`;
            if(nested!=='outerinner3end'){missing();}
            let braces=(value=`${/[}]/.test('}')} ${'}'}`)=>value;
            if(braces()!=='true }' || (`group${name}`)!=='groupx'){missing();}
            let defaulted=(value=1,get=()=>`param${value}`)=>{var value=8;return get;};
            if(defaulted()()!=='param1'){missing();}
            let arrow=(fn=(x=>`${x}`))=>`${fn(3)}`;
            if(arrow()!=='3' || `${(()=>{return 4;})()}`!=='4'){missing();}
        "#,
        )
        .unwrap();
    });
}


#[test]
fn template_syntax_and_compile_limits_precede_script_effects() {
    for (source, error) in [
        (b"let value=`unterminated;".as_slice(), js::Error::Syntax),
        (b"let value=`\\", js::Error::Syntax),
        (b"let value=`${}`;", js::Error::Syntax),
        (b"let value=`${1;", js::Error::Syntax),
        (b"let value=`${1,2}`;", js::Error::Unsupported),
        (b"let value=tag`text`;", js::Error::Unsupported),
        (b"let value=((x)=>x)`text`;", js::Error::Unsupported),
        (b"let value=`\\x0`;", js::Error::Syntax),
        (b"let value=`\\u{}`;", js::Error::Syntax),
        (b"let value=`\\u{110000}`;", js::Error::Syntax),
        (b"let value=`\\01`;", js::Error::Syntax),
        (b"let value=`\\9`;", js::Error::Syntax),
        (b"let value=`\\u0080`;", js::Error::Unsupported),
        (b"let value=`\xc3\xa9`;", js::Error::Unsupported),
    ] {
        with_engine(|e, v| {
            let mut program = b"let prior=1;".to_vec();
            program.extend_from_slice(source);
            assert_eq!(script(e, v, &program), Err(error), "{source:?}");
            assert_eq!(script(e, v, b"prior;"), Err(js::Error::Reference));
        });
    }
    for count in [30, 31] {
        with_engine(|e, v| {
            let mut expression = std::string::String::from("1");
            for _ in 0..count {
                expression = std::format!("`${{{expression}}}`");
            }
            assert_eq!(
                script(e, v, expression.as_bytes()),
                if count == 30 {
                    Ok(())
                } else {
                    Err(js::Error::Recursion)
                }
            );
        });
    }
    for length in [1024, 1025] {
        with_engine(|e, v| {
            let mut program = b"let prior=1;let value=`".to_vec();
            program.extend(vec![b'x'; length]);
            program.extend_from_slice(b"`;");
            assert_eq!(
                script(e, v, &program),
                if length == 1024 {
                    Ok(())
                } else {
                    Err(js::Error::String)
                }
            );
        });
    }
    with_engine(|e, v| {
        let mut source = b"let prior=1;let value=`".to_vec();
        for _ in 0..700 {
            source.extend_from_slice(b"${1}");
        }
        source.extend_from_slice(b"`;");
        assert_eq!(script(e, v, &source), Err(js::Error::Ast));
        assert_eq!(script(e, v, b"prior;"), Err(js::Error::Reference));
    });
}


#[test]
fn template_runtime_errors_preserve_order_and_existing_budgets() {
    with_engine(|e, v| {
        assert_eq!(
            script(
                e,
                v,
                b"let count=0;let value=`${count=count+1}${{x:2}}${count=count+1}`;"
            ),
            Err(js::Error::Unsupported)
        );
        script(e, v, b"if(count!==1){missing();}").unwrap();
        assert_eq!(
            script(e, v, b"let tiny=0.0000001;`${tiny}`;"),
            Err(js::Error::Unsupported)
        );
        let mut source = b"let large='".to_vec();
        source.extend(vec![b'x'; 1024]);
        source.extend_from_slice(b"';`${large}${count=count+1}`;");
        assert_eq!(script(e, v, &source), Err(js::Error::String));
        script(e, v, b"if(count!==2){missing();}").unwrap();
        assert_eq!(
            script(e, v, b"let recursive=()=>`${recursive()}`;recursive();"),
            Err(js::Error::Recursion)
        );
        script(e, v, b"let pure=x=>`${x}`;for(let i=0;i<400;i++){pure(i);}").unwrap();
        assert_eq!(
            script(e, v, b"while(true){`${1}`;}"),
            Err(js::Error::Operations)
        );
        let mut raw = b"let earlier=1;let raw=`".to_vec();
        for _ in 0..11000 {
            raw.extend_from_slice(b"\\\n");
        }
        raw.extend_from_slice(b"`;");
        assert_eq!(script(e, v, &raw), Err(js::Error::Operations));
        script(e, v, b"if(earlier!==1){missing();}").unwrap();
    });
}


#[test]
fn arrows_reuse_default_parameter_tdz_and_distinct_body_environments() {
    with_engine(|e, v| {
        script(
            e,
            v,
            br#"
            let count=0;let choose=(a=(count=count+1),b=a)=>({a,b});
            let first=choose();let second=choose(null);
            if(count!==1 || first.a!==1 || first.b!==1 || second.b!==null){missing();}
            let separated=(a=1,get=()=>a)=>{var a=9;return get;};
            if(separated()()!==1){missing();}
            let simple=a=>{var a=8;return ()=>a;};if(simple(1)()!==8){missing();}
            let fresh=(value={items:[1]},)=>value;let left=fresh();let right=fresh();
            if(left===right || left.items===right.items){missing();}
            let late=9;let read=(a=late,late=2)=>a;
        "#,
        )
        .unwrap();
        assert_eq!(
            script(e, v, b"read(undefined,4);"),
            Err(js::Error::Reference)
        );
        script(e, v, b"if(read(3)!==3){missing();}").unwrap();
    });
}


#[test]
fn arrow_headers_distinguish_grouping_division_and_regex_without_parse_effects() {
    with_engine(|e, v| {
        script(
            e,
            v,
            br#"
            let value=1;
            if((value+2)!==3 || (value=2)!==2 || (12/(2+1))!==4){missing();}
            let pattern=(re=/[(]/)=>re.test('(');
            if(!pattern() || ((x)=>x)(3)!==3 || ((x=2)=>x)()!==2){missing();}
            let defaultArrow=(fn=(x=>x+1))=>fn(3);if(defaultArrow()!==4){missing();}
            let comment=(x /* no line break */)=>x;if(comment(2)!==2){missing();}
        "#,
        )
        .unwrap();
    });
    for (source, error) in [
        (b"let bad=(a,a)=>a;".as_slice(), js::Error::Syntax),
        (b"let bad=(a=)=>a;", js::Error::Syntax),
        (b"let bad=(a)=>;", js::Error::Syntax),
        (b"let bad=a=>return;", js::Error::Syntax),
        (b"let bad=a\n=>a;", js::Error::Syntax),
        (b"let bad=a/*\xe2\x80\xa8*/=>a;", js::Error::Syntax),
        (b"let bad=(a)\n=>a;", js::Error::Syntax),
        (b"let bad=1+a=>a;", js::Error::Syntax),
        (b"let bad=(a)=>{let a=1;};", js::Error::Syntax),
        (b"let bad=(...rest)=>rest;", js::Error::Unsupported),
        (b"let bad=({a})=>a;", js::Error::Unsupported),
        (b"let bad=([a])=>a;", js::Error::Unsupported),
        (b"let bad=async a=>a;", js::Error::Unsupported),
        (b"let bad=async(a)=>a;", js::Error::Unsupported),
        (b"let bad=()=>this;", js::Error::Unsupported),
        (b"let bad=()=>super.value;", js::Error::Unsupported),
        (b"let bad=()=>new C();", js::Error::Unsupported),
    ] {
        with_engine(|e, v| {
            let mut program = b"let prior=1;".to_vec();
            program.extend_from_slice(source);
            assert_eq!(script(e, v, &program), Err(error), "{source:?}");
            assert_eq!(script(e, v, b"prior;"), Err(js::Error::Reference));
        });
    }
}


#[test]
fn recursive_arrows_preserve_depth_and_operation_limits_and_scope_reclamation() {
    with_engine(|e, v| {
        assert_eq!(
            script(e, v, b"let recursive=()=>recursive();recursive();"),
            Err(js::Error::Recursion)
        );
        assert_eq!(
            script(e, v, b"let prior=1;let spin=()=>{while(true){}};spin();"),
            Err(js::Error::Operations)
        );
        script(
            e,
            v,
            b"if(prior!==1){missing();}let simple=x=>x;for(let i=0;i<400;i++){simple(i);}",
        )
        .unwrap();
    });
}


#[test]
fn regex_literals_have_real_boolean_ascii_matching_and_distinct_identity() {
    with_engine(|e, v| {
        script(
            e,
            v,
            br#"
            let route=/www\.example\.com\/(\w\w(_\w\w)?\/)?tools(\/.*)?/;
            if(!route.test('https://www.example.com/en_us/tools/guide') ||
               route.test('www.example.com/en/products') ||
               !route.test('www.example.com/tools')){missing();}
            if(12/3/2!==2 || 12 / /* comment */ 3!==4){missing();}
            if(!/=/.test('=') || !/[/]/.test('/') || !/a\/b/.test('a/b')){missing();}
            if(!/^[a-z]+$/i.test('AbC') || /a$/.test('a\n') ||
               !/[A-z]/i.test('[') || !/[^]/.test('\n') || /[]/.test('a')){missing();}
            if(!/\bword\b/.test('word!') || /\bword\b/.test('sword') ||
               !/\Bword/.test('sword') || !/\x41\u0042/.test('AB')){missing();}
            if(!/(?:a?)*/.test('') || !/undefined/.test() || !/x/.test('x',3)){missing();}
            if(!/^true$/.test(true) || !/^1\.5$/.test(1.5) || !/^null$/.test(null)){missing();}
            let first=/a/i;let second=/a/i;let alias=first;
            if(first===second || alias!==first || first.source!=='a' ||
               first.flags!=='i' || !first.ignoreCase || first.global || first.sticky){missing();}
            let own={...first};if(own.test!==undefined){missing();}
        "#,
        )
        .unwrap();
        assert_eq!(
            script(e, v, b"first.lastIndex;"),
            Err(js::Error::Unsupported)
        );
        assert_eq!(
            script(e, v, b"first.lastIndex=2;"),
            Err(js::Error::Unsupported)
        );
    });
}


#[test]
fn regex_subset_errors_precede_effects_and_enforce_compilation_budgets() {
    for (pattern, expected) in [
        (r"/[a-/", js::Error::Syntax),
        (r"/(a/", js::Error::Syntax),
        (r"/[z-a]/", js::Error::Syntax),
        (r"/a/ii", js::Error::Syntax),
        (r"/a/g", js::Error::Unsupported),
        (r"/a/u", js::Error::Unsupported),
        (r"/a(?=b)/", js::Error::Unsupported),
        (r"/(a)\1/", js::Error::Unsupported),
        (r"/a{2}/", js::Error::Unsupported),
        (r"/a*?/", js::Error::Unsupported),
    ] {
        with_engine(|e, v| {
            let source = std::format!("let prior=1;let bad={pattern};");
            assert_eq!(script(e, v, source.as_bytes()), Err(expected), "{pattern}");
            assert_eq!(script(e, v, b"prior;"), Err(js::Error::Reference));
        });
    }

    with_engine(|e, v| {
        let source = std::format!("let prior=1;let bad=/{}/;", "a".repeat(129));
        assert_eq!(script(e, v, source.as_bytes()), Err(js::Error::RegExp));
        assert_eq!(script(e, v, b"prior;"), Err(js::Error::Reference));
    });
    with_engine(|e, v| {
        let source = std::format!("let prior=1;let bad=/[{}]/;", "a".repeat(257));
        assert_eq!(script(e, v, source.as_bytes()), Err(js::Error::RegExp));
        assert_eq!(script(e, v, b"prior;"), Err(js::Error::Reference));
    });
    with_engine(|e, v| {
        let source = std::format!(
            "let prior=1;let bad=/{}a{}/;",
            "(".repeat(17),
            ")".repeat(17)
        );
        assert_eq!(script(e, v, source.as_bytes()), Err(js::Error::RegExp));
        assert_eq!(script(e, v, b"prior;"), Err(js::Error::Reference));
    });
}


#[test]
fn regex_boolean_corpus_matches_independent_javascript_results() {
    let inputs = [
        "", "a", "aa", "ab", "ba", "abc", "A", "b", "c", "[", "_", "sword",
    ];
    for (pattern, flags, expected) in [
        (r"^(a|ab)*$", "", 15u16),
        (r"a?b+", "", 184),
        (r"[^a-c]+", "", 3648),
        (r"[A-z]", "i", 4094),
        (r"(?:^a)?b$", "", 136),
        (r"(^a)*", "", 4095),
        (r"\b(a|b)\b", "", 130),
        (r"\B(a|b)", "", 60),
        (r"a.*b", "", 40),
        (r"(?:a?|b)*c", "", 288),
    ] {
        with_engine(|e, v| {
            script(
                e,
                v,
                std::format!("let pattern=/{pattern}/{flags};").as_bytes(),
            )
            .unwrap();
            for (index, input) in inputs.iter().enumerate() {
                let result = expected & (1 << index) != 0;
                let source = std::format!("if(pattern.test('{input}')!=={result}){{missing();}}");
                assert_eq!(
                    script(e, v, source.as_bytes()),
                    Ok(()),
                    "{pattern}/{flags} on {input:?}"
                );
            }
        });
    }
}


#[test]
fn regex_nullable_cycles_and_adversarial_inputs_are_bounded_without_backtracking() {
    with_engine(|e, v| {
        let source = std::format!(
            "let result=/(a+)+b/.test('{}');if(result){{missing();}}",
            "a".repeat(400)
        );
        script(e, v, source.as_bytes()).unwrap();
        let source = std::format!(
            "let prior=1;let result=/(a|aa|aaa|aaaa|aaaaa|aaaaaa)+b/.test('{}');",
            "a".repeat(900)
        );
        assert_eq!(script(e, v, source.as_bytes()), Err(js::Error::Operations));
        script(e, v, b"if(prior!==1){missing();}").unwrap();
        v.reset();
        script(e, v, b"if(!/((a?)*)*/.test('')){missing();}").unwrap();
        let document = std::format!(
            "<script id='raw' type='application/json'>{}</script>",
            "a".repeat(1025)
        );
        e.parse(document.as_bytes(), false, entity).unwrap();
        v.reset();
        assert_eq!(
            script(
                e,
                v,
                b"let prior=1;/a/.test(document.getElementById('raw').textContent);"
            ),
            Err(js::Error::RegExp)
        );
        script(e, v, b"if(prior!==1){missing();}").unwrap();
        v.reset();
        assert_eq!(
            script(e, v, b"for(let i=0;i<65;i++){/a/;}"),
            Err(js::Error::Objects)
        );
        v.reset();
        script(e, v, b"if(!/a/.test('a')){missing();}").unwrap();
    });
}


#[test]
fn shorthand_reports_unbound_names_and_rejects_methods_or_pattern_defaults() {
    with_engine(|e, v| {
        assert_eq!(
            script(e, v, b"let prior=1;let copied={missing};"),
            Err(js::Error::Reference)
        );
        script(e, v, b"if(prior!==1){missing();}").unwrap();
    });
    for (source, expected) in [
        (
            b"let prior=1;let bad={method(){}};".as_slice(),
            js::Error::Unsupported,
        ),
        (b"let prior=1;let bad={x=1};", js::Error::Unsupported),
        (b"let prior=1;let bad={[x]:1};", js::Error::Unsupported),
        (
            b"let prior=1;let bad={get x(){return 1;}};",
            js::Error::Unsupported,
        ),
        (b"let prior=1;let bad={'x'};", js::Error::Syntax),
        (b"let prior=1;let bad={true};", js::Error::Syntax),
        (b"let prior=1;let bad={x y};", js::Error::Syntax),
    ] {
        with_engine(|e, v| {
            assert_eq!(script(e, v, source), Err(expected));
            assert_eq!(script(e, v, b"prior;"), Err(js::Error::Reference));
        });
    }
}


#[test]
fn spread_errors_do_not_invent_host_or_utf16_properties() {
    with_engine(|e, v| {
        e.parse(
            "<script id='raw' type='application/json'>{\"a\":\"\u{e9}\"}</script><script>\
            let bad={...document.getElementById('raw').textContent};</script>"
                .as_bytes(),
            false,
            entity,
        )
        .unwrap();
        let source = e.nodes[..e.count]
            .iter()
            .find(|node| e.text(node.tag) == "script" && node.script.kind == js::ScriptKind::Classic)
            .unwrap()
            .text;
        assert_eq!(v.run(e, source), Err(js::Error::Unsupported));
    });
    with_engine(|e, v| {
        e.parse(
            "<p id='out'>Original</p><script>let bad={...'\u{e9}'};</script>".as_bytes(),
            false,
            entity,
        )
        .unwrap();
        let source = e.nodes[..e.count]
            .iter()
            .find(|node| e.text(node.tag) == "script")
            .unwrap()
            .text;
        assert_eq!(v.run(e, source), Err(js::Error::Unsupported));
        let out = e.find_id("out").unwrap();
        assert_eq!(
            e.text(e.nodes[e.nodes[out as usize].first as usize].text),
            "Original"
        );
    });
    for source in [
        "let bad={...document};",
        "let bad={...'\u{e9}'};",
        "let bad={...function(){}};",
        "let bad={'__proto__':{}};",
    ] {
        with_engine(|e, v| {
            script(e, v, b"let prior=1;").unwrap();
            assert_eq!(
                script(e, v, source.as_bytes()),
                Err(js::Error::Unsupported),
                "{source}"
            );
            script(e, v, b"if(prior!==1){missing();}").unwrap();
        });
    }
    for (source, expected) in [
        (b"let prior=1;let bad={...};".as_slice(), js::Error::Syntax),
        (b"let prior=1;let bad=[...[]];", js::Error::Unsupported),
        (b"let prior=1;let \xc3\xa9=1;", js::Error::Unsupported),
    ] {
        with_engine(|e, v| {
            assert_eq!(script(e, v, source), Err(expected));
            assert_eq!(script(e, v, b"prior;"), Err(js::Error::Reference));
        });
    }
}


#[test]
fn spread_consumes_shared_property_and_operation_budgets_and_resets() {
    with_engine(|e, v| {
        assert_eq!(
            script(
                e,
                v,
                br#"
            let source={};let i=0;while(i<128){source[i]=i;i++;}
            let copied={...source,overflow:1};
        "#
            ),
            Err(js::Error::Properties)
        );
        v.reset();
        script(
            e,
            v,
            b"let good={...{value:1}};if(good.value!==1){missing();}",
        )
        .unwrap();
        v.reset();
        assert_eq!(
            script(
                e,
                v,
                br#"
            let source={};let i=70;while(i>0){source[i]=i;i--;}
            let copied={...source,...source,...source,...source,
                        ...source,...source,...source,...source};
        "#
            ),
            Err(js::Error::Operations)
        );
        v.reset();
        script(
            e,
            v,
            b"let good={...{value:2}};if(good.value!==2){missing();}",
        )
        .unwrap();
    });
}


#[test]
fn module_parse_location_tracks_the_next_error_after_supported_object_entries() {
    with_engine(|e, v| {
        e.parse(
            b"<p id='out'>Original</p><script type='module' src='./root.js'></script>",
            false,
            entity,
        )
        .unwrap();
        let source =
            "/*\u{e9}*/export const base={x:1};export const copy={...base,x:2,...null,name,method(){}};"
                .as_bytes();
        let stored = e.store_script(source).unwrap();
        let diagnostic = v.check_module_source(e, stored).unwrap_err();
        assert_eq!(diagnostic.error, js::Error::Unsupported);
        let expected = source
            .windows(7)
            .position(|bytes| bytes == b"method(")
            .unwrap()
            + 6;
        assert_eq!(diagnostic.offset as usize, expected);
        assert_eq!(
            v.prepare_module(e, "https://example.org/root.js", source),
            Err(Error::JavaScript(js::Error::Unsupported)),
        );
        assert_eq!(v.module_len(), 0);
        let out = e.find_id("out").unwrap();
        assert_eq!(
            e.text(e.nodes[e.nodes[out as usize].first as usize].text),
            "Original"
        );
        v.reset();
        assert_eq!(
            v.prepare_module(e, "https://example.org/root.js", b"let invalid='\xff';"),
            Err(Error::Encoding),
        );
        assert_eq!(v.module_len(), 0);
    });
}

#[test]
fn advanced_intrinsics_preserve_dom_handles_and_external_task_checkpoints() {
    with_engine(|e, v| {
        e.parse(b"<button id='go'>Go</button><p id='out'>Original</p>", false, entity).unwrap();
        v.set_document_url(e, "https://example.org/a/page.html").unwrap();
        v.run_external_classic(e, br#"
            let order='s';
            const button=document.getElementById('go');
            document.querySelectorAll('button').forEach(node=>{
                node.classList.add('ready');
                order+='n';
            });
            const source=new URL('../video.mp4',window.location);
            const values=new Set([1,1,2]);
            if(values.size!==2||source.href!=='https://example.org/video.mp4'){missing();}
            if(!/a+/.test('baa')||button.getAttribute('class')!=='ready'){missing();}
            Promise.resolve(3).then(value=>{order+='p';button.classList.toggle('ready',false);});
            button.addEventListener('click',event=>{
                event.preventDefault();
                order+='c';
                Promise.resolve(event.target.id).then(id=>{
                    order+='j';
                    document.getElementById('out').textContent=id;
                });
            });
        "#).unwrap();
        script(e, v, b"if(order!=='snp'||document.getElementById('go').classList.contains('ready')){missing();}").unwrap();
        let button = e.find_id("go").unwrap();
        assert_eq!(v.callback_event(e, NONE, button), Ok(true));
        script(e, v, b"if(order!=='snpcj'||document.getElementById('out').textContent!=='go'){missing();}").unwrap();
        script(e, v, br#"
            let rejected='';
            Promise.resolve(document.querySelectorAll('button')).catch(error=>rejected+=error.name);
            Promise.resolve(button.classList).catch(error=>rejected+=error.name);
        "#).unwrap();
        script(e, v, b"if(rejected!=='UnsupportedErrorUnsupportedError'){missing();}").unwrap();
        v.reset();
        assert_eq!(script(e, v, b"order;"), Err(js::Error::Reference));
        assert_eq!(script(e, v, b"window.location;"), Err(js::Error::Unsupported));
        assert!(!v.ready_turn());
    });
}

#[test]
fn advanced_module_bindings_async_exports_and_graph_checkpoint_use_current_api() {
    with_engine(|e, v| {
        e.parse(b"<p id='out'>Original</p>", false, entity).unwrap();
        let dependency = v.prepare_module(
            e, "https://example.org/value.js",
            b"export const [first,second=4]=[2];export async function sum(value){return await Promise.resolve(value+first+second);}",
        ).unwrap();
        let root = v.prepare_module(
            e, "https://example.org/main.js",
            b"import {sum} from './value.js';sum(3).then(value=>{document.getElementById('out').textContent='Result '+value;});",
        ).unwrap();
        let (import, _) = v.next_module_import(root, NONE).unwrap();
        v.resolve_module_import(import, dependency).unwrap();
        v.link_module_graph(e, root).unwrap();
        v.evaluate_module(e, root).unwrap();
        let out = e.find_id("out").unwrap();
        assert_eq!(e.text(e.nodes[e.nodes[out as usize].first as usize].text), "Result 9");
        assert!(!v.ready_turn());
    });
}

#[test]
fn advanced_module_headers_keep_strict_bindings_and_link_failures_before_effects() {
    for source in [
        b"document.body.textContent='bad';const [eval]=[1];".as_slice(),
        b"document.body.textContent='bad';async function arguments(){}",
        b"document.body.textContent='bad';const f=(eval=1)=>eval;",
        b"document.body.textContent='bad';const f=eval=>eval;",
    ] {
        with_engine(|e, v| {
            e.parse(b"<p id='out'>Original</p>", false, entity).unwrap();
            assert_eq!(
                v.prepare_module(e, "https://example.org/bad.js", source),
                Err(Error::JavaScript(js::Error::Syntax)),
            );
            assert!(e.find_id("out").is_some());
        });
    }
    with_engine(|e, v| {
        e.parse(b"<p id='out'>Original</p>", false, entity).unwrap();
        let root = v.prepare_module(
            e, "https://example.org/bad.js",
            b"document.body.textContent='bad';const [first]=[1];const [first]=[2];",
        ).unwrap();
        assert_eq!(v.link_module_graph(e, root), Err(js::Error::Syntax));
        assert!(e.find_id("out").is_some());
    });
}
