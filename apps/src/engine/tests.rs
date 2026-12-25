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
    let mut objects = vec![js::Object::EMPTY; js::OBJECTS];
    let mut properties = vec![js::Property::EMPTY; js::PROPERTIES];
    let mut timers = vec![js::Timer::EMPTY; js::TIMERS];
    let mut listeners = vec![js::Listener::EMPTY; js::LISTENERS];
    let mut events = vec![(NONE, Span::default()); js::EVENTS];
    let mut actions = vec![media::MediaAction::EMPTY; media::ACTIONS];
    f(
        &mut Engine::new(&mut nodes, &mut rules, &mut paints, &mut strings),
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
        e.layout(400, Metrics { advance, height }).unwrap();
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
        e.layout(400, Metrics { advance, height }).unwrap();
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
