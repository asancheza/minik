#![no_std]
#![no_main]
extern crate alloc;
use alloc::sync::Arc;
use core::fmt::Write;
use minik_gui::{client::Client,Box2,Canvas,Event,GuardEvent,Op,View};
use minik_preview::{Error,Preview,RasterCache,RasterKey,Viewport,ViewLayout};
use minik_user::{self as os,buffer::Buffer};
os::entry!(main);

const FONT: &[u8] = include_bytes!("../assets/latin.ttf");
struct State {
    path: [u8;128],
    length: usize,
    editing: bool,
    document: Option<Preview>,
    page: u32,
    zoom: f32,
    fit: bool,
    x: f32,
    y: f32,
    buttons: u8,
    page_width: u32,
    page_height: u32,
    view_width: u32,
    view_height: u32,
    message: Buffer<96>,
    raster: RasterCache,
}
impl State {
    fn new(path: &str) -> Self {
        let mut state = Self { path:[0;128],length:0,editing:true,document:None,
            page:0,zoom:1.0,fit:true,x:0.0,y:0.0,buttons:0,
            page_width:0,page_height:0,view_width:256,view_height:256,message:Buffer::default(),
            raster:RasterCache::default() };
        if path.len() < 128 && path.is_ascii() {
            state.path[..path.len()].copy_from_slice(path.as_bytes());
            state.length=path.len();
        }
        state
    }
    fn path(&self)->&str { core::str::from_utf8(&self.path[..self.length]).expect("ASCII path") }
    fn open(&mut self) {
        self.raster.invalidate();
        self.message.clear();
        let result = load(self.path()).and_then(|bytes| Preview::open(bytes,Arc::from(FONT)).map_err(LoadError::Pdf));
        match result {
            Ok(document) => {
                self.document=Some(document);self.page=0;self.fit=true;
                self.x=0.0;self.y=0.0;self.editing=false;
            }
            Err(error) => {
                os::eprintln!("preview: open {}: {}",self.path(),error);
                let _=write!(self.message,"{}",error);
                self.document=None;
            }
        }
    }
    fn action(&mut self,action:u8) {
        match action {
            0 => { self.editing=true;self.message.clear(); }
            1 => { self.page=self.page.saturating_sub(1);self.x=0.0;self.y=0.0; }
            2 => {
                if let Some(document)=&self.document {
                    self.page=(self.page+1).min(document.pages()-1);
                }
                self.x=0.0;self.y=0.0;
            }
            3 => { self.fit=false;self.zoom=(self.zoom/1.25).max(0.05); }
            4 => { self.fit=false;self.zoom=(self.zoom*1.25).min(4.0); }
            5 => { self.fit=true;self.x=0.0;self.y=0.0; }
            _ => ()
        }
        if action!=0 { self.raster.invalidate();self.message.clear(); }
    }
    fn event(&mut self,event:Event) {
        match event {
            Event::Pointer{x,y,buttons} => {
                if buttons&1!=0 && self.buttons&1==0 {
                    if (8..32).contains(&y) {
                        let action=match x { 8..=55=>Some(0),64..=107=>Some(1),
                            112..=155=>Some(2),160..=183=>Some(3),188..=211=>Some(4),
                            216..=255=>Some(5),_=>None };
                        if let Some(action)=action { self.action(action); }
                    } else if (40..64).contains(&y) { self.editing=true; }
                }
                self.buttons=buttons;
            }
            Event::Key{scan,bytes,length} => {
                let key=scan&255;
                if key&128!=0 { return; }
                if self.editing {
                    for byte in &bytes[..usize::from(length)] {
                        match *byte {
                            b'\r'|b'\n'=>self.open(),
                            8|127=>self.length=self.length.saturating_sub(1),
                            0x20..=0x7e if self.length<127=>{
                                self.path[self.length]=*byte;self.length+=1;
                            }
                            _=>()
                        }
                    }
                    return;
                }
                match key {
                    0x49 => self.action(1),
                    0x51 => self.action(2),
                    0x48 => self.y=(self.y-32.0).max(0.0),
                    0x50 => self.y=(self.y+32.0).min(
                        (self.page_height as f32*self.zoom-self.view_height as f32).max(0.0)),
                    0x4b => self.x=(self.x-32.0).max(0.0),
                    0x4d => self.x=(self.x+32.0).min(
                        (self.page_width as f32*self.zoom-self.view_width as f32).max(0.0)),
                    _=>match bytes.first().copied().filter(|_|length!=0) {
                        Some(b'+')|Some(b'=')=>self.action(4),
                        Some(b'-')=>self.action(3),
                        Some(b'f')=>self.action(5),
                        Some(b'o')=>self.action(0),
                        Some(b'n')=>self.action(2),
                        Some(b'p')=>self.action(1),
                        _=>()
                    }
                }
            }
            _=>()
        }
    }
}
enum LoadError { Io(i64), Path, Budget, Pdf(Error) }
impl core::fmt::Display for LoadError {
    fn fmt(&self,f:&mut core::fmt::Formatter<'_>)->core::fmt::Result {
        match self {
            Self::Io(error)=>write!(f,"File: {} ({})",os::error_message(*error),error),
            Self::Path=>f.write_str("Use an absolute ASCII file path, max 127 bytes"),
            Self::Budget=>f.write_str("PDF exceeds 256 KiB file budget"),
            Self::Pdf(error)=>error.fmt(f),
        }
    }
}
fn load(path:&str)->Result<Arc<[u8]>,LoadError> {
    if !path.starts_with('/') || path.len()>127 || path.bytes().any(|b|!matches!(b,0x21..=0x7e)) {
        return Err(LoadError::Path);
    }
    let file=os::text::Input::open(Some(path)).map_err(LoadError::Io)?;
    let mut bytes=alloc::vec::Vec::new();
    let mut chunk=[0;4096];
    loop {
        let count=file.read(&mut chunk).map_err(LoadError::Io)?;
        if count==0 { break; }
        if bytes.len()+count>minik_preview::FILE_BYTES { return Err(LoadError::Budget); }
        bytes.try_reserve(count).map_err(|_|LoadError::Budget)?;
        bytes.extend_from_slice(&chunk[..count]);
    }
    Ok(Arc::from(bytes))
}
fn render(
    state:&mut State,client:&mut Client,view:View,
    frame:&mut[u8],rows:&mut[u8],packet:&mut[u8],
)->os::Result<()> {
    if view.width<272||view.height<160 {
        return client.error("Preview needs a window at least 272x160");
    }
    let layout=ViewLayout::new(u32::from(view.width-16),u32::from(view.height-88))
        .map_err(|_|os::INVALID)?;
    let width=layout.raster_width;
    let height=layout.raster_height;
    state.view_width=layout.width;state.view_height=layout.height;
    state.zoom=state.zoom.clamp(0.05*layout.scale,4.0);
    let mut status=Buffer::<96>::default();
    let key=RasterKey::new(state.page,layout,layout.viewport(state.zoom,state.x,state.y),state.fit);
    if state.raster.begin(key) {
        let mut surface=false;
        if let Some(document)=&state.document {
            let mut viewport=layout.viewport(state.zoom,state.x,state.y);
            if state.fit {
                // Obtain actual page dimensions, never infer them from fixture data.
                match document.render(state.page,viewport) {
                    Ok(raster)=> {
                        state.zoom=layout.fit_width(raster.page_width).map_err(|_|os::INVALID)?;
                        viewport=layout.viewport(state.zoom,state.x,state.y);
                    }
                    Err(error)=>{
                        os::eprintln!("preview: page {}: {}",state.page+1,error);
                        state.message.clear();let _=write!(state.message,"{}",error);
                    }
                }
            }
            if state.message.bytes().is_empty() {
                match document.render(state.page,viewport) {
                    Ok(raster)=> {
                        state.page_width=raster.page_width;state.page_height=raster.page_height;
                        client.surface_begin(width as u16,height as u16)?;
                        let stride=width as usize*4;
                        let chunk_rows=2048/width as usize;
                        let mut y=0usize;
                        while y<height as usize {
                            let count=chunk_rows.min(height as usize-y);
                            let data=&raster.rgba.data()[y*stride..(y+count)*stride];
                            for (index,pixel) in data.chunks_exact(4).enumerate() {
                                let rgb=((u16::from(pixel[0])>>3)<<11)
                                    |((u16::from(pixel[1])>>2)<<5)|(u16::from(pixel[2])>>3);
                                rows[index*2..index*2+2].copy_from_slice(&rgb.to_le_bytes());
                            }
                            client.surface_rows(y as u16,width as u16,count as u16,
                                &rows[..count*width as usize*2],packet)?;
                            y+=count;
                        }
                        surface=true;
                    }
                    Err(error)=>{
                        os::eprintln!("preview: page {}: {}",state.page+1,error);
                        state.message.clear();let _=write!(state.message,"{}",error);
                    }
                }
            }
        }
        let key=RasterKey::new(state.page,layout,layout.viewport(state.zoom,state.x,state.y),state.fit);
        state.raster.complete(key,surface);
    }
    let surface=state.raster.visible();
    if surface {
        if let Some(document)=&state.document {
            let _=write!(status,"Page {}/{} {}% | {}px nearest | arrows scroll",
                state.page+1,document.pages(),(state.zoom*100.0) as u32,width);
        }
    }
    let mut canvas=Canvas::new(frame,view,if view.light{0xe6e8ec}else{0x20242c}).map_err(|_|os::INVALID)?;
    for (x,w,text,action) in [(8,48,"Open",0),(64,44,"Prev",1),(112,44,"Next",2),
        (160,24,"-",3),(188,24,"+",4),(216,40,"Width",5)] {
        let color=if action==0&&state.editing{0x377acd}else{0x536273};
        canvas.push(Op::Rounded(Box2{x,y:8,w,h:24},color,5)).map_err(|_|os::INVALID)?;
        canvas.push(Op::Text{x:x+4,y:12,color:0xffffff,size:12,text}).map_err(|_|os::INVALID)?;
    }
    let path=state.path();
    let limit=usize::from(view.width-16)/8;
    let path=&path[path.len().saturating_sub(limit.min(96))..];
    canvas.push(Op::Text{x:8,y:40,color:if state.editing{0x2469bc}else{0x777777},
        size:12,text:if path.is_empty(){"Type /data/file.pdf then Enter"}else{path}})
        .map_err(|_|os::INVALID)?;
    let label=if state.message.bytes().is_empty() {
        if status.bytes().is_empty() {"Enter path to open a real PDF"} else {status.text()}
    } else {state.message.text()};
    let limit=usize::from(view.width-16)/5;
    canvas.push(Op::Text{x:8,y:60,color:if state.message.bytes().is_empty(){0x777777}else{0xc02929},
        size:8,text:&label[..label.len().min(limit.min(96))]}).map_err(|_|os::INVALID)?;
    if surface {
        canvas.push(Op::ScaledSurface {
            destination:Box2{x:8,y:80,w:layout.width as u16,h:layout.height as u16},
            width:width as u16,height:height as u16,
        }).map_err(|_|os::INVALID)?;
    }
    client.frame(canvas.finish(),view)
}
fn io_buffer(size:usize)->os::Result<alloc::vec::Vec<u8>> {
    minik_preview::zeroed(size).map_err(|error|{
        os::eprintln!("preview: I/O buffer: {}",error);
        os::INVALID
    })
}
fn negotiation_frame(client:&mut Client,view:View,frame:&mut[u8])->os::Result<()> {
    let mut canvas=Canvas::new(frame,view,0x20242c).map_err(|_|os::INVALID)?;
    canvas.push(Op::Text{x:8,y:12,color:0xffffff,size:12,text:"Negotiating width mode"})
        .map_err(|_|os::INVALID)?;
    client.frame(canvas.finish(),view)
}
fn run()->os::Result<()> {
    let mut args=[0;os::MAX_ARGS];
    let args=os::args(&mut args)?;
    if args.split_whitespace().any(|a|a=="--desktop-profile") {
        minik_preview::memory::desktop_profile()?;
    }
    let path=minik_preview::path_argument(args).unwrap_or("/data/preview-proof.pdf");
    let mut state=State::new(path);
    state.open();
    if args.split_whitespace().any(|a|a=="--proof") {
        let document=state.document.as_ref().ok_or(os::INVALID)?;
        for page in 0..document.pages() {
            let raster=document.render(page,Viewport{width:256,height:256,zoom:1.0,scroll_x:0.0,scroll_y:0.0})
                .map_err(|error|{os::eprintln!("preview: {}",error);os::INVALID})?;
            let hash=raster.rgba.data().iter().fold(0xcbf29ce484222325u64,|h,b|(h^u64::from(*b)).wrapping_mul(0x100000001b3));
            os::eprintln!("preview: real PDF page={} size={}x{} rgba-fnv={:016x} heap-pages={}",
                page+1,raster.page_width,raster.page_height,hash,minik_preview::memory::pages());
        }
        return Ok(());
    }
    let mut client=Client::new();
    let mut view=None;
    let mut frame=io_buffer(8192)?;
    let mut rows=io_buffer(4096)?;
    let mut packet=io_buffer(4102)?;
    loop {
        let event=match client.guard_event()? {
            GuardEvent::Event(event)=>event,
            GuardEvent::Ping=>{
                client.alive()?;
                client.invalidate()?;
                continue;
            }
            GuardEvent::Paint=>{
                if !client.capabilities_confirmed() { return Err(os::INVALID); }
                let Some(view)=view else{return Err(os::INVALID);};
                render(&mut state,&mut client,view,&mut frame,&mut rows,&mut packet)?;
                continue;
            }
            _=>return Err(os::INVALID),
        };
        match event {
            Event::Close=>return Ok(()),
            Event::Configure(configured)=>{
                if view.is_none() {
                    os::eprintln!("preview: width mode requires scaled-surface and async-paint host support; raster <=256, nearest scaling");
                    client.enable_capabilities(minik_gui::CAP_SCALED_SURFACE|minik_gui::CAP_ASYNC_PAINT)?;
                    negotiation_frame(&mut client,configured,&mut frame)?;
                    view=Some(configured);
                    continue;
                }
                view=Some(configured);
            }
            Event::Focus(focused)=>if let Some(view)=&mut view{view.focused=focused;},
            _=>state.event(event),
        }
        let Some(view)=view else{return Err(os::INVALID);};
        if !client.capabilities_confirmed() {
            negotiation_frame(&mut client,view,&mut frame)?;
            continue;
        }
        render(&mut state,&mut client,view,&mut frame,&mut rows,&mut packet)?;
    }
}
fn main()->i32 {
    match run() {
        Ok(())=>0,
        Err(error)=>{os::eprintln!("preview: client: {} ({})",os::error_message(error),error);1}
    }
}
