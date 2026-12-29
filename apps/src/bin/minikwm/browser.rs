use super::{NativeModel, Rect, Row};
use core::fmt::Write;
use minik_apps::{
    browser::{HISTORY, LINKS, URL},
    engine::{self, Engine, Metrics, NONE},
    ui,
};
use minik_user::{self as os, buffer::Buffer};
#[path = "browser_fonts.rs"]
mod fonts;
#[path = "browser_images.rs"]
mod images;
#[path = "browser_worker.rs"]
mod worker;
pub use worker::Browser;

enum Error {
    Http(os::http::Error),
    Mime,
    Address,
    Clock(ScriptLoadError),
    Encoding(minik_apps::web::EncodingError),
}
impl From<minik_apps::web::EncodingError> for Error {
    fn from(error: minik_apps::web::EncodingError) -> Self {
        Self::Encoding(error)
    }
}
impl From<os::http::Error> for Error {
    fn from(e: os::http::Error) -> Self {
        Self::Http(e)
    }
}
impl From<core::fmt::Error> for Error {
    fn from(_: core::fmt::Error) -> Self {
        Self::Http(os::http::Error::Limit)
    }
}
impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Http(e) => write!(f, "{}", e),
            Self::Mime => f.write_str("unsupported Content-Type (need HTML or plain text)"),
            Self::Address => f.write_str("URL entry full (1100 bytes); Backspace or Ctrl-L"),
            Self::Clock(error) => write!(f, "JavaScript clock: {}", error),
            Self::Encoding(error) => write!(f, "{}", error),
        }
    }
}
const DESKTOP_DOM: usize = 8192;
const DESKTOP_RULES: usize = 6144;
const DESKTOP_STRINGS: usize = 1024 * 1024;
const DESKTOP_LINKS: usize = 512;
const DESKTOP_ATTRIBUTES: usize = 8192;
const BASIC_BODY: usize = 96 * 1024;

// Inactive arena slots are zero-valid; admission writes complete records before
// advancing their counters. Keep these compile-time checks when fields change.
const _: engine::Node = unsafe { core::mem::zeroed() };
const _: engine::Rule = unsafe { core::mem::zeroed() };
const _: engine::Paint = unsafe { core::mem::zeroed() };
const _: engine::js::Ast = unsafe { core::mem::zeroed() };

#[derive(Clone, Copy)]
enum ScriptLoadError {
    Http(os::http::Error),
    Source(engine::Error),
    Mime,
    Requests,
    Origin,
    ModuleRequests,
    Specifier,
    Fragment,
    Async,
    EmptySource,
    Clock(i64),
}
impl core::fmt::Display for ScriptLoadError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Http(error) => write!(f, "{}", error),
            Self::Source(error) => write!(f, "{}", error),
            Self::Mime => f.write_str("script MIME must be JavaScript"),
            Self::Requests => f.write_str("script request limit 8"),
            Self::Origin => f.write_str("cross-origin modules require unsupported CORS"),
            Self::ModuleRequests => f.write_str("module request limit 16"),
            Self::Specifier => f.write_str("bare module specifier is unsupported"),
            Self::Fragment => f.write_str("module URL fragments are unsupported"),
            Self::Async => f.write_str("async script scheduling is unsupported"),
            Self::EmptySource => f.write_str("empty script src"),
            Self::Clock(code) => write!(
                f,
                "monotonic clock: {} ({})",
                os::error_message(*code),
                code
            ),
        }
    }
}
struct Arenas<const DOM: usize, const RULES: usize, const STRINGS: usize, const BODY: usize> {
    headers: [u8; os::http::HEADER_LIMIT],
    body: [u8; BODY],
    rules: [engine::Rule; RULES],
    paints: [engine::Paint; engine::PAINTS],
    strings: [u8; STRINGS],
    ast: [engine::js::Ast; engine::js::ASTS],
    bindings: [engine::js::Binding; engine::js::BINDINGS],
    objects: [engine::js::Object; engine::js::OBJECTS],
    properties: [engine::js::Property; engine::js::PROPERTIES],
    timers: [engine::js::Timer; engine::js::TIMERS],
    listeners: [engine::js::Listener; engine::js::LISTENERS],
    events: [(u16, engine::Span); engine::js::EVENTS],
    actions: [engine::media::MediaAction; engine::media::ACTIONS],
    history: [u8; HISTORY * URL],
    link_has_target: [bool; DESKTOP_LINKS],
    link_nodes: [u16; DESKTOP_LINKS],
    attributes: [engine::Attribute; DESKTOP_ATTRIBUTES],
    nodes: [engine::Node; DOM],
}
struct ArenaAllocation {
    address: u64,
    pages: usize,
}
impl Drop for ArenaAllocation {
    fn drop(&mut self) {
        if let Err(error) = os::memory::unmap(self.address, self.pages) {
            os::eprintln!(
                "browser: arena unmap: {} ({})",
                os::error_message(error),
                error
            );
        }
    }
}
impl<const DOM: usize, const RULES: usize, const STRINGS: usize, const BODY: usize>
    Arenas<DOM, RULES, STRINGS, BODY>
{
    #[inline(never)]
    fn new() -> Result<(&'static mut Self, ArenaAllocation), os::http::Error> {
        const { assert!(!core::mem::needs_drop::<Self>()) };
        let bytes = core::mem::size_of::<Self>();
        let pages = bytes.div_ceil(os::PAGE_SIZE);
        let address = os::memory::reserve(pages, os::VM_READ | os::VM_WRITE)
            .map_err(|error| {
                os::eprintln!(
                    "browser: arenas ({} bytes): {} ({})",
                    bytes,
                    os::error_message(error),
                    error
                );
                error
            })?;
        let allocation = ArenaAllocation { address, pages };
        let pointer = address as *mut Self;
        // VM_RESERVE supplies zero-filled demand pages. Zero-valid, count-bounded
        // record arenas stay lazy; storage whose inactive sentinel is consulted
        // is initialized before creating references.
        unsafe {
            initialize(
                core::ptr::addr_of_mut!((*pointer).bindings),
                engine::js::Binding::EMPTY,
            );
            initialize(
                core::ptr::addr_of_mut!((*pointer).objects),
                engine::js::Object::EMPTY,
            );
            initialize(
                core::ptr::addr_of_mut!((*pointer).properties),
                engine::js::Property::EMPTY,
            );
            initialize(
                core::ptr::addr_of_mut!((*pointer).timers),
                engine::js::Timer::EMPTY,
            );
            initialize(
                core::ptr::addr_of_mut!((*pointer).listeners),
                engine::js::Listener::EMPTY,
            );
            initialize(
                core::ptr::addr_of_mut!((*pointer).events),
                (NONE, engine::Span::default()),
            );
            initialize(
                core::ptr::addr_of_mut!((*pointer).actions),
                engine::media::MediaAction::EMPTY,
            );
            Ok((&mut *pointer, allocation))
        }
    }
}
unsafe fn initialize<T: Copy, const N: usize>(array: *mut [T; N], empty: T) {
    for index in 0..N {
        unsafe { array.cast::<T>().add(index).write(empty) };
    }
}
pub fn metrics() -> Metrics<'static> {
    Metrics::fixed(ui::web_text_advance, ui::web_text_height)
}
struct IntrinsicStore {
    address: u64,
    pages: usize,
    capacity: usize,
}
struct StylesheetStore {
    address: u64,
    pages: usize,
}
impl StylesheetStore {
    fn new() -> Result<Self, os::http::Error> {
        let pages = os::http::STREAM_LIMIT / os::PAGE_SIZE;
        Ok(Self {
            address: os::memory::reserve(pages, os::VM_READ | os::VM_WRITE)?,
            pages,
        })
    }
    fn bytes(&mut self) -> &mut [u8] {
        unsafe {
            core::slice::from_raw_parts_mut(
                self.address as *mut u8,
                self.pages * os::PAGE_SIZE,
            )
        }
    }
}
impl Drop for StylesheetStore {
    fn drop(&mut self) {
        if let Err(error) = os::memory::unmap(self.address, self.pages) {
            os::eprintln!("browser: stylesheet unmap: {} ({})", os::error_message(error), error);
        }
    }
}
impl IntrinsicStore {
    fn new(count: usize) -> Result<Self, i64> {
        let bytes = count * core::mem::size_of::<engine::IntrinsicCache>();
        let pages = bytes.div_ceil(os::PAGE_SIZE);
        let address = os::memory::reserve(pages, os::VM_READ | os::VM_WRITE)?;
        let capacity = pages * os::PAGE_SIZE / core::mem::size_of::<engine::IntrinsicCache>();
        unsafe {
            for index in 0..capacity {
                (address as *mut engine::IntrinsicCache)
                    .add(index)
                    .write(engine::IntrinsicCache::EMPTY);
            }
        }
        Ok(Self { address, pages, capacity })
    }
    fn entries(&mut self) -> &'static mut [engine::IntrinsicCache] {
        // The browser replaces the engine view before retiring this owned mapping.
        unsafe {
            core::slice::from_raw_parts_mut(
                self.address as *mut engine::IntrinsicCache,
                self.capacity,
            )
        }
    }
}
impl Drop for IntrinsicStore {
    fn drop(&mut self) {
        if let Err(error) = os::memory::unmap(self.address, self.pages) {
            os::eprintln!("browser: intrinsic cache unmap: {} ({})", os::error_message(error), error);
        }
    }
}
fn no_referrer(headers: &[u8]) -> bool {
    headers.split(|b| *b == b'\n').any(|line| {
        line.iter().position(|b| *b == b':').is_some_and(|at| {
            line[..at].eq_ignore_ascii_case(b"referrer-policy")
                && line[at + 1..]
                    .split(|b| *b == b',')
                    .any(|value| value.trim_ascii().eq_ignore_ascii_case(b"no-referrer"))
        })
    })
}

pub(super) struct Page {
    client: os::http::Client,
    pub engine: Engine<'static>,
    vm: engine::js::Vm<'static>,
    link_has_target: &'static mut [bool],
    link_nodes: &'static mut [u16],
    links: usize,
    selected: usize,
    scroll: i32,
    width: i32,
    viewport_height: i32,
    history: &'static mut [u8],
    lengths: [usize; HISTORY],
    scrolls: [i32; HISTORY],
    horizontal_scrolls: [i32; HISTORY],
    selections: [usize; HISTORY],
    depth: usize,
    current: Buffer<URL>,
    address: Buffer<URL>,
    pub editing: bool,
    pub status: Buffer<512>,
    code: u16,
    page_error: Option<engine::Error>,
    resources_incomplete: bool,
    document_generation: u64,
    preview_sink: Option<worker::PreviewSink>,
    peak_owned: u64,
    stylesheet_loaded: usize,
    stylesheet_failures: usize,
    stylesheet_error: Option<engine::Error>,
    stylesheet_http_error: Option<os::http::Error>,
    stylesheet_mime_error: bool,
    stylesheet_request_limit: bool,
    stylesheet_requests: usize,
    script_load_error: Option<ScriptLoadError>,
    module_fetches: [(engine::Span, u16); engine::js::MODULES],
    module_requests: usize,
    frame_limit: u64,
    images: NativeModel<images::Cache>,
    image_limited: bool,
    device_scale: u32,
    fonts: core::cell::RefCell<NativeModel<fonts::Cache>>,
    intrinsic: Option<IntrinsicStore>,
    referrer_allowed: bool,
    // Borrowing fields and their caches must drop before their backing arenas.
    _arenas: ArenaAllocation,
}
impl Page {
    pub fn new(profile: bool, device_scale: i32) -> Result<NativeModel<Self>, os::http::Error> {
        if cfg!(feature = "web-fonts") && !profile {
            os::eprintln!("browser: web-fonts build requires --desktop-profile; use the default build for 512-page browsing");
            return Err(os::http::Error::System(os::INVALID));
        }
        let mut browser = if profile {
            let (arenas, allocation) = Arenas::<
                DESKTOP_DOM,
                DESKTOP_RULES,
                DESKTOP_STRINGS,
                { os::http::BODY_LIMIT },
            >::new()?;
            Self::from_arenas(arenas, allocation)
        } else {
            let (arenas, allocation) = Arenas::<
                { engine::NODES },
                { engine::RULES },
                { engine::STRINGS },
                BASIC_BODY,
            >::new()?;
            Self::from_arenas(arenas, allocation)
        }?;
        if profile {
            browser.client.preallocate_tls_workspace()?;
        }
        browser.device_scale = device_scale.clamp(1, 4) as u32;
        browser.fonts.get_mut().scale(device_scale);
        Ok(browser)
    }
    fn from_arenas<
        const DOM: usize,
        const RULES: usize,
        const STRINGS: usize,
        const BODY: usize,
    >(
        arenas: &'static mut Arenas<DOM, RULES, STRINGS, BODY>,
        allocation: ArenaAllocation,
    ) -> Result<NativeModel<Self>, os::http::Error> {
        let link_capacity = if DOM > engine::NODES {
            DESKTOP_LINKS
        } else {
            LINKS
        };
        let mut client = os::http::Client::with_bounded_buffers(&mut arenas.headers, &mut arenas.body)?;
        client.set_keep_alive(true);
        let storage = engine::js::Storage::new(
            &mut arenas.objects,
            &mut arenas.properties,
            &mut arenas.timers,
            &mut arenas.listeners,
            &mut arenas.events,
            &mut arenas.actions,
        )
        .map_err(|_| os::http::Error::Limit)?;
        let images = unsafe {
            NativeModel::from_reserved(images::Cache::new(DOM > engine::NODES)?)
        };
        let fonts = core::cell::RefCell::new(unsafe {
            NativeModel::from_reserved(fonts::Cache::new(DOM > engine::NODES, 1)?)
        });
        let pages = core::mem::size_of::<Self>().div_ceil(os::PAGE_SIZE);
        let address = os::memory::reserve(pages, os::VM_READ | os::VM_WRITE)?;
        let page_allocation = ArenaAllocation { address, pages };
        let pointer = address as *mut Self;
        // All fallible inputs own their cleanup before any Page field is written.
        // Initialize the existing model mapping, never a by-value Page temporary.
        let mut b = unsafe {
            core::ptr::addr_of_mut!((*pointer).client).write(client);
            core::ptr::addr_of_mut!((*pointer).engine).write(Engine::new(
                &mut arenas.nodes,
                &mut arenas.rules,
                &mut arenas.paints,
                &mut arenas.strings,
            )
            .with_attributes(
                &mut arenas.attributes[..if DOM > engine::NODES {
                    DESKTOP_ATTRIBUTES
                } else {
                    128
                }],
            ));
            core::ptr::addr_of_mut!((*pointer).vm).write(engine::js::Vm::new(
                &mut arenas.ast,
                &mut arenas.bindings,
                storage,
            ));
            core::ptr::addr_of_mut!((*pointer).link_has_target).write(&mut arenas.link_has_target[..link_capacity]);
            core::ptr::addr_of_mut!((*pointer).link_nodes).write(&mut arenas.link_nodes[..link_capacity]);
            core::ptr::addr_of_mut!((*pointer).links).write(0);
            core::ptr::addr_of_mut!((*pointer).selected).write(0);
            core::ptr::addr_of_mut!((*pointer).scroll).write(0);
            core::ptr::addr_of_mut!((*pointer).width).write(480);
            core::ptr::addr_of_mut!((*pointer).viewport_height).write(160);
            core::ptr::addr_of_mut!((*pointer).history).write(&mut arenas.history);
            core::ptr::addr_of_mut!((*pointer).lengths).write([0; HISTORY]);
            core::ptr::addr_of_mut!((*pointer).scrolls).write([0; HISTORY]);
            core::ptr::addr_of_mut!((*pointer).horizontal_scrolls).write([0; HISTORY]);
            core::ptr::addr_of_mut!((*pointer).selections).write([0; HISTORY]);
            core::ptr::addr_of_mut!((*pointer).depth).write(0);
            core::ptr::addr_of_mut!((*pointer).current).write(Buffer::default());
            core::ptr::addr_of_mut!((*pointer).address).write(Buffer::default());
            core::ptr::addr_of_mut!((*pointer).editing).write(true);
            core::ptr::addr_of_mut!((*pointer).status).write(Buffer::default());
            core::ptr::addr_of_mut!((*pointer).code).write(0);
            core::ptr::addr_of_mut!((*pointer).page_error).write(None);
            core::ptr::addr_of_mut!((*pointer).resources_incomplete).write(false);
            core::ptr::addr_of_mut!((*pointer).document_generation).write(0);
            core::ptr::addr_of_mut!((*pointer).preview_sink).write(None);
            core::ptr::addr_of_mut!((*pointer).peak_owned).write(0);
            core::ptr::addr_of_mut!((*pointer).stylesheet_loaded).write(0);
            core::ptr::addr_of_mut!((*pointer).stylesheet_failures).write(0);
            core::ptr::addr_of_mut!((*pointer).stylesheet_error).write(None);
            core::ptr::addr_of_mut!((*pointer).stylesheet_http_error).write(None);
            core::ptr::addr_of_mut!((*pointer).stylesheet_mime_error).write(false);
            core::ptr::addr_of_mut!((*pointer).stylesheet_request_limit).write(false);
            core::ptr::addr_of_mut!((*pointer).stylesheet_requests).write(if DOM > engine::NODES { 16 } else { 8 });
            core::ptr::addr_of_mut!((*pointer).script_load_error).write(None);
            core::ptr::addr_of_mut!((*pointer).module_fetches).write([(engine::Span::default(), NONE); engine::js::MODULES]);
            core::ptr::addr_of_mut!((*pointer).module_requests).write(0);
            core::ptr::addr_of_mut!((*pointer).frame_limit).write(if DOM > engine::NODES { 2048 } else { 512 });
            core::ptr::addr_of_mut!((*pointer).images).write(images);
            core::ptr::addr_of_mut!((*pointer).fonts).write(fonts);
            core::ptr::addr_of_mut!((*pointer).intrinsic).write(None);
            core::ptr::addr_of_mut!((*pointer).referrer_allowed).write(true);
            core::ptr::addr_of_mut!((*pointer).image_limited).write(false);
            core::ptr::addr_of_mut!((*pointer).device_scale).write(1);
            core::ptr::addr_of_mut!((*pointer)._arenas).write(allocation);
            NativeModel::from_reserved(&mut *pointer)
        };
        core::mem::forget(page_allocation);
        b.status
            .write_str("TYPE HTTP[S] URL THEN ENTER; CTRL-L: NEW URL")?;
        b.memory_snapshot();
        Ok(b)
    }
    fn memory_snapshot(&mut self) {
        let pid = unsafe { os::raw_syscall(os::SELF_PID, 0, 0, 0, 0) };
        if pid <= 0 {
            os::eprintln!("browser: self PID diagnostic failed: {}", pid);
            return;
        }
        for index in 0..16 {
            match os::runtime::process_info(index) {
                Ok(Some(info)) if info.pid == pid as u64 => {
                    self.peak_owned = self.peak_owned.max(info.owned_frames);
                    os::println!(
                        "browser: memory owned={} peak={} headroom={} default_cap=512 actual_cap={} pid={} source=193",
                        info.owned_frames,
                        self.peak_owned,
                        self.frame_limit.saturating_sub(self.peak_owned),
                        self.frame_limit,
                        info.pid
                    );
                    return;
                }
                Ok(_) => {}
                Err(error) => {
                    os::eprintln!("browser: process memory diagnostic failed: {}", error);
                    return;
                }
            }
        }
        os::eprintln!("browser: process memory diagnostic missing current PID");
    }
    pub fn viewport(&mut self, r: Rect) {
        let page = Self::page_rect(r);
        self.width = page.w;
        self.viewport_height = page.h;
        if self.page_error == Some(engine::Error::Interrupted) {
            return;
        }
        if self.engine.count > 0 {
            self.relayout();
            self.refresh_images();
            if !self.editing {
                self.compatibility();
            }
        }
    }
    fn permits_referrer(&self) -> bool {
        self.referrer_allowed
            && !self.engine.nodes[..self.engine.count]
                .iter()
                .enumerate()
                .any(|(index, node)| {
                    let id = index as u16;
                    (self.engine.text(node.tag).eq_ignore_ascii_case("meta")
                        && self
                            .engine
                            .attribute(id, "name")
                            .is_some_and(|v| v.eq_ignore_ascii_case("referrer"))
                        && self
                            .engine
                            .attribute(id, "content")
                            .is_some_and(|v| v.trim().eq_ignore_ascii_case("no-referrer")))
                        || (self.engine.text(node.tag).eq_ignore_ascii_case("link")
                            && self
                                .engine
                                .attribute(id, "referrerpolicy")
                                .is_some_and(|v| v.trim().eq_ignore_ascii_case("no-referrer")))
                })
    }
    fn layout_content(&mut self) -> Result<(), engine::Error> {
        if self.frame_limit > 512
            && self.engine.count != 0
            && self.intrinsic.as_ref().is_none_or(|cache| cache.capacity < self.engine.count)
        {
            let mut next = IntrinsicStore::new(self.engine.count).map_err(|error| {
                os::eprintln!("browser: intrinsic cache admission: {} ({})", os::error_message(error), error);
                engine::Error::IntrinsicCache
            })?;
            self.engine.set_intrinsic_cache(next.entries());
            self.intrinsic = Some(next);
        }
        let fonts = self.fonts.borrow();
        os::request::cpu_only(|| {
            self.engine.layout(
                self.width,
                engine::Metrics {
                    fonts: Some(&**fonts),
                    ..metrics()
                },
            )
        }).map_err(|error| {
            os::eprintln!("browser: layout admission: {} ({})", os::error_message(error), error);
            engine::Error::Interrupted
        })?
    }
    #[inline(never)]
    fn load_visible_fonts(&mut self) -> bool {
        let before = self.fonts.borrow().revision();
        let referrer = self.permits_referrer();
        self.fonts.get_mut().load(
            &self.engine,
            &mut self.client,
            self.current.text(),
            self.width,
            self.viewport_height,
            self.scroll,
            referrer.then(|| self.current.text()),
        );
        self.fonts.borrow().revision() != before
    }
    fn relayout(&mut self) {
        self.relayout_with_fonts(true);
    }
    fn relayout_with_fonts(&mut self, fetch_fonts: bool) {
        os::request::phase(10);
        self.fonts.get_mut().invalidate_paints();
        self.page_error = None;
        self.engine.set_viewport(self.width, self.viewport_height);
        let mut result = self.layout_content();
        if result.is_ok() && fetch_fonts {
            os::request::phase(11);
            let changed = self.load_visible_fonts();
            match os::request::check() {
                Err(os::TIMED_OUT) if !changed => self.resources_incomplete = true,
                Err(_) => result = Err(engine::Error::Interrupted),
                Ok(()) if changed => {
                    os::request::phase(10);
                    result = self.layout_content();
                }
                Ok(()) => {}
            }
        }
        if let Err(e) = result {
            if e == engine::Error::Interrupted {
                self.engine.paint_count = 0;
            }
            self.page_error = Some(e);
            self.status.clear();
            write!(self.status, "PAGE ERROR: {}", e).expect("bounded engine diagnostic");
            os::eprintln!("browser: {}", e);
        }
        let (steps, measured) = self.engine.layout_work();
        os::eprintln!(
            "browser: layout steps={} measured_bytes={} error_node={} cache_hits={}",
            steps,
            measured,
            self.engine.layout_error_node,
            self.engine.intrinsic_cache_hits
        );
        if let Some(node) = self.engine.nodes.get(self.engine.layout_error_node as usize) {
            os::eprintln!("browser: layout error tag={} parent={} overflow={:?} position={} display={}",
                self.engine.text(node.tag), node.parent, node.style.overflow,
                node.style.position, node.style.display);
        }
        if self.fonts.borrow().has_text_metrics() {
            for paint in self.engine.paints[..self.engine.paint_count]
                .iter()
                .filter(|p| p.text_node != NONE)
                .enumerate()
                .filter(|(index, paint)| {
                    *index < 4
                        || matches!(
                            self.engine
                                .text(self.engine.nodes[paint.text_node as usize].tag),
                            "h1" | "h2"
                        )
                })
                .map(|(_, paint)| paint)
            {
                let style = self.engine.nodes[paint.text_node as usize].style;
                os::println!(
                    "browser: font text family={} weight={} size64={} rect={},{},{},{}",
                    self.engine.text(style.font_family),
                    style.font_weight,
                    style.font_size_fixed(),
                    paint.rect.x,
                    paint.rect.y,
                    paint.rect.w,
                    paint.rect.h
                );
            }
        }
        self.scroll = self
            .scroll
            .clamp(0, (self.engine.height - self.viewport_height).max(0));
    }
    fn complete_partial_layout(&mut self) -> Result<(), engine::Error> {
        self.resources_incomplete = true;
        self.fonts.get_mut().invalidate_paints();
        self.engine.set_viewport(self.width, self.viewport_height);
        let result = self.layout_content();
        if result.is_ok() {
            self.page_error = None;
            self.scroll = self
                .scroll
                .clamp(0, (self.engine.height - self.viewport_height).max(0));
        } else {
            self.engine.paint_count = 0;
            self.page_error = result.err();
        }
        result
    }
    fn discard_cancelled(&mut self, previous: &str, previous_depth: usize) {
        self.vm.reset();
        self.images.reset();
        self.fonts.get_mut().reset();
        let _ = self.engine.parse_markup(b"", true, os::html::entity);
        self.code = 0;
        self.page_error = None;
        self.resources_incomplete = false;
        self.links = 0;
        self.selected = 0;
        self.scroll = 0;
        self.depth = previous_depth;
        self.current.clear();
        self.current.write_str(previous).expect("same URL bound");
        self.address.clear();
        self.address.write_str(previous).expect("same URL bound");
        self.editing = false;
        self.status.clear();
        self.status
            .write_str("CANCELLED: VIEW CLEARED; PREVIOUS URL/HISTORY RETAINED")
            .expect("label");
    }
    fn compatibility(&mut self) {
        self.status.clear();
        if self.page_error == Some(engine::Error::Interrupted) {
            self.status.write_str("HTML TEXT FALLBACK: WORK DEADLINE; CSS/JS/IMAGES INCOMPLETE; ")
                .expect("bounded status");
        } else if let Some(e) = self.page_error {
            write!(self.status, "PAGE ERROR: {}; ", e).expect("bounded status");
        } else if self.resources_incomplete {
            self.status.write_str("PARTIAL VISUAL: RESOURCE DEADLINE; CSS/JS/IMAGES INCOMPLETE; ")
                .expect("bounded status");
            if self.code >= 400 {
                write!(self.status, "HTTP ERROR {}; ", self.code).expect("bounded status");
            }
        } else if self.code >= 400 {
            write!(
                self.status,
                "HTTP ERROR {}; RESPONSE BODY SHOWN; ",
                self.code
            )
            .expect("bounded status");
        } else {
            self.status
                .write_str("PAGE LOADED; OWN DOM/CSS/JS; ")
                .expect("bounded status");
        }
        if let Some(e) = self.engine.script_error {
            write!(self.status, "JS ERROR: {}; ", e).expect("bounded status");
        } else if let Some(e) = self.script_load_error {
            write!(self.status, "JS LOAD ERROR: {}; ", e).expect("bounded status");
        }
        write!(
            self.status,
            "CSS IGNORED {}; STYLES OK {} FAIL {}; EXTERNAL NOT LOADED {}",
            self.engine.css_ignored,
            self.stylesheet_loaded,
            self.stylesheet_failures,
            self.engine.external_omitted
        )
        .expect("bounded status");
        {
            let fonts = self.fonts.borrow();
            write!(
                self.status,
                "; FONTS OK {} FAIL {}; BITMAP FALLBACK {}",
                fonts.loaded,
                fonts.failed,
                fonts.fallback.get()
            )
            .expect("bounded font status");
            if let Some(error) = fonts.error {
                write!(self.status, "; FONT ERROR: {}", error).expect("bounded font error");
            } else if let Some(error) = self.engine.font_face_error {
                write!(self.status, "; FONT CSS ERROR: {}", error).expect("bounded font CSS error");
            }
        }
        if self.images.failed > 0 {
            write!(
                self.status,
                "; IMAGES OK {} FAIL {}",
                self.images.loaded, self.images.failed
            )
            .expect("bounded image diagnostic");
        }
        if self.image_limited {
            write!(
                self.status,
                "; VISIBLE IMAGES PRIORITIZED {}",
                images::ENTRIES
            )
            .expect("bounded image limit");
        }
        // Script load errors already consume the bounded status line. CSS
        // failure counts remain above; individual CSS diagnostics are logged.
        if self.script_load_error.is_some() {
            return;
        }
        if let Some(error) = self.stylesheet_error {
            write!(self.status, "; CSS ERROR: {}", error).expect("bounded status");
        } else if self.stylesheet_request_limit {
            write!(
                self.status,
                "; CSS ERROR: stylesheet request limit {}",
                self.stylesheet_requests
            )
            .expect("bounded status");
        } else if self.stylesheet_mime_error {
            write!(self.status, "; CSS ERROR: stylesheet MIME must be text/css")
                .expect("bounded status");
        } else if let Some(error) = self.stylesheet_http_error {
            write!(self.status, "; CSS ERROR: {}", error).expect("bounded status");
        }
    }
    fn rebuild_links(&mut self, base: &os::http::Url) {
        self.links = 0;
        for i in 1..self.engine.count {
            let n = self.engine.nodes[i];
            if !self.engine.connected(i as u16) || n.style.display == 0 || n.bounds.h == 0 {
                continue;
            }
            let target = if n.href.len > 0 && self.engine.text(n.tag) == "a" {
                let href = self.engine.text(n.href);
                if href.contains(':')
                    && !href.starts_with("http://")
                    && !href.starts_with("https://")
                {
                    continue;
                }
                base.resolve(href).ok()
            } else {
                None
            };
            let button =
                n.handler.len > 0 || n.callback != NONE || self.engine.text(n.tag) == "button";
            if target.is_none() && !button {
                continue;
            }
            if self.links == self.link_nodes.len() {
                write!(
                    self.status,
                    "; LINK LIMIT: {} INTERACTIVE ELEMENTS",
                    self.link_nodes.len()
                )
                .expect("bounded");
                break;
            }
            // Resolve on activation from the DOM instead of retaining another URL arena.
            self.link_has_target[self.links] = target.is_some();
            self.link_nodes[self.links] = i as u16;
            self.links += 1;
        }
        self.selected = self.selected.min(self.links.saturating_sub(1));
    }
    fn load(&mut self, url: &str) -> Result<(), Error> {
        let mut response = self.client.get(url)?;
        os::request::phase(7);
        let allowed = !no_referrer(response.headers());
        let mut plain = false;
        for h in response.headers().split(|&b| b == b'\n') {
            if let Some(colon) = h.iter().position(|&b| b == b':') {
                if h[..colon].eq_ignore_ascii_case(b"content-type") {
                    let mime = h[colon + 1..]
                        .split(|&b| b == b';')
                        .next()
                        .unwrap_or_default()
                        .trim_ascii();
                    if ![
                        b"text/html".as_slice(),
                        b"text/plain",
                        b"application/xhtml+xml",
                    ]
                    .iter()
                    .any(|v| mime.eq_ignore_ascii_case(v))
                    {
                        return Err(Error::Mime);
                    }
                    plain = mime.eq_ignore_ascii_case(b"text/plain");
                }
            }
        }
        let encoding = minik_apps::web::document_encoding(response.headers(), response.body(), plain)?;
        response.rewrite_body::<Error>(|storage, length|
            minik_apps::web::decode_document(storage, length, encoding).map_err(Error::from))?;
        if let Some(sink) = &self.preview_sink {
            sink.publish(response.body(), plain, response.status, &response.url)?;
        }
        if encoding == minik_apps::web::TextEncoding::Windows1252 {
            os::println!("browser: document decoded=windows-1252 bytes={}", response.body().len());
        }
        self.images.reset();
        self.engine.set_intrinsic_cache(&mut []);
        self.intrinsic = None;
        self.vm.reset();
        self.module_fetches.fill((engine::Span::default(), NONE));
        self.module_requests = 0;
        self.fonts.get_mut().reset();
        self.script_load_error = None;
        self.links = 0;
        self.selected = 0;
        self.scroll = 0;
        self.code = response.status;
        self.page_error = None;
        self.resources_incomplete = false;
        self.document_generation = self.document_generation.wrapping_add(1);
        self.engine.set_scripting(true);
        let parsed = self
            .engine
            .parse_markup(response.body(), plain, os::html::entity);
        self.referrer_allowed = allowed && parsed.is_ok();
        self.current.clear();
        write!(self.current, "{}", response.url)?;
        self.address.clear();
        self.address.write_str(self.current.text())?;
        self.editing = false;
        os::request::phase(8);
        self.load_stylesheets();
        if let Err(e) = parsed {
            self.relayout();
            self.refresh_images();
            self.status.clear();
            write!(
                self.status,
                "PAGE ERROR: {}; TRUNCATED; STYLES OK {} FAIL {}",
                e, self.stylesheet_loaded, self.stylesheet_failures
            )?;
            if let Some(error) = self.stylesheet_error {
                write!(self.status, "; CSS ERROR: {}", error)?;
            } else if self.stylesheet_request_limit {
                write!(
                    self.status,
                    "; CSS ERROR: stylesheet request limit {}",
                    self.stylesheet_requests
                )?;
            } else if self.stylesheet_mime_error {
                write!(self.status, "; CSS ERROR: stylesheet MIME must be text/css")?;
            } else if let Some(error) = self.stylesheet_http_error {
                write!(self.status, "; CSS ERROR: {}", error)?;
            }
            os::eprintln!("browser: {}", e);
            return Ok(());
        }
        self.finish_load()
    }
    fn finish_load(&mut self) -> Result<(), Error> {
        let base = os::http::Url::parse(self.current.text())?;
        self.relayout_with_fonts(false);
        self.refresh_images_with_fonts(false);
        if self.page_error.is_none() {
            os::request::phase(11);
            if self.load_visible_fonts() {
                self.relayout_with_fonts(false);
            }
        }
        match os::request::check() {
            Ok(()) => {
                os::request::phase(9);
                self.load_scripts();
                self.relayout();
                self.refresh_images();
            }
            Err(os::TIMED_OUT) => self.resources_incomplete = true,
            Err(error) => {
                self.page_error = Some(engine::Error::Interrupted);
                self.engine.paint_count = 0;
                os::eprintln!("browser: document resources: {} ({})", os::error_message(error), error);
            }
        }
        self.compatibility();
        self.rebuild_links(&base);
        self.memory_snapshot();
        Ok(())
    }
    fn load_scripts(&mut self) {
        if let Err(error) = self.vm.set_document_url(&mut self.engine, self.current.text()) {
            self.engine.script_error.get_or_insert(error);
            os::eprintln!("browser: JS document URL: {}", error);
        }
        let original = self.engine.count;
        let mut requests = 0;
        // The existing host parses DOM before script execution. Only external
        // deferred classics move after the ordinary document-order scripts.
        for deferred in [false, true] {
            for index in 1..original {
                let node = self.engine.nodes[index];
                if self.engine.text(node.tag) != "script"
                    || node.script.kind == engine::js::ScriptKind::Data
                    || (node.script.kind == engine::js::ScriptKind::Classic && node.script.nomodule)
                    || (node.script.deferred_classic()
                        || node.script.kind == engine::js::ScriptKind::Module)
                        != deferred
                {
                    continue;
                }
                os::request::phase(9);
                if node.script.kind == engine::js::ScriptKind::Module {
                    match self.load_module(index, &node) {
                        Ok(()) => {
                            if node.script.external {
                                self.engine.external_omitted =
                                    self.engine.external_omitted.saturating_sub(1);
                            }
                        }
                        Err(ScriptLoadError::Source(engine::Error::JavaScript(error))) => {
                            self.engine.script_error.get_or_insert(error);
                            os::eprintln!("browser: module node {}: {}", index, error);
                        }
                        Err(error) => {
                            self.script_load_error.get_or_insert(error);
                            os::eprintln!("browser: module load node {}: {}", index, error);
                        }
                    }
                    continue;
                }
                let executed = (|| -> Result<Result<(), engine::js::Error>, ScriptLoadError> {
                    if node.script.external && node.script.asynchronous {
                        return Err(ScriptLoadError::Async);
                    }
                    if !node.script.external {
                        Self::sync_clock(&mut self.vm)?;
                        return Ok(self.vm.run_script(&mut self.engine, node.script, node.text));
                    }
                    if node.href.len == 0 {
                        return Err(ScriptLoadError::EmptySource);
                    }
                    requests += 1;
                    if requests > 8 {
                        return Err(ScriptLoadError::Requests);
                    }
                    let base =
                        os::http::Url::parse(self.current.text()).map_err(ScriptLoadError::Http)?;
                    let target = base
                        .resolve(self.engine.text(node.href))
                        .map_err(ScriptLoadError::Http)?;
                    let mut address = Buffer::<URL>::default();
                    write!(address, "{}", target)
                        .map_err(|_| ScriptLoadError::Http(os::http::Error::Limit))?;
                    if self.current.text().starts_with("https:")
                        && !address.text().starts_with("https:")
                    {
                        return Err(ScriptLoadError::Http(os::http::Error::Downgrade));
                    }
                    let response = self
                        .client
                        .get(address.text())
                        .map_err(ScriptLoadError::Http)?;
                    os::request::phase(9);
                    if !(200..300).contains(&response.status) {
                        return Err(ScriptLoadError::Http(os::http::Error::Status(
                            response.status,
                        )));
                    }
                    let javascript =
                        response
                            .headers()
                            .split(|&byte| byte == b'\n')
                            .any(|header| {
                                header
                                    .iter()
                                    .position(|&byte| byte == b':')
                                    .is_some_and(|colon| {
                                        header[..colon].eq_ignore_ascii_case(b"content-type")
                                            && engine::js::javascript_mime(
                                                header[colon + 1..]
                                                    .split(|&byte| byte == b';')
                                                    .next()
                                                    .unwrap_or_default()
                                                    .trim_ascii(),
                                            )
                                    })
                            });
                    if !javascript {
                        return Err(ScriptLoadError::Mime);
                    }
                    Self::sync_clock(&mut self.vm)?;
                    match self
                        .vm
                        .run_external_classic(&mut self.engine, response.body())
                    {
                        Ok(()) => Ok(Ok(())),
                        Err(engine::Error::JavaScript(error)) => Ok(Err(error)),
                        Err(error) => Err(ScriptLoadError::Source(error)),
                    }
                })();
                match executed {
                    Ok(result) => {
                        if node.script.external {
                            self.engine.external_omitted =
                                self.engine.external_omitted.saturating_sub(1);
                        }
                        if let Err(error) = result {
                            self.engine.script_error.get_or_insert(error);
                            os::eprintln!("browser: JS node {}: {}", index, error);
                        }
                    }
                    Err(error) => {
                        self.script_load_error.get_or_insert(error);
                        os::eprintln!("browser: JS load node {}: {}", index, error);
                    }
                }
            }
        }
    }
    #[inline(never)]
    fn module_address(
        address: &mut Buffer<URL>,
        base: &str,
        specifier: &str,
    ) -> Result<(), ScriptLoadError> {
        let target = os::http::Url::parse(base)
            .and_then(|base| base.resolve(specifier))
            .and_then(|url| url.normalized())
            .map_err(ScriptLoadError::Http)?;
        write!(address, "{}", target)
            .map_err(|_| ScriptLoadError::Http(os::http::Error::Limit))
    }
    #[inline(never)]
    fn module_origin(current: &str, address: &str) -> Result<(), ScriptLoadError> {
        let page = os::http::Url::parse(current).map_err(ScriptLoadError::Http)?;
        let target = os::http::Url::parse(address).map_err(ScriptLoadError::Http)?;
        if !page.same_origin(&target) {
            return Err(ScriptLoadError::Origin);
        }
        Ok(())
    }
    #[inline(never)]
    fn final_module_address(
        address: &mut Buffer<URL>,
        current: &str,
        url: &os::http::Url,
    ) -> Result<(), ScriptLoadError> {
        let page = os::http::Url::parse(current).map_err(ScriptLoadError::Http)?;
        let target = url.normalized().map_err(ScriptLoadError::Http)?;
        if !page.same_origin(&target) {
            return Err(ScriptLoadError::Origin);
        }
        write!(address, "{}", target)
            .map_err(|_| ScriptLoadError::Http(os::http::Error::Limit))
    }
    #[inline(never)]
    fn fetch_module(&mut self, address: &str) -> Result<u16, ScriptLoadError> {
        for &(url, module) in &self.module_fetches[..self.module_requests] {
            if module != NONE && self.engine.text(url) == address {
                return Ok(module);
            }
        }
        if let Some(module) = self.vm.find_module(&self.engine, address) {
            return Ok(module);
        }
        if self.module_requests == engine::js::MODULES {
            return Err(ScriptLoadError::ModuleRequests);
        }
        let request = self.module_requests;
        self.module_requests += 1;
        Self::module_origin(self.current.text(), address)?;
        let response = self.client.get(address).map_err(ScriptLoadError::Http)?;
        os::request::phase(9);
        if !(200..300).contains(&response.status) {
            return Err(ScriptLoadError::Http(os::http::Error::Status(
                response.status,
            )));
        }
        let mut final_address = Buffer::<URL>::default();
        Self::final_module_address(&mut final_address, self.current.text(), &response.url)?;
        let javascript = response.headers().split(|&b| b == b'\n').any(|header| {
            header.iter().position(|&b| b == b':').is_some_and(|colon| {
                header[..colon].eq_ignore_ascii_case(b"content-type")
                    && engine::js::javascript_mime(
                        header[colon + 1..]
                            .split(|&b| b == b';')
                            .next()
                            .unwrap_or_default()
                            .trim_ascii(),
                    )
            })
        });
        if !javascript {
            return Err(ScriptLoadError::Mime);
        }
        let module = self
            .vm
            .prepare_module(&mut self.engine, final_address.text(), response.body())
            .map_err(ScriptLoadError::Source)?;
        let requested = self
            .engine
            .store_script(address.as_bytes())
            .map_err(ScriptLoadError::Source)?;
        self.module_fetches[request] = (requested, module);
        Ok(module)
    }
    #[inline(never)]
    fn load_module(&mut self, index: usize, node: &engine::Node) -> Result<(), ScriptLoadError> {
        if node.script.asynchronous {
            return Err(ScriptLoadError::Async);
        }
        let root = if node.script.external {
            if node.href.len == 0 {
                return Err(ScriptLoadError::EmptySource);
            }
            if self.engine.text(node.href).contains('#') {
                return Err(ScriptLoadError::Fragment);
            }
            let mut address = Buffer::<URL>::default();
            Self::module_address(
                &mut address,
                self.current.text(),
                self.engine.text(node.href),
            )?;
            self.fetch_module(address.text())?
        } else {
            let mut address = Buffer::<URL>::default();
            write!(address, "{}#inline-{}", self.current.text(), index)
                .map_err(|_| ScriptLoadError::Http(os::http::Error::Limit))?;
            self.vm
                .prepare_inline_module(&mut self.engine, address.text(), node.text)
                .map_err(ScriptLoadError::Source)?
        };
        let mut pending = [NONE; engine::js::MODULES];
        let mut seen = [false; engine::js::MODULES];
        pending[0] = root;
        seen[root as usize] = true;
        let mut count = 1;
        let mut cursor = 0;
        while cursor < count {
            let module = pending[cursor];
            let mut after = NONE;
            while let Some((import, specifier)) = self.vm.next_module_import(module, after) {
                after = import;
                let target = if let Some(target) = self.vm.module_import_target(import) {
                    target
                } else {
                    let value = self.engine.text(specifier);
                    if value.contains('#') {
                        return Err(ScriptLoadError::Fragment);
                    }
                    if !["./", "../", "/", "http://", "https://"]
                        .iter()
                        .any(|prefix| value.starts_with(prefix))
                    {
                        return Err(ScriptLoadError::Specifier);
                    }
                    let mut address = Buffer::<URL>::default();
                    Self::module_address(
                        &mut address,
                        self.engine.text(self.vm.module_url(module)),
                        value,
                    )?;
                    let target = self.fetch_module(address.text())?;
                    self.vm
                        .resolve_module_import(import, target)
                        .map_err(|error| {
                            ScriptLoadError::Source(engine::Error::JavaScript(error))
                        })?;
                    target
                };
                if !seen[target as usize] {
                    if count == pending.len() {
                        return Err(ScriptLoadError::ModuleRequests);
                    }
                    pending[count] = target;
                    seen[target as usize] = true;
                    count += 1;
                }
            }
            cursor += 1;
        }
        Self::sync_clock(&mut self.vm)?;
        self.vm
            .link_module_graph(&mut self.engine, root)
            .and_then(|_| self.vm.evaluate_module(&mut self.engine, root))
            .map_err(|error| ScriptLoadError::Source(engine::Error::JavaScript(error)))
    }
    fn visible_image_area(&self, paint: engine::Paint) -> Option<i64> {
        if !paint.image {
            return None;
        }
        let y = paint.rect.y - if paint.fixed { 0 } else { self.scroll };
        let x = paint.rect.x - if paint.fixed { 0 } else { self.engine.scroll_x };
        let mut left = x.max(0);
        let mut top = y.max(0);
        let mut right = (x + paint.rect.w).min(self.width);
        let mut bottom = (y + paint.rect.h).min(self.viewport_height);
        if let Some(clip) = self.engine.paint_clip(&paint, self.scroll) {
            left = left.max(clip.x);
            top = top.max(clip.y);
            right = right.min(clip.x + clip.w);
            bottom = bottom.min(clip.y + clip.h);
        }
        (left < right && top < bottom).then(|| i64::from(right - left) * i64::from(bottom - top))
    }
    fn refresh_images(&mut self) {
        self.refresh_images_with_fonts(true);
    }
    fn refresh_images_with_fonts(&mut self, fetch_fonts: bool) {
        if self.page_error == Some(engine::Error::Interrupted) {
            return;
        }
        os::request::phase(12);
        if fetch_fonts && self.page_error.is_none() && self.load_visible_fonts() {
            self.relayout();
        }
        let mut selected = [NONE; images::ENTRIES];
        let mut areas = [0; images::ENTRIES];
        let mut count = 0;
        let mut visible = 0;
        for index in 0..self.engine.paint_count {
            let paint = self.engine.paints[index];
            let Some(area) = self.visible_image_area(paint) else {
                continue;
            };
            if selected[..count]
                .iter()
                .any(|&p| self.engine.paints[p as usize].node == paint.node)
            {
                continue;
            }
            visible += 1;
            let mut slot = 0;
            while slot < count && areas[slot] >= area {
                slot += 1;
            }
            if slot == images::ENTRIES {
                continue;
            }
            for next in (slot + 1..images::ENTRIES).rev() {
                selected[next] = selected[next - 1];
                areas[next] = areas[next - 1];
            }
            selected[slot] = index as u16;
            areas[slot] = area;
            count = (count + 1).min(images::ENTRIES);
        }
        self.image_limited = visible > images::ENTRIES;
        if self.image_limited {
            os::eprintln!(
                "browser: visible image cache budget exceeded; prioritizing {}",
                images::ENTRIES
            );
        }
        if count == 0 {
            return;
        }
        let mut raster_pages = [0; images::ENTRIES];
        let pages = match self.images.raster_pages() {
            Ok(pages) if pages > 0 => {
                if pages < count {
                    count = pages;
                    self.image_limited = true;
                    os::eprintln!(
                        "browser: visible image raster memory budget exceeded; prioritizing {}",
                        count
                    );
                }
                pages
            }
            result => {
                self.images.failed = self.images.failed.saturating_add(1);
                match result {
                    Ok(_) => os::eprintln!("browser: visible image raster memory budget exceeded"),
                    Err(error) => os::eprintln!("browser: visible image raster admission: {}", error),
                }
                return;
            }
        };
        let mut remaining = pages - count;
        let mut precise_svg = [false; images::ENTRIES];
        for i in 0..count {
            raster_pages[i] = 1;
            let node = self.engine.nodes[self.engine.paints[selected[i] as usize].node as usize];
            let width = (node.bounds.w.max(1) as u32).saturating_mul(self.device_scale);
            let height = (node.bounds.h.max(1) as u32).saturating_mul(self.device_scale);
            if node.image.vector.len > 0 && width <= 128 && height <= 64 {
                let required = (width as usize * height as usize * 4).div_ceil(os::PAGE_SIZE);
                let extra = (required - 1).min(remaining);
                raster_pages[i] += extra;
                remaining -= extra;
                precise_svg[i] = raster_pages[i] == required;
            }
        }
        let total_area: i64 = (0..count).filter(|&i| !precise_svg[i]).map(|i| areas[i]).sum();
        if total_area > 0 {
            let mut assigned = 0;
            for i in 0..count {
                if !precise_svg[i] {
                    let extra = (remaining as i64 * areas[i] / total_area) as usize;
                    raster_pages[i] += extra;
                    assigned += extra;
                }
            }
            for i in 0..count {
                if assigned == remaining {
                    break;
                }
                if !precise_svg[i] {
                    raster_pages[i] += 1;
                    assigned += 1;
                }
            }
        }
        let mut changed = false;
        for (slot, &index) in selected[..count].iter().enumerate() {
            let paint = self.engine.paints[index as usize];
            match self.images.ensure(
                &mut self.engine,
                &mut self.client,
                self.current.text(),
                paint.node,
                minik_apps::image::Size {
                    width: self.width.max(1) as u32,
                    height: self.viewport_height.max(1) as u32,
                },
                self.device_scale,
                raster_pages[slot] * (os::PAGE_SIZE / 4),
            ) {
                Ok(update) => changed |= update,
                Err(error) => {
                    self.images.failed = self.images.failed.saturating_add(1);
                    os::eprintln!("browser: image request node {}: {}", paint.node, error)
                }
            }
        }
        if changed {
            self.relayout_with_fonts(fetch_fonts);
        }
        os::println!(
            "browser: images decoded={} failed={}",
            self.images.loaded,
            self.images.failed
        );
    }
    fn load_stylesheets(&mut self) {
        self.engine.rule_count = 0;
        self.engine.font_face_count = 0;
        self.engine.font_face_error = None;
        self.engine.css_ignored = 0;
        self.stylesheet_loaded = 0;
        self.stylesheet_failures = 0;
        self.stylesheet_error = None;
        self.stylesheet_http_error = None;
        self.stylesheet_mime_error = false;
        self.stylesheet_request_limit = false;
        let mut requests = 0;
        for index in 1..self.engine.count {
            let node = self.engine.nodes[index];
            if node.stylesheet {
                match engine::screen_media_matches(
                    self.engine.text(node.image.media),
                    self.width,
                    self.viewport_height,
                ) {
                    Some(true) => {}
                    Some(false) => continue,
                    None => {
                        self.engine.css_ignored += 1;
                        os::eprintln!("browser: unsupported stylesheet media condition");
                        continue;
                    }
                }
            }
            if self.engine.text(node.tag) == "style" {
                if !node.stylesheet {
                    self.engine.css_ignored += 1;
                    continue;
                }
                os::request::phase(8);
                if let Err(error) = self.engine.stylesheet(node.text) {
                    self.stylesheet_error.get_or_insert(error);
                    self.stylesheet_failures += 1;
                    os::eprintln!("browser: inline CSS {}", error);
                }
                continue;
            }
            if self.engine.text(node.tag) != "link" || !node.stylesheet {
                continue;
            }
            requests += 1;
            let fetched = (|| -> Result<(), os::http::Error> {
                if requests > self.stylesheet_requests {
                    self.stylesheet_request_limit = true;
                    return Err(os::http::Error::Limit);
                }
                if node.href.len == 0 {
                    return Err(os::http::Error::Limit);
                }
                let base = os::http::Url::parse(self.current.text())?;
                let target = base.resolve(self.engine.text(node.href))?;
                let mut address = Buffer::<URL>::default();
                write!(address, "{}", target)?;
                if self.current.text().starts_with("https:")
                    && !address.text().starts_with("https:")
                {
                    return Err(os::http::Error::Downgrade);
                }
                let allowed = self.permits_referrer();
                let mut staging = if self.frame_limit > 512 {
                    Some(StylesheetStore::new()?)
                } else {
                    None
                };
                let response = match &mut staging {
                    Some(staging) => self.client.get_resource_into(
                        address.text(),
                        allowed.then(|| self.current.text()),
                        staging.bytes(),
                    )?,
                    None => self.client.get_resource(
                        address.text(),
                        allowed.then(|| self.current.text()),
                    )?,
                };
                os::request::phase(8);
                if !(200..300).contains(&response.status) {
                    return Err(os::http::Error::Status(response.status));
                }
                let css = response.headers().split(|&b| b == b'\n').any(|header| {
                    header
                        .split(|&b| b == b':')
                        .next()
                        .is_some_and(|key| key.eq_ignore_ascii_case(b"content-type"))
                        && header.iter().position(|&b| b == b':').is_some_and(|colon| {
                            header[colon + 1..]
                                .split(|&b| b == b';')
                                .next()
                                .is_some_and(|mime| {
                                    mime.trim_ascii().eq_ignore_ascii_case(b"text/css")
                                })
                        })
                });
                if !css {
                    self.stylesheet_mime_error = true;
                    return Err(os::http::Error::Encoding);
                }
                self.referrer_allowed &= !no_referrer(response.headers());
                let mut font_base = Buffer::<URL>::default();
                write!(font_base, "{}", response.url)?;
                match self
                    .engine
                    .external_stylesheet_with_base(response.body(), font_base.text())
                {
                    Ok(()) => {
                        self.stylesheet_loaded += 1;
                        self.engine.external_omitted =
                            self.engine.external_omitted.saturating_sub(1);
                    }
                    Err(error) => {
                        self.stylesheet_error.get_or_insert(error);
                        self.stylesheet_failures += 1;
                        os::eprintln!("browser: CSS node {}: {}", index, error);
                    }
                }
                Ok(())
            })();
            if let Err(error) = fetched {
                self.stylesheet_http_error.get_or_insert(error);
                self.stylesheet_failures += 1;
                os::eprintln!("browser: CSS node {}: {}", index, error);
            }
        }
        os::println!(
            "browser: styles loaded={} failed={} rules={} nodes={}/{}",
            self.stylesheet_loaded,
            self.stylesheet_failures,
            self.engine.rule_count,
            self.engine.count,
            self.engine.nodes.len()
        );
    }
    fn navigate(&mut self, target: &str) -> Result<(), Error> {
        if self.depth == HISTORY && !self.current.bytes().is_empty() {
            self.status.clear();
            self.status
                .write_str("HISTORY FULL (16); GO BACK BEFORE NAVIGATING")?;
            return Ok(());
        }
        let mut previous = Buffer::<URL>::default();
        previous.write_str(self.current.text())?;
        let (scroll, horizontal, selected) = (self.scroll, self.engine.scroll_x, self.selected);
        self.load(target)?;
        if !previous.bytes().is_empty() {
            let i = self.depth;
            self.history[i * URL..i * URL + previous.bytes().len()]
                .copy_from_slice(previous.bytes());
            self.lengths[i] = previous.bytes().len();
            self.scrolls[i] = scroll;
            self.horizontal_scrolls[i] = horizontal;
            self.selections[i] = selected;
            self.depth += 1;
        }
        Ok(())
    }
    pub fn initial(&mut self, url: &str) {
        let r = self.load(url);
        self.report(r);
    }
    fn sync_clock(vm: &mut engine::js::Vm<'_>) -> Result<(), ScriptLoadError> {
        let now = os::monotonic_ms().map_err(ScriptLoadError::Clock)?;
        let now = u32::try_from(now).map_err(|_| {
            ScriptLoadError::Source(engine::Error::JavaScript(engine::js::Error::Arithmetic))
        })?;
        vm.set_clock(now)
            .map_err(|e| ScriptLoadError::Source(engine::Error::JavaScript(e)))
    }
    pub fn tick(&mut self, now: u64) -> bool {
        if self.code == 0 {
            return false;
        }
        let now = match u32::try_from(now)
            .map_err(|_| engine::js::Error::Arithmetic)
            .and_then(|now| self.vm.set_clock(now).map(|_| now))
        {
            Ok(now) => now,
            Err(error) => {
                if self.engine.script_error == Some(error) {
                    return false;
                }
                self.engine.script_error = Some(error);
                os::eprintln!("browser: JS clock {}", error);
                if !self.editing {
                    self.compatibility();
                }
                self.report(Ok(()));
                return true;
            }
        };
        if !self.vm.ready_turn() {
            return false;
        }
        if let Err(error) = self.vm.pump(&mut self.engine, now) {
            self.engine.script_error = Some(error);
            os::eprintln!("browser: JS event-loop {}", error);
        }
        self.relayout();
        if !self.editing {
            self.compatibility();
        }
        let result = os::http::Url::parse(self.current.text())
            .map(|base| self.rebuild_links(&base))
            .map_err(Error::from);
        self.report(result);
        self.memory_snapshot();
        true
    }
    fn report(&mut self, result: Result<(), Error>) {
        if let Err(e) = result {
            self.status.clear();
            write!(self.status, "ERROR (PAGE UNCHANGED): {}", e).expect("bounded diagnostic");
            os::eprintln!("browser: {}", e);
        }
        if !self.editing {
            self.refresh_images();
        }
        os::println!("browser: state HTTP={} nodes={} paints={} links={} scroll={} document={} viewport={} selected={} history={} edit={} status={}",
            self.code,self.engine.count,self.engine.paint_count,self.links,self.scroll,self.engine.height,self.viewport_height,self.selected,self.depth,self.editing,self.status.text());
    }
    fn activate(&mut self, id: u16) -> Result<(), Error> {
        os::request::phase(9);
        Self::sync_clock(&mut self.vm).map_err(Error::Clock)?;
        let n = self.engine.nodes[id as usize];
        let result = if n.handler.len > 0 && (n.callback == NONE || n.callback == NONE - 1) {
            self.vm
                .run_user_script(&mut self.engine, n.handler)
                .and_then(|_| self.vm.callback_event(&mut self.engine, NONE, id))
        } else {
            self.vm.callback_event(&mut self.engine, n.callback, id)
        };
        let failed = result.is_err();
        let cancelled = matches!(result, Ok(true));
        if let Err(e) = result {
            self.engine.script_error = Some(e);
            os::eprintln!("browser: JS {}", e);
        }
        self.relayout();
        self.refresh_images();
        self.compatibility();
        let base = os::http::Url::parse(self.current.text())?;
        self.rebuild_links(&base);
        let current = self.engine.nodes[id as usize];
        if !failed && !cancelled && self.engine.text(current.tag) == "a" && current.href.len > 0 {
            let target = base.resolve(self.engine.text(current.href))?;
            let mut url = Buffer::<URL>::default();
            write!(url, "{}", target)?;
            return self.navigate(url.text());
        }
        Ok(())
    }
    pub fn click(&mut self, x: i32, y: i32, r: Rect) -> bool {
        if y >= r.y + 48 && y < r.y + 72 {
            if x >= r.x + 12 && x < r.x + 44 {
                return !self.editing && self.key(0, b"b");
            }
            if x >= r.x + 50 && x < r.x + 82 {
                return !self.editing && self.key(0, b"r");
            }
            if x >= r.x + 90 && x < r.x + r.w - 12 {
                return self.key(0, &[12]);
            }
        }
        let page = Self::page_rect(r);
        if self.editing || !page.contains(x, y) {
            return false;
        }
        if let Some(id) = self
            .engine
            .hit_scrolled(x - page.x, y - page.y, self.scroll)
        {
            if let Some(i) = self.link_nodes[..self.links].iter().position(|&n| n == id) {
                self.selected = i;
            }
            let result = self.activate(id);
            self.report(result);
            return true;
        }
        false
    }
    pub fn click_will_load(&self, x: i32, y: i32, r: Rect) -> bool {
        if self.editing {
            return false;
        }
        if y >= r.y + 48 && y < r.y + 72 {
            return (x >= r.x + 12 && x < r.x + 44 && self.depth > 0)
                || (x >= r.x + 50 && x < r.x + 82 && !self.current.bytes().is_empty());
        }
        let page = Self::page_rect(r);
        page.contains(x, y)
            && self
                .engine
                .hit_scrolled(x - page.x, y - page.y, self.scroll)
                .is_some_and(|id| self.engine.nodes[id as usize].href.len > 0)
    }
    pub fn key(&mut self, code: u64, bytes: &[u8]) -> bool {
        if code & 128 != 0 {
            return false;
        }
        if bytes.is_empty() && (self.editing || !matches!(code, 0x148 | 0x150 | 0x149 | 0x151 | 0x14b | 0x14d)) {
            return false;
        }
        let old_scroll = (self.scroll, self.engine.scroll_x);
        let result = self.handle(code, bytes);
        if result.is_ok() && !self.editing && (self.scroll, self.engine.scroll_x) != old_scroll {
            self.refresh_images();
            self.compatibility();
        }
        self.report(result);
        true
    }
    pub fn address_edit(&self, bytes: &[u8]) -> bool {
        self.editing
            && self.address.bytes().len() < URL
            && matches!(bytes, [8] | [127] | [32..=126])
    }
    fn handle(&mut self, code: u64, bytes: &[u8]) -> Result<(), Error> {
        if bytes == [12] {
            self.address.clear();
            self.editing = true;
            self.status.clear();
            self.status
                .write_str("ENTER: FETCH; ESC: CANCEL; URL LIMIT 1100 BYTES")?;
        } else if self.editing {
            match bytes {
                [27] => {
                    self.editing = false;
                    self.address.clear();
                    self.address.write_str(self.current.text())?;
                    self.status.clear();
                    self.status.write_str("URL EDIT CANCELLED")?;
                }
                [13] => {
                    let mut target = Buffer::<URL>::default();
                    target.write_str(self.address.text())?;
                    return self.navigate(target.text());
                }
                [8] | [127] => {
                    let mut short = Buffer::<URL>::default();
                    short.write_str(
                        &self.address.text()[..self.address.bytes().len().saturating_sub(1)],
                    )?;
                    self.address = short;
                }
                [b] if (32..=126).contains(b) => self
                    .address
                    .write_char(char::from(*b))
                    .map_err(|_| Error::Address)?,
                _ => {}
            }
        } else {
            match code {
                0x148 | 0x150 => self.select(code == 0x150),
                0x149 | 0x151 => self.scroll_by(code == 0x151, self.viewport_height),
                0x14b | 0x14d => self.engine.set_scroll_x(
                    self.engine.scroll_x + if code == 0x14d { 18 } else { -18 }),
                _ => match bytes {
                    [9] => self.select(true),
                    [b'j'] | [b'k'] => self.select(bytes == b"j"),
                    [b'd'] | [b'u'] => self.scroll_by(bytes == b"d", 18),
                    [b'h'] | [b'l'] => self.engine.set_scroll_x(
                        self.engine.scroll_x + if bytes == b"l" { 18 } else { -18 }),
                    [13] if self.links > 0 => return self.activate(self.link_nodes[self.selected]),
                    [b'b'] | [8] | [127] => {
                        if self.depth == 0 {
                            self.status.clear();
                            self.status.write_str("NO PREVIOUS PAGE")?;
                        } else {
                            let i = self.depth - 1;
                            let mut target = Buffer::<URL>::default();
                            target.write_str(
                                core::str::from_utf8(
                                    &self.history[i * URL..i * URL + self.lengths[i]],
                                )
                                .expect("history URL"),
                            )?;
                            self.load(target.text())?;
                            self.depth = i;
                            self.scroll = self.scrolls[i]
                                .min((self.engine.height - self.viewport_height).max(0));
                            self.engine.set_scroll_x(self.horizontal_scrolls[i]);
                            self.selected = self.selections[i].min(self.links.saturating_sub(1));
                        }
                    }
                    [b'r'] if !self.current.bytes().is_empty() => {
                        let mut url = Buffer::<URL>::default();
                        url.write_str(self.current.text())?;
                        return self.load(url.text());
                    }
                    _ => {}
                },
            }
        }
        Ok(())
    }
    fn scroll_by(&mut self, down: bool, amount: i32) {
        self.scroll = if down {
            self.scroll.saturating_add(amount)
        } else {
            self.scroll.saturating_sub(amount)
        }
        .clamp(0, (self.engine.height - self.viewport_height).max(0));
    }
    fn select(&mut self, down: bool) {
        self.selected = if down {
            self.selected.saturating_add(1)
        } else {
            self.selected.saturating_sub(1)
        }
        .min(self.links.saturating_sub(1));
        if self.links > 0 {
            let mut node = self.link_nodes[self.selected];
            for _ in 0..32 {
                if node == engine::NONE {
                    break;
                }
                if self.engine.nodes[node as usize].style.position == 3 {
                    return;
                }
                node = self.engine.nodes[node as usize].parent;
            }
            let r = self.engine.nodes[self.link_nodes[self.selected] as usize].bounds;
            if r.x < self.engine.scroll_x || r.x + r.w > self.engine.scroll_x + self.width {
                self.engine.set_scroll_x(r.x - self.width / 2);
            }
            if r.y < self.scroll || r.y + r.h > self.scroll + self.viewport_height {
                self.scroll = (r.y - self.viewport_height / 2)
                    .clamp(0, (self.engine.height - self.viewport_height).max(0));
            }
        }
    }
    pub fn will_load(&self, bytes: &[u8]) -> bool {
        let room = self.depth < HISTORY || self.current.bytes().is_empty();
        if self.editing {
            return bytes == [13] && room;
        }
        match bytes {
            [13] => self.links > 0 && self.link_has_target[self.selected] && room,
            [b'r'] => !self.current.bytes().is_empty(),
            [b'b'] | [8] | [127] => self.depth > 0,
            _ => false,
        }
    }
    pub fn loading(&mut self) {
        self.status.clear();
        self.status
            .write_str("LOADING: SYNCHRONOUS HTTP/TLS; INPUT/WM PAUSED UNTIL RETURN")
            .expect("bounded");
    }
    pub fn input_loss(&mut self) {
        self.status.clear();
        self.status
            .write_str("PS/2 INPUT LOST; MODIFIERS RESET; RETRY INPUT")
            .expect("bounded");
    }
    fn page_rect(r: Rect) -> Rect {
        let top = ui::TITLE + 36;
        Rect {
            x: r.x + 12,
            y: r.y + top,
            w: (r.w - 24).max(16),
            h: (r.h - top - 78).max(16),
        }
    }
    pub fn draw(&self, row: &mut Row<'_>, r: Rect, active: bool) {
        let x = r.x + 12;
        let y = r.y + ui::TITLE + 8;
        let columns = ((r.w - 132) / 8).max(1) as usize;
        let offset = self.address.bytes().len().saturating_sub(columns);
        row.rounded(Rect { x, y, w: 32, h: 24 }, 6, 0xd1dce5, 255);
        row.text(x + 10, y + 1, "<", 0x153448);
        row.rounded(
            Rect {
                x: x + 38,
                y,
                w: 32,
                h: 24,
            },
            6,
            0xd1dce5,
            255,
        );
        row.text(x + 47, y + 1, "R", 0x153448);
        row.rounded(
            Rect {
                x: x + 78,
                y,
                w: r.w - 104,
                h: 24,
            },
            10,
            0xffffff,
            255,
        );
        row.sized_text(x + 88, y + 4, &self.address.text()[offset..], 0x153448, 12);
        let page = Self::page_rect(r);
        row.rect(page, 0xffffff);
        if row.y >= page.y && row.y < page.y + page.h {
            let left = row.x.max(page.x * row.scale);
            let right = (row.x + row.pixels.len() as i32).min((page.x + page.w) * row.scale);
            if left < right {
                let begin = (left - row.x) as usize;
                let end = (right - row.x) as usize;
                let clipped = Row {
                    x: left,
                    y: row.y,
                    physical_y: row.physical_y,
                    scale: row.scale,
                    large_font: row.large_font,
                    inter2: row.inter2,
                    pixels: &mut row.pixels[begin..end],
                };
                for (paint_index, p) in self.engine.paints[..self.engine.paint_count].iter().enumerate() {
                    let mut left = clipped.x;
                    let mut right = clipped.x + clipped.pixels.len() as i32;
                    if let Some(clip) = self.engine.paint_clip(p, self.scroll) {
                        let top = page.y + clip.y;
                        if clipped.y < top || clipped.y >= top + clip.h {
                            continue;
                        }
                        left = left.max((page.x + clip.x) * clipped.scale);
                        right = right.min((page.x + clip.x + clip.w) * clipped.scale);
                    }
                    if left >= right {
                        continue;
                    }
                    let begin = (left - clipped.x) as usize;
                    let end = (right - clipped.x) as usize;
                    let mut clipped = Row {
                        x: left,
                        y: clipped.y,
                        physical_y: clipped.physical_y,
                        scale: clipped.scale,
                        large_font: clipped.large_font,
                        inter2: clipped.inter2,
                        pixels: &mut clipped.pixels[begin..end],
                    };
                    let rect = Rect {
                        x: page.x + p.rect.x - if p.fixed { 0 } else { self.engine.scroll_x },
                        y: page.y + p.rect.y - if p.fixed { 0 } else { self.scroll },
                        w: p.rect.w,
                        h: p.rect.h,
                    };
                    let selected = self.links > 0 && p.node == self.link_nodes[self.selected];
                    if p.image {
                        let Some((left, right)) = clipped.rounded_span(rect, i32::from(p.radius))
                        else {
                            continue;
                        };
                        let left = (left * clipped.scale).max(clipped.x);
                        let right =
                            (right * clipped.scale).min(clipped.x + clipped.pixels.len() as i32);
                        if left >= right {
                            continue;
                        }
                        let begin = (left - clipped.x) as usize;
                        let end = (right - clipped.x) as usize;
                        let mut image_row = Row {
                            x: left,
                            y: clipped.y,
                            physical_y: clipped.physical_y,
                            scale: clipped.scale,
                            large_font: clipped.large_font,
                            inter2: clipped.inter2,
                            pixels: &mut clipped.pixels[begin..end],
                        };
                        self.images.draw(
                            &mut image_row,
                            rect,
                            p.node,
                            self.engine.nodes[p.node as usize].style.object_fit,
                        );
                    } else if p.font == 0 {
                        if p.stroke > 0 {
                            clipped.rounded_border(
                                rect,
                                i32::from(p.radius),
                                i32::from(p.stroke),
                                p.color,
                                p.alpha,
                            );
                        } else {
                            clipped.rounded(rect, i32::from(p.radius), p.color, p.alpha);
                        }
                    } else if p.alpha != 0 {
                        if selected {
                            clipped.rect(rect, if active { 0x167b80 } else { 0x435d70 });
                        }
                        let color = if selected { 0xffffff } else { p.color };
                        let id = if p.text_node == engine::NONE {
                            p.owner
                        } else {
                            p.text_node
                        };
                        let mut style = self.engine.nodes[id as usize].style;
                        style.font = p.font;
                        self.fonts.borrow_mut().draw(
                            &mut clipped,
                            rect,
                            self.engine.text(p.text),
                            style,
                            self.engine.text(style.font_family),
                            color,
                            paint_index,
                        );
                    }
                }
            }
        }
        let bottom = page.y + page.h + 6;
        for (i, chunk) in self.status.bytes().chunks(columns).take(4).enumerate() {
            row.small_text(
                x,
                bottom + i as i32 * 9,
                core::str::from_utf8(chunk).expect("ASCII status"),
                0xb00000,
            );
        }
        let mut info = Buffer::<128>::default();
        write!(
            info,
            "HTTP {} SCROLL {}/{} X {}/{} LINK {}/{} BACK {}/16",
            self.code,
            self.scroll,
            self.engine.height,
            self.engine.scroll_x,
            self.engine.content_width,
            usize::from(self.links > 0) * (self.selected + 1),
            self.links,
            self.depth
        )
        .expect("bounded");
        row.small_text(x, r.y + r.h - 22, info.text(), 0x153448);
        row.small_text(
            x,
            r.y + r.h - 12,
            "OWN ENGINE: JPEG/PNG/SVG SUBSET; NO FORMS/WEBGL; BOUNDED JS",
            0x153448,
        );
    }
}
