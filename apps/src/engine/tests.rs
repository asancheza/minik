extern crate std;
use super::*;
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
fn with_engine(f: impl FnOnce(&mut Engine<'_>, &mut js::Vm<'_>)) {
    let mut nodes = vec![Node::EMPTY; NODES];
    let mut rules = vec![Rule::EMPTY; RULES];
    let mut paints = vec![Paint::EMPTY; PAINTS];
    let mut strings = vec![0; STRINGS];
    let mut ast = vec![js::Ast::EMPTY; js::ASTS];
    let mut bindings = vec![js::Binding::EMPTY; js::BINDINGS];
    f(
        &mut Engine::new(&mut nodes, &mut rules, &mut paints, &mut strings),
        &mut js::Vm::new(&mut ast, &mut bindings),
    );
}
fn script(e: &mut Engine<'_>, v: &mut js::Vm<'_>, s: &[u8]) -> Result<(), js::Error> {
    let source = e.store(s).unwrap();
    v.run(e, source)
}
#[test]
fn nested_dom_cascade_individual_specificity_and_geometry() {
    with_engine(|e, _| {
        e.parse(br##"<style>div{background:#eee;padding:4px;color:blue}.card p{color:red;margin:3px}#title{color:#123456}p{padding:2px} #title{font-size:21px}</style><div class="card"><p id="title" style="color:green">Hello &amp; nested <span>world</span></p><p>Second</p></div>"##,false,entity).unwrap();
        e.layout(300, Metrics { advance, height }).unwrap();
        let title = e.find_id("title").unwrap();
        assert_eq!(e.nodes[title as usize].style.color, 0x008000);
        assert_eq!(e.nodes[title as usize].style.padding, [2; 4]);
        assert_eq!(e.nodes[title as usize].style.font, 21);
        let words: Vec<_> = e.paints[..e.paint_count]
            .iter()
            .filter(|p| p.font > 0)
            .map(|p| (e.text(p.text), p.rect, p.color))
            .collect();
        assert_eq!(words[0].0, "Hello");
        assert_eq!(words[1].0, "&");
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
        e.layout(300, Metrics { advance, height }).unwrap();
        assert!(e.paints[..e.paint_count]
            .iter()
            .any(|p| e.text(p.text) == "10"));
        let go = e.find_id("go").unwrap();
        v.callback(e, e.nodes[go as usize].callback, go).unwrap();
        e.layout(300, Metrics { advance, height }).unwrap();
        assert!(e.paints[..e.paint_count]
            .iter()
            .any(|p| e.text(p.text) == "11"));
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
        e.layout(300, Metrics { advance, height }).unwrap();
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
        e.layout(200, Metrics { advance, height }).unwrap();
        assert!(e.paints[..e.paint_count]
            .iter()
            .any(|p| e.text(p.text) == "6"));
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
