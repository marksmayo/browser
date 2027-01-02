//! A loaded document: fetch, parse, style, layout and paint.

use crate::css::{parse_stylesheet, Color, Stylesheet, Val};
use crate::dom::{Dom, NodeId};
use crate::font::Fonts;
use crate::layout::{self, Builder, Image, LBox, Lay};
use crate::net::{decode_text, Net};
use crate::paint::{Canvas, Painter};
use crate::style::{self, StyleTree};
use crate::map::HashMap;
use std::rc::Rc;
use std::time::Instant;
use url::Url;

type OldStyles = (Vec<Option<Rc<style::Style>>>, HashMap<NodeId, Rc<style::Style>>, HashMap<NodeId, Rc<style::Style>>);

#[derive(Default, Clone, Copy)]
pub struct Timing {
    pub fetch_ms: f64,
    pub parse_ms: f64,
    pub style_ms: f64,
    pub layout_ms: f64,
    pub paint_ms: f64,
    pub script_ms: f64,
}

pub struct Page {
    pub url: Url,
    pub base: Url,
    pub dom: Dom,
    pub title: String,
    /// What the server answered with, and why there was no answer.
    pub status: u16,
    pub failed: Option<String>,
    /// The browser made it in place of what is at its address: the PDF viewer, word of an error.
    own: bool,
    pub sheets: Vec<Rc<Stylesheet>>,
    pub images: Rc<HashMap<NodeId, Rc<Image>>>,
    pub bg_images: HashMap<String, Option<Rc<Image>>>,
    pub styles: Option<StyleTree>,
    pub root: Option<LBox>,
    pub height: f32,
    pub canvas_bg: Color,
    /// What the page itself has for that, which may let through what is behind the frame it is in; and is it dark?
    pub(crate) own_bg: (Color, bool),
    pub timing: Timing,
    laid_out_for: (f32, f32),
    /// The script engine of a page that stays alive in a window.
    pub(crate) js: Option<crate::js::Js>,
    /// What the frames show, by element.
    pub(crate) frames: HashMap<NodeId, crate::frames::Shown>,
    pub(crate) frames_stale: bool,
    /// It has been put together once.
    built: bool,
    /// Linked stylesheets by URL, for the same reason.
    sheet_cache: HashMap<String, Vec<Rc<Stylesheet>>>,
    /// The window the sheets were gathered for, if a `media` attribute had a say in which.
    media_attrs: Option<(f32, f32)>,
    /// Styles added by extensions.
    ext_sheets: Vec<Rc<Stylesheet>>,
    /// The shadow trees, each with the sheets it brings.
    scopes: Vec<(crate::dom::NodeId, Vec<Rc<Stylesheet>>)>,
    /// Scroll position and viewport last reported to scripts.
    told: (f32, f32, f32),
    /// Scroll position and viewport as the window has them.
    pub view: (f32, f32, f32),
    /// Where a script asked the window to go.
    pub pending_nav: Option<crate::forms::Request>,
    /// It is what a server answered to a form that was sent to it.
    pub posted: bool,
    /// What links marked `download` asked to have kept: the address, and the name to keep it under.
    pub pending_keep: Vec<(Url, String)>,
    /// Where a script asked the window to scroll.
    pub pending_scroll: Option<f32>,
    /// A move through the window's history that a script asked for.
    pub pending_history: Option<i32>,
    /// The address changed without a load (pushState): the window should show the new one.
    pub url_changed: bool,
    /// The page looks different from when it was last painted.
    pub repaint: bool,
    /// When the moving pictures last drawn next change, by the page's clock.
    pub(crate) reel: Option<f64>,
    /// What is looked for in the page, and which of the places it shows at is the one in hand.
    pub(crate) sought: Option<crate::find::Sought>,
    pub(crate) hunt: Option<crate::find::Hunt>,
    /// What is marked in the page, and what that was worked out from.
    #[allow(clippy::type_complexity)]
    pub(crate) marked: Option<((crate::select::Chosen, Vec<(NodeId, *const LBox, u32)>, u64, u64, (Option<NodeId>, (u64, bool))), Rc<crate::select::Marks>)>,
    /// `styles` is up to date with the document; only the layout has to be redone.
    pub(crate) styled: bool,
    engine: Option<style::Engine>,
    /// Animations under way, while there is no engine to hold them.
    clock: crate::anim::Clock,
    /// The page is shown in a window: time passes in it.
    pub lives: bool,
    pub(crate) born: Instant,
    /// How far the page's clock runs ahead of the time since then: tests move it on.
    pub(crate) ahead: std::time::Duration,
    /// The clock stands but for what tests add to it, however long the machine takes.
    #[cfg(test)]
    pub(crate) still: bool,
    pub input: crate::interact::Input,
    /// The user is to be asked for files, for this input.
    pub pending_ask: Option<crate::files::Ask>,
    pub(crate) choosing: Option<NodeId>,
    /// Files and folders that were dropped at a place, which wait for the user to agree.
    pub pending_folders: Option<((f32, f32), Vec<std::path::PathBuf>)>,
    /// What files are held over.
    pub(crate) dragged: Option<NodeId>,
}

/// A picture to load: its element, address, density and whether to ask with CORS.
type Picture = (NodeId, Url, f32, Option<crate::net::Credentials>);

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// Decode a PNG, JPEG, WebP or GIF (every frame of a moving one) to RGBA.
pub fn decode_image(bytes: &[u8]) -> Option<Image> {
    if bytes.first().is_some_and(|b| *b == b'<' || *b == 0xEF || b.is_ascii_whitespace()) && crate::svg::sniff(bytes) {
        return crate::svg::render_file(bytes);
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        let options = zune_jpeg::zune_core::options::DecoderOptions::default().jpeg_set_out_colorspace(zune_jpeg::zune_core::colorspace::ColorSpace::RGBA);
        let mut decoder = zune_jpeg::JpegDecoder::new_with_options(std::io::Cursor::new(bytes), options);
        let rgba = decoder.decode().ok()?;
        let info = decoder.info()?;
        return Some(Image::new(info.width as u32, info.height as u32, rgba));
    }
    if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        let mut decoder = image_webp::WebPDecoder::new(std::io::Cursor::new(bytes)).ok()?;
        let (w, h) = decoder.dimensions();
        let mut buf = vec![0u8; decoder.output_buffer_size()?];
        decoder.read_image(&mut buf).ok()?;
        let rgba = if decoder.has_alpha() { buf } else { buf.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect() };
        return Some(Image::new(w, h, rgba));
    }
    if bytes.starts_with(b"GIF8") {
        let mut options = gif::DecodeOptions::new();
        options.set_color_output(gif::ColorOutput::RGBA);
        let mut decoder = options.read_info(std::io::Cursor::new(bytes)).ok()?;
        // The canvas may be as much as 65,535 each way, whatever the frames are: sizes are reckoned
        // where they cannot overflow, and a canvas that would not fit in the room for frames is not drawn.
        const ROOM: usize = 256 << 20;
        let (w, h) = (decoder.width() as usize, decoder.height() as usize);
        if w == 0 || h == 0 || w * h * 4 > ROOM {
            return None;
        }
        // Each frame is drawn over what the one before left, and may cover only part of the canvas.
        let mut rgba = vec![0u8; w * h * 4];
        let mut frames: Vec<(f64, Image)> = Vec::new();
        let mut end = 0.0;
        // No more frames are kept than fit in this many bytes.
        let room = ROOM / rgba.len();
        while let Ok(Some(frame)) = decoder.read_next_frame() {
            let (fw, fh, left, top) = (frame.width as usize, frame.height as usize, frame.left as usize, frame.top as usize);
            let before = matches!(frame.dispose, gif::DisposalMethod::Previous).then(|| rgba.clone());
            let (cols, rows) = (fw.min(w.saturating_sub(left)), fh.min(h.saturating_sub(top)));
            for row in 0..rows {
                for col in 0..cols {
                    let src = (row * fw + col) * 4;
                    if frame.buffer[src + 3] != 0 {
                        let dst = ((top + row) * w + left + col) * 4;
                        rgba[dst..dst + 4].copy_from_slice(&frame.buffer[src..src + 4]);
                    }
                }
            }
            // Delays too short to be meant are a tenth of a second, as everywhere.
            end += if frame.delay <= 1 { 100.0 } else { frame.delay as f64 * 10.0 };
            frames.push((end, Image::new(w as u32, h as u32, rgba.clone())));
            match frame.dispose {
                gif::DisposalMethod::Background => {
                    for row in 0..rows {
                        let dst = ((top + row) * w + left) * 4;
                        rgba[dst..dst + cols * 4].fill(0);
                    }
                }
                gif::DisposalMethod::Previous => rgba = before.unwrap_or(rgba),
                _ => {}
            }
            if frames.len() >= room {
                break;
            }
        }
        let plays = match decoder.repeat() {
            gif::Repeat::Infinite => None,
            gif::Repeat::Finite(n) => Some(n as u32 + 1),
        };
        let mut img = Image::new(w as u32, h as u32, frames.first()?.1.rgba.clone());
        if frames.len() > 1 {
            img.film = Some(layout::Film { frames, plays });
        }
        return Some(img);
    }
    if !bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return None;
    }
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let n = (info.width * info.height) as usize;
    let mut rgba = Vec::with_capacity(n * 4);
    match info.color_type {
        png::ColorType::Rgba => rgba.extend_from_slice(&buf[..n * 4]),
        png::ColorType::Rgb => {
            for p in buf[..n * 3].chunks_exact(3) {
                rgba.extend_from_slice(&[p[0], p[1], p[2], 255]);
            }
        }
        png::ColorType::Grayscale => {
            for &g in &buf[..n] {
                rgba.extend_from_slice(&[g, g, g, 255]);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for p in buf[..n * 2].chunks_exact(2) {
                rgba.extend_from_slice(&[p[0], p[0], p[0], p[1]]);
            }
        }
        _ => return None,
    }
    Some(Image::new(info.width, info.height, rgba))
}

impl Page {
    pub fn load(url: &Url, net: &mut Net, fonts: &mut Fonts, vw: f32, vh: f32) -> Page {
        Page::fetch(url, net, fonts, vw, vh, false, false).ok().expect("a page is built when there is none to stay on")
    }

    /// Go somewhere from a page that is on show. What is there may be a file to keep and not a
    /// page: then it is kept, nothing of the page on show is touched, and the file is the answer.
    /// Nor is anything touched if the load is stopped before there is an answer: then there is none here.
    pub fn follow(url: &Url, net: &mut Net, fonts: &mut Fonts, vw: f32, vh: f32, live: bool) -> Result<Page, Option<crate::downloads::Kept>> {
        Page::fetch(url, net, fonts, vw, vh, live, true)
    }

    /// Load a page for a window: its scripts stay alive and `pump` keeps their timers running.
    pub fn load_live(url: &Url, net: &mut Net, fonts: &mut Fonts, vw: f32, vh: f32) -> Page {
        Page::fetch(url, net, fonts, vw, vh, true, false).ok().expect("a page is built when there is none to stay on")
    }

    fn fetch(url: &Url, net: &mut Net, fonts: &mut Fonts, vw: f32, vh: f32, live: bool, stay: bool) -> Result<Page, Option<crate::downloads::Kept>> {
        let t = Instant::now();
        let from = net.page.take();
        // Who goes somewhere from a page that is in no frame is the user.
        net.opaque &= crate::apart::framed();
        // What is fetched already, or lies on the disk, is not worth another thread.
        let far = matches!(url.scheme(), "http" | "https") && !net.warm.contains_key(url.as_str());
        net.into = if far { crate::downloads::instead(url, net, from.as_ref()) } else { None };
        let got = if far { crate::js::meanwhile(|| net.fetch(url)) } else { net.fetch(url) };
        net.into = None;
        crate::downloads::went();
        if got.is_err() && stay && crate::halt::over() {
            net.page = from;
            return Err(None);
        }
        // A document may refuse to be shown in a frame of somebody else's page: then nothing is shown there.
        let got = match got {
            Ok(r) if !crate::apart::may_show(&r.headers, &r.url) => Ok(crate::net::Resource { bytes: Vec::new(), content_type: "text/html".into(), headers: Vec::new(), ..r }),
            other => other,
        };
        let (status, failed) = match &got {
            Ok(r) => (r.status, None),
            Err(e) => (0, Some(e.clone())),
        };
        net.sender = None;
        // A frame that may not keep files, or a tab that one opened, stays where it is.
        let barred = crate::sandbox::given().has(crate::sandbox::Flags::DOWNLOADS) && got.as_ref().is_ok_and(crate::downloads::wanted);
        if stay && barred {
            net.page = from;
            return Err(Some(crate::downloads::Kept::not()));
        }
        // With none to stay at there is nothing to show.
        let got = match got {
            Ok(r) if barred => Ok(crate::net::Resource { bytes: Vec::new(), content_type: "text/html".into(), headers: Vec::new(), ..r }),
            other => other,
        };
        // A file to keep is no page: where there is one on show, it stays.
        let kept = got.as_ref().ok().and_then(|r| crate::downloads::landed(r, !live));
        if let (Some(Ok(k)), true) = (&kept, stay) {
            net.page = from;
            return Err(Some(k.clone()));
        }
        // A PDF is shown by the viewer built in: a page of the browser's own making, which the
        // policy sent with the file was not written for.
        let pdf = kept.is_none() && got.as_ref().is_ok_and(crate::pdf::view::shows);
        // Its scripts would not run in a sandbox, and Chrome shows none there either.
        let boxed = pdf && crate::sandbox::given() != Default::default();
        let own = pdf || kept.is_some() || got.is_err();
        let headers: &[(String, String)] = got.as_ref().ok().filter(|_| !pdf).map_or(&[], |r| &r.headers);
        crate::csp::arriving(headers);
        crate::policy::arriving(headers);
        crate::service::arriving(got.as_ref().ok());
        // What the page's own requests tell of it, if its server says.
        let last = net.refer;
        net.refer = got.as_ref().ok().and_then(|r| r.headers.iter().rev().find(|h| h.0.eq_ignore_ascii_case("referrer-policy"))).and_then(|h| crate::net::Referrer::parse(&h.1)).unwrap_or_default();
        // What no server sent is held to what the one that made it is.
        if let Some((held, refer)) = crate::apart::handed_on(last).filter(|_| got.as_ref().is_ok_and(|r| matches!(r.url.scheme(), "about" | "data" | "blob")) && !pdf) {
            crate::csp::arriving_from(held);
            net.refer = refer;
        }
        // Of a page whose load was stopped half-way, the markup that came is all there is.
        crate::halt::set_short(got.as_ref().is_ok_and(|r| r.headers.iter().any(|h| h.0 == crate::net::CUT)));
        let mut xml = None;
        let (html, final_url) = match got {
            Ok(r) if kept.is_some() => match kept {
                Some(Ok(k)) => (crate::downloads::kept_page(&k), r.url),
                Some(Err(e)) => (crate::downloads::failed_page(&r.url, &e), r.url),
                None => unreachable!(),
            },
            Ok(r) if boxed => ("<!DOCTYPE html><title>PDF</title><p style='font-family:sans-serif'>A PDF is not shown in a frame with a sandbox.".into(), r.url),
            Ok(r) if pdf => (crate::pdf::view::page(&r, fonts), r.url),
            Ok(_) if url.as_str() == crate::downloads::page::ADDRESS => (crate::downloads::page::page(), url.clone()),
            // A picture gone to by itself is shown in a page made for it.
            Ok(r) if matches!(r.url.scheme(), "http" | "https" | "file") && r.content_type.to_ascii_lowercase().starts_with("image/") && !r.content_type.contains("svg") => (crate::downloads::picture_page(&r.url), r.url),
            Ok(_) if url.as_str() == "about:help" => (crate::brand::help_page(), url.clone()),
            Ok(_) if url.as_str() == "about:swish" => (crate::brand::about_page(), url.clone()),
            Ok(_) if url.as_str() == "about:extensions" => (crate::ext::page::page(), url.clone()),
            Ok(_) if url.as_str() == crate::settings::page::ADDRESS => (crate::settings::page::page(), url.clone()),
            Ok(_) if url.scheme() == "about" && url.path() == "bookmarks" => (crate::places::bookmarks_page(), url.clone()),
            Ok(_) if url.scheme() == "about" && url.path() == "apps" => (crate::apps::page(url.query(), crate::apps::home().as_deref(), |a| crate::apps::launch(&format!("--app={}", a.start))), url.clone()),
            Ok(_) if url.scheme() == "about" && url.path() == "history" => (crate::places::history_page(), url.clone()),
            Ok(r) if crate::xmldoc::is_xml(&r.content_type) => {
                xml = Some(r.bytes);
                (r.content_type, r.url)
            }
            Ok(r) => {
                let text = decode_text(&r.bytes, &r.content_type);
                if r.content_type.starts_with("text/plain") {
                    (format!("<!DOCTYPE html><pre>{}</pre>", text.replace('&', "&amp;").replace('<', "&lt;")), r.url)
                } else {
                    (text, r.url)
                }
            }
            // A page that was stopped before any of it came, in a tab that had none, is an empty one.
            Err(_) if crate::halt::over() => (String::new(), url.clone()),
            Err(e) => (
                format!(
                    "<!DOCTYPE html><title>Error</title><body style='font-family:sans-serif;margin:40px'><h1>This page can't be loaded</h1><p>{}</p><p style='color:gray'>{}</p>",
                    url.as_str().replace('<', "&lt;"),
                    e.replace('<', "&lt;")
                ),
                url.clone(),
            ),
        };
        let fetch_ms = ms(t);
        if far {
            crate::devtools::took("Fetching", url.as_str(), t);
        }
        if status != 0 {
            style::visit(from.as_ref(), &final_url);
        }
        let mut page = match xml {
            Some(bytes) => Page::build_with(&final_url, || crate::xmldoc::page(&bytes, &html), net, fonts, vw, vh, live),
            None => Page::build(&final_url, &html, net, fonts, vw, vh, live),
        };
        page.timing.fetch_ms += fetch_ms;
        (page.status, page.failed, page.own) = (status, failed, own);
        Ok(page)
    }

    pub fn from_html(url: &Url, html: &str, net: &mut Net, fonts: &mut Fonts, vw: f32, vh: f32) -> Page {
        net.refer = Default::default();
        Page::build(url, html, net, fonts, vw, vh, false)
    }

    /// As `from_html`, for a page that stays as a tab's does: its scripts are kept, to be run and asked things.
    pub fn live_from_html(url: &Url, html: &str, net: &mut Net, fonts: &mut Fonts, vw: f32, vh: f32) -> Page {
        net.refer = Default::default();
        Page::build(url, html, net, fonts, vw, vh, true)
    }

    pub(crate) fn build(url: &Url, html: &str, net: &mut Net, fonts: &mut Fonts, vw: f32, vh: f32, live: bool) -> Page {
        Page::build_with(url, || crate::html::parse(html), net, fonts, vw, vh, live)
    }

    /// Build a page of a document that is read here.
    pub(crate) fn build_with(url: &Url, read: impl FnOnce() -> Dom, net: &mut Net, fonts: &mut Fonts, vw: f32, vh: f32, live: bool) -> Page {
        let mut timing = Timing::default();
        crate::halt::arrive();
        fonts.new_page();
        crate::sandbox::new_page(url, net.top.as_ref(), crate::csp::arriving_sandbox());
        net.opaque = crate::sandbox::opaque();
        crate::policy::new_page(&crate::sandbox::origin(url));
        crate::apart::new_page(live);
        crate::loads::new_page();
        crate::canvas::new_page();
        crate::files::new_page();
        crate::pdf::view::new_page();
        crate::ext::page::new_page(url);
        crate::settings::page::new_page(url);
        crate::downloads::page::new_page(url);
        crate::idb::new_page();
        crate::service::new_page(url, net.top.as_ref());
        net.page = Some(url.clone());
        style::set_link_base(url);
        crate::css::set_media_viewport(vw, vh);
        let t = Instant::now();
        let mut dom = read();
        timing.parse_ms = ms(t);
        crate::devtools::took("Parsing", "", t);
        crate::csp::new_page(url);
        crate::csp::read_metas(&dom, Dom::ROOT);
        // <meta name=referrer> says the same as the header, for what is asked for after it.
        let metas = dom.descendants(Dom::ROOT).into_iter().filter_map(|n| dom.element(n)).filter(|e| e.tag == "meta" && e.attr("name").is_some_and(|n| n.eq_ignore_ascii_case("referrer")));
        if let Some(p) = metas.filter_map(|e| e.attr("content").and_then(crate::net::Referrer::parse)).last() {
            net.refer = p;
        }
        let injections = crate::ext::for_url(url);
        let mut ext_sheets = Vec::new();
        for inj in &injections {
            for css in &inj.css {
                load_sheet(css, url, net, &mut ext_sheets, 0);
            }
        }
        let (script_ms, js, scrolled) = run_scripts(&mut dom, url, net, fonts, vw, vh, live, &injections);
        timing.script_ms = script_ms;
        let mut page = Page {
            url: url.clone(),
            base: url.clone(),
            dom,
            title: String::new(),
            status: 200,
            failed: None,
            own: false,
            sheets: Vec::new(),
            images: Default::default(),
            frames: HashMap::default(),
            frames_stale: true,
            bg_images: HashMap::default(),
            styles: None,
            root: None,
            height: 0.0,
            canvas_bg: Color::WHITE,
            own_bg: (Color::TRANSPARENT, false),
            timing,
            laid_out_for: (0.0, 0.0),
            js,
            built: false,
            sheet_cache: HashMap::default(),
            media_attrs: None,
            ext_sheets,
            scopes: Vec::new(),
            told: (0.0, vw, vh),
            view: (0.0, vw, vh),
            pending_nav: None,
            posted: false,
            pending_keep: Vec::new(),
            pending_ask: None,
            choosing: None,
            pending_folders: None,
            dragged: None,
            pending_scroll: scrolled,
            pending_history: None,
            url_changed: false,
            repaint: true,
            reel: None,
            sought: None,
            hunt: None,
            marked: None,
            styled: false,
            engine: None,
            clock: Default::default(),
            lives: live,
            born: Instant::now(),
            ahead: std::time::Duration::ZERO,
            #[cfg(test)]
            still: false,
            input: Default::default(),
        };
        page.dom.ui.target = page.target();
        page.take_requests();
        page.collect(net, vw, vh);
        page.built = true;
        page.layout(net, fonts, vw, vh);
        page
    }

    fn take_requests(&mut self) {
        if let Some(js) = self.js.as_mut().filter(|_| self.lives) {
            if let Some(u) = js.nav.take() {
                self.pending_nav = Some(u);
            }
            self.pending_keep.append(&mut js.keeps);
            if let Some(y) = js.scroll_to.take() {
                self.pending_scroll = Some(y);
            }
            for n in std::mem::take(&mut js.parts) {
                let at = self.dom.scrolls.get(&n).copied().unwrap_or_default();
                self.repaint = true;
                if self.dom.top(n) != Dom::ROOT {
                    self.frames_stale = true;
                } else if let Some(r) = &mut self.root {
                    crate::scroll::to(r, n, at);
                }
            }
            if let Some(d) = js.history_go.take() {
                self.pending_history = Some(d);
            }
            if let Some(u) = js.url_change.take() {
                self.url = u;
                self.url_changed = true;
                self.dom.ui.target = self.target();
                self.unstyle();
                self.root = None;
            }
        }
    }

    /// Run the timers that have come due and tell scripts about scrolling and resizing. Returns
    /// whether the document changed (it then needs `layout` and a repaint) and how long until the
    /// next timer.
    pub fn pump(&mut self, net: &mut Net, fonts: &mut Fonts, scroll: f32, vw: f32, vh: f32) -> (bool, Option<std::time::Duration>) {
        self.far_news();
        let (came, seen) = crate::webfont::news(fonts);
        self.repaint |= seen;
        self.repaint |= self.slips_news();
        if came {
            self.root = None;
            self.frames_stale = true;
            if let Some(js) = &mut self.js {
                js.relayout();
            }
        }
        let soon = fonts.next_change();
        let Some(js) = self.js.as_mut().filter(|_| self.lives) else { return (came, soon) };
        let told = self.told;
        self.told = (scroll, vw, vh);
        self.view = self.told;
        let ui = self.dom.ui.clone();
        let (next, dirty) = js.enter(&mut self.dom, net, fonts, &self.url, (vw, vh), |js| {
            if (told.1, told.2) != (vw, vh) {
                js.input("resize", None, vw, vh, "", 0);
            }
            if told.0 != scroll {
                js.input("scroll", None, 0.0, scroll, "", 0);
            }
            js.pump()
        });
        self.repaint |= crate::canvas::take_changed();
        self.take_requests();
        let outer = self.js.as_ref().is_some_and(|js| js.outer);
        if dirty && outer {
            self.collect(net, vw, vh);
        } else {
            if dirty {
                self.frames_changed(net);
            }
            self.ui_changed(&ui);
        }
        let next = next.map(|d| std::time::Duration::from_secs_f64(d / 1000.0));
        (dirty || came, next.into_iter().chain(soon).min())
    }

    /// Deliver an input event ("click", "mousedown", "keydown", ...) to scripts. `at` is a point in
    /// document space. Returns whether the default action should go ahead, and whether the document changed.
    #[cfg(test)]
    pub fn input(&mut self, net: &mut Net, fonts: &mut Fonts, kind: &str, at: Option<(f32, f32)>, detail: &str, vw: f32, vh: f32) -> (bool, bool) {
        let (node, at) = at.and_then(|(x, y)| self.find(x, y)).map_or((None, at), |(n, p)| (Some(n), Some(p)));
        self.deliver(net, fonts, kind, node, at.unwrap_or((0.0, 0.0)), detail, vw, vh)
    }

    /// The same, for an event whose target is known.
    pub(crate) fn deliver(&mut self, net: &mut Net, fonts: &mut Fonts, kind: &str, node: Option<NodeId>, at: (f32, f32), detail: &str, vw: f32, vh: f32) -> (bool, bool) {
        let ui = self.dom.ui.clone();
        let mods = self.input.mods;
        // In a frame, places count from the frame's corner.
        let at = match node.filter(|&n| !self.dom.frames.is_empty() && self.dom.top(n) != Dom::ROOT) {
            Some(n) => self.within(self.dom.top(n), at.0, at.1).map_or(at, |p| (p.0, p.1 + self.told.0 - self.scroll_around(n))),
            None => at,
        };
        let Some(js) = self.js.as_mut().filter(|_| self.lives) else { return (true, false) };
        let (go, dirty) = js.enter(&mut self.dom, net, fonts, &self.url, (vw, vh), |js| js.input(kind, node, at.0, at.1, detail, mods));
        self.repaint |= crate::canvas::take_changed();
        self.take_requests();
        let outer = self.js.as_ref().is_some_and(|js| js.outer);
        if dirty && outer {
            self.collect(net, vw, vh);
        } else {
            if dirty {
                self.frames_changed(net);
            }
            self.ui_changed(&ui);
        }
        (go, dirty)
    }

    /// Tell scripts of a message from the page around this one, which is in a frame of it. A page
    /// that keeps no time does at once all that comes of it.
    pub(crate) fn hear(&mut self, net: &mut Net, fonts: &mut Fonts, data: &crate::workers::Message, origin: &str, from: &crate::apart::ways::Way) {
        let live = self.lives;
        self.have(net, fonts, |js| js.hear(data, origin, from, live));
    }

    /// The load was stopped, or whatever the page was still waiting for: nothing more comes of it.
    pub(crate) fn stop(&mut self, net: &mut Net, fonts: &mut Fonts) {
        crate::webfont::stop(fonts);
        crate::loads::stop();
        crate::apart::stop();
        self.have(net, fonts, |js| js.stopped_loading(false));
        crate::halt::set_there(true);
        self.root = None;
        self.frames_stale = true;
        self.repaint = true;
    }

    /// Have scripts go so many places back or on among those the document made.
    pub(crate) fn hop(&mut self, net: &mut Net, fonts: &mut Fonts, by: i32) {
        if self.js.is_none() {
            crate::trail::moved(3, by, None, &self.url, false);
        }
        self.have(net, fonts, |js| js.hop(by));
    }

    /// Have scripts do something, and see to what comes of it.
    pub(crate) fn have(&mut self, net: &mut Net, fonts: &mut Fonts, what: impl FnOnce(&mut crate::js::Js)) {
        let (_, vw, vh) = self.view;
        let ui = self.dom.ui.clone();
        let live = self.lives;
        let Some(js) = self.js.as_mut() else { return };
        let (_, dirty) = js.enter(&mut self.dom, net, fonts, &self.url, (vw, vh), what);
        self.repaint |= crate::canvas::take_changed();
        self.take_requests();
        if dirty && (self.js.as_ref().is_some_and(|js| js.outer) || !live) {
            self.collect(net, vw, vh);
        } else {
            if dirty {
                self.frames_changed(net);
            }
            self.ui_changed(&ui);
        }
        self.repaint |= dirty;
    }

    /// Style again what a change in the state of these elements affects.
    pub(crate) fn restyle_states(&mut self, nodes: &[NodeId]) {
        if !self.styled {
            return;
        }
        let now = self.now();
        self.restyle_frames(nodes);
        if let (Some(engine), Some(tree)) = (&mut self.engine, &mut self.styles) {
            crate::css::set_media_viewport(self.view.1, self.view.2);
            engine.clock.now = now;
            let old = (tree.styles.clone(), tree.before.clone(), tree.after.clone());
            if engine.state_changed(&self.dom, tree, nodes) {
                self.adopt(old);
            }
        }
    }

    /// Stop the clock where it is.
    #[cfg(test)]
    pub(crate) fn hold_still(&mut self) {
        self.ahead += self.born.elapsed();
        self.still = true;
    }

    pub(crate) fn now(&self) -> f64 {
        #[cfg(test)]
        if self.still {
            return self.ahead.as_secs_f64() * 1000.0;
        }
        (self.born.elapsed() + self.ahead).as_secs_f64() * 1000.0
    }

    /// The document or its sheets changed: every style is to be worked out afresh.
    pub(crate) fn unstyle(&mut self) {
        if let Some(e) = self.engine.take() {
            self.clock = e.clock;
        }
        self.styled = false;
    }

    /// Styles changed from `old` to what the tree now has. If only the look of boxes changed, give
    /// it to them; otherwise the page has to be laid out again. Answers whether anything did.
    fn adopt(&mut self, old: OldStyles) -> bool {
        let Some(tree) = &self.styles else { return false };
        let mut swap = HashMap::default();
        let mut nodes = HashMap::default();
        let mut layout = tree.styles.len() != old.0.len();
        for (n, (a, b)) in old.0.iter().zip(&tree.styles).enumerate() {
            match (a, b) {
                (Some(a), Some(b)) if !Rc::ptr_eq(a, b) && **a != **b => {
                    layout |= !crate::anim::only_paint(a, b) || self.dom.element(n).is_some_and(|e| e.ns.is_some());
                    swap.insert(Rc::as_ptr(a), b.clone());
                    nodes.insert(n, b.clone());
                }
                (Some(a), Some(b)) if !Rc::ptr_eq(a, b) => {
                    swap.insert(Rc::as_ptr(a), b.clone());
                }
                (None, Some(_)) | (Some(_), None) => layout = true,
                _ => {}
            }
        }
        let mut pseudo = nodes.len();
        for (was, is) in [(&old.1, &tree.before), (&old.2, &tree.after)] {
            layout |= was.len() != is.len();
            for (n, a) in was {
                match is.get(n) {
                    Some(b) if Rc::ptr_eq(a, b) => {}
                    Some(b) => {
                        layout |= !crate::anim::only_paint(a, b);
                        pseudo += (**a != **b) as usize;
                        swap.insert(Rc::as_ptr(a), b.clone());
                    }
                    None => layout = true,
                }
            }
        }
        if swap.is_empty() && !layout {
            return false;
        }
        match &mut self.root {
            Some(r) if !layout => layout::restyle(r, &swap, &nodes),
            _ => self.root = None,
        }
        let changed = layout || pseudo > 0;
        self.repaint |= changed;
        changed
    }

    /// Move the animations on. Answers how soon the next frame is due, if anything moves.
    pub fn animate(&mut self, net: &mut Net, fonts: &mut Fonts) -> Option<std::time::Duration> {
        let styles = self.animate_styles(net, fonts);
        // A moving picture that has come to its next frame is drawn again.
        let now = self.now();
        let pictures = self.reel.map(|at| {
            if now >= at {
                self.reel = None;
                self.repaint = true;
            }
            std::time::Duration::from_secs_f64((at - now).max(0.0) / 1000.0).max(std::time::Duration::from_millis(15))
        });
        // The animation elements of drawings move by the clock alone: each frame is drawn afresh.
        let drawings = crate::smil::frame(&self.dom, now).map(|(due, wait)| {
            if due && self.root.is_some() {
                self.root = None;
                self.repaint = true;
            }
            wait
        });
        self.answer(net, fonts);
        [styles, pictures, drawings, self.bubble_wait()].into_iter().flatten().min()
    }

    fn animate_styles(&mut self, net: &mut Net, fonts: &mut Fonts) -> Option<std::time::Duration> {
        let now = self.now();
        let (Some(engine), Some(tree), true) = (&mut self.engine, &mut self.styles, self.styled) else { return None };
        if engine.clock.moving.is_empty() && engine.clock.events.is_empty() {
            return None;
        }
        // No more than sixty frames a second.
        let next = engine.clock.now + 15.0;
        if now < next && !engine.clock.moving.is_empty() {
            return Some(std::time::Duration::from_secs_f64((next - now) / 1000.0));
        }
        crate::css::set_media_viewport(self.view.1, self.view.2);
        let old = (tree.styles.clone(), tree.before.clone(), tree.after.clone());
        engine.tick(&self.dom, tree, now);
        let events = std::mem::take(&mut engine.clock.events);
        self.adopt(old);
        if self.is_live() {
            for e in events {
                let detail = format!("{}:{}", e.elapsed, e.name);
                self.deliver(net, fonts, e.kind, Some(e.node), (0.0, 0.0), &detail, self.view.1, self.view.2);
            }
        }
        self.engine.as_ref().filter(|e| !e.clock.moving.is_empty()).map(|_| std::time::Duration::from_millis(15))
    }

    /// The element the address's fragment names.
    pub(crate) fn target(&self) -> Option<NodeId> {
        let frag = self.url.fragment().filter(|f| !f.is_empty())?;
        self.dom.descendants(Dom::ROOT).into_iter().find(|&n| self.dom.element(n).is_some_and(|e| e.id.as_deref() == Some(frag)))
    }

    /// The value of an expression, as text.
    pub fn ask(&mut self, code: &str, net: &mut Net, fonts: &mut Fonts) -> String {
        let Some(js) = &mut self.js else { return String::new() };
        js.enter(&mut self.dom, net, fonts, &self.url, (self.view.1, self.view.2), |js| js.ask(code)).0
    }

    #[cfg(test)]
    pub fn js_eval(&mut self, code: &str, net: &mut Net, fonts: &mut Fonts) {
        if let Some(js) = &mut self.js {
            if js.enter(&mut self.dom, net, fonts, &self.url, (800.0, 600.0), |js| js.exec(code, "test")).1 {
                self.unstyle();
                self.root = None;
            }
        }
        self.take_requests();
    }

    /// Run a bookmark that is a script, which the user chose while the page at `at` was on show.
    /// It runs as the page's own scripts do, save that the page's policy has no say in what the
    /// user brings. Only a page of the web is for that: answers `None` if this is not one, or not
    /// that one. What the script comes to, if that is a string, is to be shown in place of the
    /// page (see `written`), unless the script has sent the page elsewhere meanwhile.
    pub fn run_mark(&mut self, net: &mut Net, fonts: &mut Fonts, at: &Url, code: &str) -> Option<Option<String>> {
        let site = |u: &Url| (u.scheme().to_string(), u.host_str().map(str::to_string), u.port());
        if !self.lives || self.own || !crate::places::runs_in(&self.url) || site(&self.url) != site(at) {
            return None;
        }
        let mut said = None;
        let _ = self.look(net, fonts, |js| {
            said = js.exec_for(code, "bookmark", true);
            Ok(String::new())
        });
        Some(said.filter(|_| self.pending_nav.is_none() && self.pending_history.is_none()))
    }

    /// The page that a script of this one's wrote in place of it: another document at the same
    /// address and of the same origin, held to the same policies, as no server sent it.
    pub fn written(&self, html: &str, net: &mut Net, fonts: &mut Fonts) -> Page {
        if let Some(held) = crate::csp::handed_on(0) {
            crate::csp::arriving_from(held);
        }
        crate::policy::staying();
        let (_, vw, vh) = self.view;
        let mut page = Page::build(&self.url, html, net, fonts, vw, vh, self.lives);
        (page.status, page.posted) = (self.status, self.posted);
        page
    }

    /// Work out an expression in the page, for the developer tools' console: what it comes to as
    /// the console shows it, or what went wrong. A page without scripts gets an engine for it.
    pub(crate) fn evaluate(&mut self, net: &mut Net, fonts: &mut Fonts, code: &str) -> Result<String, String> {
        self.look(net, fonts, |js| js.inspect(code))
    }

    /// Ask something of the developer tools' end in the page: `code` is a function that is given it.
    pub(crate) fn ask_tools(&mut self, net: &mut Net, fonts: &mut Fonts, code: &str) -> Result<String, String> {
        self.look(net, fonts, |js| js.ask_tools(code))
    }

    pub(crate) fn look(&mut self, net: &mut Net, fonts: &mut Fonts, ask: impl FnOnce(&mut crate::js::Js) -> Result<String, String>) -> Result<String, String> {
        let (_, vw, vh) = self.view;
        if self.js.is_none() {
            let (mut js, live) = (crate::js::Js::next(), self.lives);
            js.enter(&mut self.dom, net, fonts, &self.url, (vw, vh), |js| {
                js.boot();
                if live {
                    js.go_live();
                }
            });
            self.js = Some(js);
        }
        let ui = self.dom.ui.clone();
        let js = self.js.as_mut().ok_or("no script engine")?;
        let (out, dirty) = js.enter(&mut self.dom, net, fonts, &self.url, (vw, vh), ask);
        self.repaint |= crate::canvas::take_changed();
        self.take_requests();
        if dirty && (self.js.as_ref().is_some_and(|js| js.outer) || !self.lives) {
            self.collect(net, vw, vh);
        } else {
            if dirty {
                self.frames_changed(net);
            }
            self.ui_changed(&ui);
        }
        self.repaint |= dirty;
        out
    }

    /// Whether scripts are alive on this page.
    pub fn is_live(&self) -> bool {
        self.lives && self.js.is_some()
    }

    /// Read the title, stylesheets and images out of the document, and drop the layout so the next
    /// `layout` call redoes it.
    fn collect(&mut self, net: &mut Net, vw: f32, vh: f32) {
        let dom = &self.dom;
        let base = crate::loads::base(dom, &self.url);
        let title = crate::xmldoc::title(dom, Dom::ROOT).map(|n| dom.text_content(n).split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();

        // Stylesheets, in document order.
        crate::css::set_media_viewport(vw, vh);
        let t = Instant::now();
        let mut sheets = Vec::new();
        let mut media_attrs = false;
        let mut images = HashMap::default();
        let mut pictures = Vec::new();
        let mut sub_ms = 0.0;
        for n in dom.all_under(Dom::ROOT) {
            let named;
            let e = match dom.element(n) {
                Some(e) => e,
                // The sheets that a document of XML names before its root.
                None => match crate::xmldoc::sheet_element(dom, n) {
                    Some(l) => {
                        named = l;
                        &named
                    }
                    None => continue,
                },
            };
            if e.ns.is_some() && !(matches!(e.tag.as_str(), "style" | "image") && crate::svg::is_svg(e)) {
                continue;
            }
            // The sheets of shadow trees hold only in them.
            if matches!(e.tag.as_str(), "style" | "link") && dom.has_shadows() && dom.tree_root(n) != Dom::ROOT {
                continue;
            }
            match e.tag.as_str() {
                "style" => {
                    media_attrs |= e.attr("media").is_some();
                    if crate::css::media_attr_matches(e.attr("media").unwrap_or("")) {
                        let text = dom.sheet_text(n);
                        if crate::csp::style_inline(&text, e.attr("nonce")) {
                            load_sheet(&text, &base, net, &mut sheets, 0);
                        }
                    }
                }
                "link" => {
                    let rel = e.attr("rel").unwrap_or("").to_ascii_lowercase();
                    media_attrs |= e.attr("media").is_some();
                    let media_ok = crate::css::media_attr_matches(e.attr("media").unwrap_or(""));
                    if let Some(css) = dom.sheet_override(n).filter(|_| media_ok) {
                        load_sheet(css, &base, net, &mut sheets, 0);
                    } else if rel.split_ascii_whitespace().any(|r| r == "stylesheet") && !rel.contains("alternate") && media_ok {
                        if let Some(u) = e.attr("href").and_then(|h| base.join(h.trim()).ok()).filter(|u| crate::csp::style_link(u, e.attr("nonce"))) {
                            // The same sheet may be asked for with a digest and without one.
                            let wanted = e.attr("integrity").unwrap_or("").trim();
                            let key = if wanted.is_empty() { u.to_string() } else { format!("{u} {wanted}") };
                            if !self.sheet_cache.contains_key(&key) {
                                let ft = Instant::now();
                                let mut out = Vec::new();
                                if let Ok(r) = net.fetch_for("style", &u) {
                                    // A stylesheet served as HTML (e.g. a 404 page) must be ignored, and so must one that is not what was asked for.
                                    if !r.content_type.starts_with("text/html") && crate::net::intact(wanted, &r.bytes) {
                                        load_sheet(&decode_text(&r.bytes, &r.content_type), &r.url, net, &mut out, 0);
                                    }
                                }
                                sub_ms += ms(ft);
                                self.sheet_cache.insert(key.clone(), out);
                            }
                            sheets.extend(self.sheet_cache[&key].iter().cloned());
                        }
                    }
                }
                "img" | "input" | "object" | "video" => {
                    let Some((src, density)) = crate::loads::image_source(dom, n) else { continue };
                    if let Ok(u) = base.join(&src) {
                        let cors = crate::loads::image_cors(dom, n);
                        crate::loads::image(net, &u, density, cors);
                        pictures.push((n, u, density, cors));
                    }
                }
                // A picture in a drawing; one written out in the address itself needs no fetching.
                "image" if crate::svg::is_svg(e) => {
                    let src = crate::svg::href(e).trim();
                    if let Some(u) = Some(src).filter(|s| !s.is_empty() && !s.starts_with("data:") && !s.starts_with('#')).and_then(|s| base.join(s).ok()) {
                        crate::loads::image(net, &u, 1.0, None);
                        pictures.push((n, u, 1.0, None));
                    }
                }
                _ => {}
            }
        }
        self.frame_pictures(net, &mut pictures);
        // The page is first shown with all its pictures; ones that scripts add later turn up when they do.
        if !self.built {
            let ft = Instant::now();
            crate::loads::settle_images();
            sub_ms += ms(ft);
        }
        for (n, u, density, cors) in pictures {
            if let Some(Some(img)) = crate::loads::image(net, &u, density, cors) {
                images.insert(n, img);
            }
        }
        self.timing.fetch_ms += sub_ms;
        self.timing.parse_ms += ms(t) - sub_ms;
        self.base = base;
        self.title = title;
        sheets.extend(self.ext_sheets.iter().cloned());
        sheets.extend(crate::shadow::adopted(dom, Dom::ROOT, &self.base, (vw, vh), net));
        self.scopes = crate::shadow::scopes(dom, Dom::ROOT, &self.base, (vw, vh), net);
        self.sheets = sheets;
        self.set_images(images);
        self.media_attrs = media_attrs.then_some((vw, vh));
        self.root = None;
        self.unstyle();
        self.repaint = true;
    }

    /// The user would have pages in other colours: what was chosen by that is chosen again, and the
    /// scripts hear of it as they do of a window of another size.
    pub fn relight(&mut self, net: &mut Net) {
        let (_, vw, vh) = self.view;
        if let Some(js) = &mut self.js {
            js.relight();
        }
        self.collect(net, vw, vh);
        self.told.1 = -1.0;
    }

    fn set_images(&mut self, images: HashMap<NodeId, Rc<Image>>) {
        self.images = Rc::new(images);
        if let Some(js) = &mut self.js {
            js.set_images(self.images.clone());
        }
    }

    /// The pictures in the documents of frames: element, address, density and whether to ask with CORS.
    fn frame_pictures(&self, net: &mut Net, out: &mut Vec<Picture>) {
        for &doc in self.dom.frames.keys() {
            let mut base = None;
            for n in self.dom.all_under(doc) {
                if !matches!(self.dom.tag(n), "img" | "input" | "object" | "video") {
                    continue;
                }
                let Some((src, density)) = crate::loads::image_source(&self.dom, n) else { continue };
                let base = base.get_or_insert_with(|| crate::loads::base_of(&self.dom, doc, &self.url));
                if let Ok(u) = base.join(&src) {
                    let cors = crate::loads::image_cors(&self.dom, n);
                    crate::csp::within(doc, || crate::loads::image(net, &u, density, cors));
                    out.push((n, u, density, cors));
                }
            }
        }
    }

    /// Scripts changed documents in frames, but nothing in the page around them.
    fn frames_changed(&mut self, net: &mut Net) {
        let mut pictures = Vec::new();
        self.frame_pictures(net, &mut pictures);
        let mut images: HashMap<_, _> = self.images.iter().filter(|(n, _)| self.dom.top(**n) == Dom::ROOT).map(|(n, i)| (*n, i.clone())).collect();
        for (n, u, density, cors) in pictures {
            if let Some(Some(img)) = crate::loads::image(net, &u, density, cors) {
                images.insert(n, img);
            }
        }
        self.set_images(images);
        self.frames_stale = true;
        self.repaint = true;
    }

    pub fn layout(&mut self, net: &mut Net, fonts: &mut Fonts, vw: f32, vh: f32) {
        // Sheets chosen by their `media` attributes are chosen again for a window of another size.
        if self.media_attrs.is_some_and(|size| size != (vw, vh)) {
            self.collect(net, vw, vh);
        }
        if self.root.is_some() && self.laid_out_for == (vw, vh) {
            if self.frames_stale {
                self.show_frames(net, fonts);
            }
            self.far_rooms();
            self.hold_caret(net, fonts);
            return;
        }
        let t = Instant::now();
        let kept = if self.styled && self.laid_out_for == (vw, vh) { self.engine.take().zip(self.styles.take()) } else { None };
        let reused = kept.is_some();
        style::set_link_base(&self.base);
        let (mut engine, mut styles) = kept.unwrap_or_else(|| {
            style::set_container_sizes(Default::default());
            let mut engine = style::Engine::new(&self.sheets, vw, vh);
            engine.set_scopes(self.scopes.clone());
            engine.clock = std::mem::take(&mut self.clock);
            engine.clock.keep(|n| n < self.dom.nodes.len());
            engine.clock.now = self.now();
            engine.clock.live = self.lives;
            let styles = engine.compute_all(&self.dom, Dom::ROOT);
            (engine, styles)
        });
        crate::webfont::ensure(fonts, net, &self.sheets, &styles, &self.dom);
        // Container queries ask about sizes that only layout knows: lay the page out, then style it
        // again with the sizes found, until they stop changing (containers may nest).
        if !reused && self.sheets.iter().any(|s| s.rules.iter().any(|r| r.container.is_some())) {
            let mut known: crate::map::HashMap<crate::dom::NodeId, (f32, f32)> = Default::default();
            for _ in 0..3 {
                let builder = Builder { dom: &self.dom, styles: &styles, images: &self.images, pictures: &self.bg_images, fonts: std::cell::RefCell::new(&mut *fonts), counters: Default::default() };
                let Some(mut r) = builder.build_root() else { break };
                Lay::new(fonts, vw, vh).layout_root(&mut r);
                let mut sizes = Default::default();
                layout::container_sizes(&r, &mut sizes);
                if sizes == known {
                    break;
                }
                known = sizes;
                style::set_container_sizes(known.clone());
                let clock = std::mem::take(&mut engine.clock);
                engine = style::Engine::new(&self.sheets, vw, vh);
                engine.set_scopes(self.scopes.clone());
                engine.clock = clock;
                styles = engine.compute_all(&self.dom, Dom::ROOT);
            }
        }
        self.timing.style_ms = ms(t);
        crate::devtools::took("Styles", "", t);

        // Background images referenced by computed styles.
        for st in styles.styles.iter().flatten().chain(styles.before.values()).chain(styles.after.values()) {
            let shown = st.content.iter().flat_map(|c| c.iter()).filter_map(|i| match i {
                crate::css::ContentItem::Image(u) => Some(Rc::<str>::from(u.as_str())),
                _ => None,
            }).collect::<Vec<_>>();
            for u in st.bg.urls().chain(st.mask_image.iter().filter(|u| !u.starts_with('#'))).chain(&shown) {
                if !self.bg_images.contains_key(&**u) {
                    let img = self.base.join(u).ok().filter(crate::csp::image).and_then(|abs| net.fetch_for("image", &abs).ok()).and_then(|r| decode_image(&r.bytes)).map(Rc::new);
                    self.bg_images.insert(u.to_string(), img);
                }
            }
        }

        let t = Instant::now();
        let builder = Builder { dom: &self.dom, styles: &styles, images: &self.images, pictures: &self.bg_images, fonts: std::cell::RefCell::new(&mut *fonts), counters: Default::default() };
        let mut root = builder.build_root();
        if let Some(r) = &mut root {
            let mut lay = Lay::new(fonts, vw, vh);
            lay.layout_root(r);
            // Drawings whose size only the layout could settle are drawn again at that size.
            crate::svg::fit(r, &self.dom, &styles, fonts, &self.images);
            self.height = layout::extent(r).max(vh);
            let less = crate::scroll::settle(r, &self.dom);
            self.dom.scrolls.extend(less);
            let ui = &mut self.dom.ui;
            if let Some(f) = ui.focus.filter(|&f| self.dom.nodes.get(f).is_some_and(|n| matches!(&n.data, crate::dom::NodeData::Element(e) if crate::forms::is_text_field(e)))) {
                let ui = ui.clone();
                let mut scroll = ui.scroll;
                let raw = crate::forms::raw(&self.dom, f);
                let secret = self.dom.element(f).is_some_and(|e| e.tag == "input" && crate::forms::input_type(e) == "password");
                let text = if secret { "\u{2022}".repeat(raw.chars().count()) } else { raw };
                layout::place_caret(r, f, &text, ui.caret, ui.anchor, &mut scroll, fonts);
                crate::interact::compose::mark(r, f, &text, self.input.composing.as_ref(), fonts);
                self.dom.ui.scroll = scroll;
            }
            crate::fields::mark(r, &self.dom, fonts);
        }
        self.timing.layout_ms = ms(t);
        crate::devtools::took("Layout", "", t);

        // The canvas takes the root element's background, or the body's if the root has none.
        let html = self.dom.document_element(Dom::ROOT);
        self.own_bg = (Color::TRANSPARENT, html.and_then(|h| styles.styles[h].as_ref()).is_some_and(|s| s.dark()));
        self.canvas_bg = if self.own_bg.1 { Color::rgb(18, 18, 18) } else { Color::WHITE };
        let body = self.dom.find_tag("body").filter(|&b| self.dom.nodes[b].parent == html && self.dom.element(b).is_some_and(|e| e.ns.is_none()));
        for n in [html, body].into_iter().flatten() {
            if let Some(st) = &styles.styles[n] {
                if st.background_color.a > 0 || !st.bg.images.is_empty() {
                    self.own_bg.0 = st.background_color;
                    self.canvas_bg = self.canvas_bg.under(st.background_color);
                    break;
                }
            }
        }
        self.styles = Some(styles);
        self.engine = Some(engine);
        self.styled = true;
        self.root = root;
        self.laid_out_for = (vw, vh);
        self.view = (self.view.0, vw, vh);
        self.show_frames(net, fonts);
        self.stick(self.view.0);
        self.far_rooms();
        self.hold_caret(net, fonts);
    }

    /// Hold sticky boxes, those in frames too, in view in the window.
    fn stick(&mut self, scroll: f32) {
        let size = (self.laid_out_for.0, self.laid_out_for.1);
        if let Some(r) = &mut self.root {
            crate::scroll::window(r, (0.0, scroll), size);
        }
        for f in self.frames.values_mut().filter(|f| !crate::scroll::settled(&f.root, (0.0, f.scroll))) {
            crate::scroll::window(Rc::make_mut(&mut f.root), (0.0, f.scroll), f.size);
        }
    }

    /// Paint the page into `canvas`, offset `top` pixels down, scrolled by `scroll_y`.
    pub fn paint(&mut self, canvas: &mut Canvas, fonts: &mut Fonts, top: f32, scroll_y: f32) {
        // A page that is drawn once is drawn with its frames of other origins as they come to be.
        if !self.lives {
            self.far_settle();
        }
        self.stick(scroll_y);
        let t = Instant::now();
        let (w, h) = canvas.size();
        let old = canvas.set_clip(0.0, top, w, h);
        if canvas.clear {
            canvas.fill_rect(0.0, top, w, h, self.own_bg.0);
        } else {
            canvas.fill_rect(0.0, top, w, h, Color::WHITE);
            canvas.fill_rect(0.0, top, w, h, self.canvas_bg);
        }
        let now = self.now();
        let marks = self.marks(fonts);
        self.reel = self.images.values().chain(self.bg_images.values().flatten()).filter_map(|i| i.changes(now)).reduce(f64::min);
        if let Some(root) = &self.root {
            let bg = &self.bg_images;
            let lookup = |u: &str| bg.get(u).cloned().flatten();
            let dom = &self.dom;
            let is_body = |n: NodeId| dom.element(n).is_some_and(|e| e.tag == "body" && e.ns.is_none());
            let mut p = Painter { canvas, fonts, images: &lookup, is_body: &is_body, frames: &self.frames, ox: 0.0, oy: top - scroll_y, scroll: scroll_y, now, in_fixed: false, clipping: false, shadowed: None, canvas_from: None, fading: false, grouping: false, stencil: false, marks: &marks };
            p.paint(root);
        }
        self.paint_floats(canvas, fonts, top - scroll_y);
        canvas.restore_clip(old);
        self.timing.paint_ms = ms(t);
        crate::devtools::took("Painting", "", t);
    }

    /// Scroll the box of an element towards a place, and tell scripts if it moved.
    pub(crate) fn scroll_part(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId, at: (f32, f32)) -> bool {
        let doc = self.dom.top(n);
        let now = if doc == Dom::ROOT {
            self.root.as_mut().and_then(|r| crate::scroll::to(r, n, at))
        } else {
            let f = self.dom.frames.get(&doc).and_then(|el| self.frames.get_mut(el));
            let now = f.and_then(|f| crate::scroll::to(Rc::make_mut(&mut f.root), n, at));
            if let Some(js) = self.js.as_mut().filter(|_| now.is_some()) {
                js.forget_layout(doc);
            }
            now
        };
        let Some(now) = now else { return false };
        self.dom.scrolls.insert(n, now);
        self.repaint = true;
        let (_, vw, vh) = self.view;
        self.deliver(net, fonts, "scroll", Some(n), (0.0, 0.0), "", vw, vh);
        true
    }

    /// Scroll the boxes around an element so that it shows in them, at their top if `start` says so.
    pub(crate) fn uncover(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId, start: bool) {
        let mut up = self.dom.up(n);
        while let Some(p) = up {
            up = self.dom.up(p);
            let Some((root, _)) = self.laid(self.dom.top(p)) else { return };
            let Some(b) = layout::box_of(root, p) else { continue };
            let Some(port) = b.port.filter(|_| b.style.overflow != crate::css::Overflow::Visible) else { continue };
            let (o, Some([r, _])) = (b.padding_box(), layout::rect_of(root, &self.dom, n)) else { continue };
            let by = (crate::scroll::needed(r.0, r.2, o.0, o.2), if start { r.1 - o.1 } else { crate::scroll::needed(r.1, r.3, o.1, o.3) });
            self.scroll_part(net, fonts, p, (port.at.0 + by.0, port.at.1 + by.1));
        }
    }

    /// The element that the fragment of the address names.
    fn named(&self) -> Option<NodeId> {
        let frag = self.url.fragment().filter(|f| !f.is_empty())?;
        self.dom.descendants(Dom::ROOT).into_iter().find(|&n| self.dom.element(n).is_some_and(|e| e.id.as_deref() == Some(frag) || (e.tag == "a" && e.attr("name") == Some(frag))))
    }

    /// Scroll the boxes around what the fragment of the address names, so that it shows in them.
    pub fn uncover_fragment(&mut self, net: &mut Net, fonts: &mut Fonts) {
        if let Some(n) = self.named() {
            self.uncover(net, fonts, n, true);
        }
    }

    /// Scroll offset that brings the URL fragment's target to the top of the viewport.
    pub fn fragment_scroll(&self, vh: f32) -> f32 {
        let y = self.named().and_then(|n| {
            // An element without a box of its own (e.g. an empty anchor) scrolls to its nearest boxed ancestor.
            let mut cur = Some(n);
            while let Some(c) = cur {
                if let Some(y) = self.root.as_ref().and_then(|r| layout::find_y(r, c)) {
                    return Some(y);
                }
                cur = self.dom.up(c);
            }
            None
        });
        y.unwrap_or(0.0).clamp(0.0, (self.height - vh).max(0.0))
    }

    /// The link target under a document-space point, if any.
    pub fn link_at(&self, x: f32, y: f32) -> Option<Url> {
        self.link_of(self.find(x, y)?.0)
    }

    /// The address of the link a node is in.
    pub(crate) fn link_of(&self, node: NodeId) -> Option<Url> {
        let a = self.dom.closest(node, "a")?;
        let e = self.dom.element(a)?;
        // A link in a drawing may give its address the old way.
        let href = e.attr("href").or_else(|| e.attr("xlink:href").filter(|_| crate::svg::is_svg(e)))?;
        if self.dom.frames.is_empty() { self.base.join(href.trim()).ok() } else { crate::loads::base_of(&self.dom, node, &self.url).join(href.trim()).ok() }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum ScriptKind {
    Classic,
    Module,
    ImportMap,
}

/// A script the page's markup brings.
pub struct PageScript {
    pub node: NodeId,
    pub kind: ScriptKind,
    pub external: bool,
    pub url: Url,
    /// `None` if it could not be fetched.
    pub code: Option<String>,
    /// What comes after it waits for it, and it is not there because the load was stopped.
    pub missing: bool,
}

/// Run the document's scripts, then its load handlers and timers. Returns the time spent, in ms.
/// Pages without scripts never start the JavaScript engine.
fn run_scripts(dom: &mut Dom, url: &Url, net: &mut Net, fonts: &mut Fonts, vw: f32, vh: f32, live: bool, injections: &[crate::ext::Injection]) -> (f64, Option<crate::js::Js>, Option<f32>) {
    // Scripts that run where they stand, and those that wait until the page has been read.
    let (mut scripts, mut later) = (Vec::new(), Vec::new());
    let mut handlers = false;
    let off = !crate::settings::scripts(url);
    let base = crate::loads::base(dom, url);
    // In a sandbox that allows none, the frames in the page are seen to all the same.
    let mute = crate::sandbox::of(Dom::ROOT).has(crate::sandbox::Flags::SCRIPTS);
    // A page whose load was stopped before this runs the scripts that are here, up to the first that
    // is not: there the parser would have waited. It waits for the sheets before a script, too.
    let short = crate::halt::take_short();
    let mut bare = false;
    for n in dom.descendants(Dom::ROOT).into_iter().filter(|_| !off) {
        let Some(e) = dom.element(n) else { continue };
        if e.tag == "link" && crate::halt::over() && e.attr("rel").is_some_and(|r| r.eq_ignore_ascii_case("stylesheet")) && crate::css::media_attr_matches(e.attr("media").unwrap_or("")) {
            if let Some(u) = e.attr("href").and_then(|h| base.join(h.trim()).ok()) {
                match net.fetch_for("style", &u) {
                    Ok(r) => drop(net.warm.insert(u.to_string(), r)),
                    Err(_) => bare = true,
                }
            }
        }
        // An element may say in an attribute what is to be done when something happens to it.
        if !mute && e.attrs.iter().any(|(name, _)| name.len() > 2 && name.starts_with("on")) {
            handlers = true;
        }
        // The documents in frames are loaded by the script engine, and so are the pages of other origins there.
        if e.tag == "iframe" && (e.attr("srcdoc").is_some() || e.attr("src").and_then(|s| base.join(s.trim()).ok()).is_some_and(|u| u.scheme() != "about") || crate::apart::denied(dom, n).has(crate::sandbox::Flags::ORIGIN)) {
            handlers = true;
        }
        // So are those in objects, which mostly hold pictures: these need no engine.
        if e.tag == "object" && e.attr("data").and_then(|s| base.join(s.trim()).ok()).is_some_and(|u| {
            let name = u.path().to_ascii_lowercase();
            u.scheme() != "about" && ![".png", ".jpg", ".jpeg", ".gif", ".webp", ".svg", ".bmp", ".ico", ".avif"].iter().any(|x| name.ends_with(x))
        }) {
            handlers = true;
        }
        let drawing = e.ns.as_deref() == Some(crate::html::SVG_NS);
        if mute || e.tag != "script" || (e.ns.is_some() && !drawing) {
            continue;
        }
        let kind = e.attr("type").or(e.attr("language")).unwrap_or("").trim().to_ascii_lowercase();
        let kind = match kind.as_str() {
            "module" => ScriptKind::Module,
            "importmap" => ScriptKind::ImportMap,
            k if k.is_empty() || k.contains("javascript") || k.contains("ecmascript") || k == "jscript" => ScriptKind::Classic,
            _ => continue,
        };
        if kind == ScriptKind::Classic && e.attr("nomodule").is_some() {
            continue;
        }
        let src = if drawing { e.attr("href").or_else(|| e.attr_in("http://www.w3.org/1999/xlink", "href")) } else { e.attr("src") }.filter(|_| kind != ScriptKind::ImportMap);
        let waits = kind == ScriptKind::Module || (src.is_some() && (e.attr("defer").is_some() || e.attr("async").is_some()));
        let at = src.map_or(Some(url.clone()), |s| base.join(s.trim()).ok());
        let (line, believed) = dom.scripts.get(&n).copied().unwrap_or((0, true));
        let nonce = e.attr("nonce").filter(|_| believed);
        crate::csp::at_line(line);
        let mut missing = bare && !waits;
        let code = match (src, &at) {
            (None, _) => {
                let text = dom.text_content(n);
                // What the page's policy refuses is as if it were not there.
                if !crate::csp::allows_inline(crate::csp::Kind::Script, &text, nonce, false) {
                    continue;
                }
                Some(text)
            }
            (Some(_), Some(u)) if !crate::csp::allows_element(crate::csp::Kind::Script, u, nonce, false) => None,
            (Some(_), Some(u)) => net.fetch_for("script", u).map_err(|_| missing |= crate::halt::over() && e.attr("async").is_none()).ok().filter(|r| r.status < 400 && crate::net::intact(e.attr("integrity").unwrap_or(""), &r.bytes)).map(|r| decode_text(&r.bytes, &r.content_type)),
            _ => None,
        };
        let s = PageScript { node: n, kind, external: src.is_some(), url: at.unwrap_or_else(|| url.clone()), code, missing };
        if waits { later.push(s) } else { scripts.push(s) }
    }
    let injected = injections.iter().any(|i| !(i.js_start.is_empty() && i.js_end.is_empty()));
    if scripts.is_empty() && later.is_empty() && !handlers && !injected && crate::js::EVAL.lock().map(|e| e.is_none()).unwrap_or(true) {
        crate::js::not_needed();
        return (0.0, None, None);
    }
    let t = Instant::now();
    let mut js = crate::js::Js::next();
    js.enter(dom, net, fonts, url, (vw, vh), |js| {
        js.boot();
        if crate::csp::any() {
            js.csp_on();
        }
        for inj in injections {
            js.content_script(inj);
        }
        let trace = std::env::var_os("BROWSER_TRACE").is_some();
        let early = crate::halt::over();
        // Is the load over, and were the scripts run as far as that only?
        let (mut over, mut read) = (false, !short);
        for (i, s) in scripts.iter().chain(&later).enumerate() {
            // Stopped while they run, no more of them do.
            over = js.cut() || s.missing || crate::halt::over() && !early || crate::halt::why() == Some(crate::halt::Why::Gone) || i >= scripts.len() && short;
            if over {
                read = false;
                break;
            }
            if i == scripts.len() {
                js.document_read();
            }
            let t = Instant::now();
            js.run_page_script(s);
            if trace && ms(t) > 50.0 {
                eprintln!("[trace] {:.0} ms, {} bytes: {}", ms(t), s.code.as_ref().map_or(0, |c| c.len()), s.url.as_str().chars().take(120).collect::<String>());
            }
        }
        over |= js.cut();
        if !over {
            js.content_scripts_end();
        }
        let stopped = crate::halt::over();
        if stopped {
            js.stopped_loading(read);
        }
        let t = Instant::now();
        if live {
            js.go_live();
            // What else there is to do is done when the page is there.
            if !stopped {
                js.pump();
            }
        } else {
            js.settle(30000.0);
        }
        if trace {
            eprintln!("[trace] {:.0} ms settling", ms(t));
            crate::js::print_profile();
            js.print_samples();
        }
    });
    let keep = live || !dom.frames.is_empty() || crate::apart::framed();
    // Where they took the page stays so when they go.
    let scrolled = js.scroll_to.take();
    (ms(t), keep.then_some(js), scrolled)
}

pub(crate) fn load_sheet(src: &str, base: &Url, net: &mut Net, out: &mut Vec<Rc<Stylesheet>>, depth: usize) {
    let mut sheet = parse_stylesheet(src);
    if depth < 8 {
        for (imp, layer) in std::mem::take(&mut sheet.imports) {
            let first = out.len();
            if let Ok(u) = base.join(&imp).map_err(drop).and_then(|u| if crate::csp::style_link(&u, None) { Ok(u) } else { Err(()) }) {
                if let Ok(r) = net.fetch_for("style", &u) {
                    if !r.content_type.starts_with("text/html") {
                        load_sheet(&decode_text(&r.bytes, &r.content_type), &r.url, net, out, depth + 1);
                    }
                }
            }
            // "layer" or "layer(name)" puts the sheet, and what it brings in itself, in that layer.
            if let Some(name) = layer {
                static NAMELESS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
                let name = if name.is_empty() { format!("\u{2}{}", NAMELESS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) } else { name };
                for s in &mut out[first..] {
                    if let Some(s) = Rc::get_mut(s) {
                        s.into_layer(&name);
                    }
                }
            }
        }
    }
    // Make url() values absolute: they are relative to the stylesheet, not the document.
    for source in sheet.fonts.iter_mut().flat_map(|f| f.sources.iter_mut()) {
        if let crate::webfont::Source::Url(u) = source {
            if let Ok(abs) = base.join(u) {
                *u = abs.into();
            }
        }
    }
    for rule in &mut sheet.rules {
        if let Some(decls) = Rc::get_mut(&mut rule.decls) {
            for d in decls.iter_mut() {
                match &mut d.1 {
                    // Only pictures are fetched; what else is referred to is in the document.
                    Val::Url(Some(u)) if d.0 == crate::css::Prop::MaskImage && !u.starts_with('#') => {
                        if let Ok(abs) = base.join(u) {
                            *u = abs.as_str().into();
                        }
                    }
                    Val::Images(list) => {
                        *list = list
                            .iter()
                            .map(|i| match i {
                                crate::effects::BgImage::Url(u) => crate::effects::BgImage::Url(base.join(u).map_or(u.clone(), |abs| abs.as_str().into())),
                                other => other.clone(),
                            })
                            .collect();
                    }
                    _ => {}
                }
            }
        }
    }
    out.push(Rc::new(sheet));
}

#[cfg(test)]
mod image_tests {
    use super::*;

    /// A GIF of one frame, a black dot, on a canvas of a size.
    fn gif(w: u16, h: u16) -> Vec<u8> {
        let mut out = b"GIF89a".to_vec();
        out.extend(w.to_le_bytes());
        out.extend(h.to_le_bytes());
        out.extend(b"\x80\x00\x00\x00\x00\x00\xff\xff\xff,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;");
        out
    }

    #[test]
    fn a_gif_that_claims_a_vast_canvas_is_not_drawn() {
        let dot = decode_image(&gif(1, 1)).unwrap();
        assert_eq!(dot.natural(), (1.0, 1.0));
        let wide = decode_image(&gif(3, 2)).unwrap();
        assert_eq!((wide.natural(), wide.rgba.len(), &wide.rgba[..8]), ((3.0, 2.0), 24, &[0, 0, 0, 255, 0, 0, 0, 0][..]));
        // 32,768 each way came to no bytes at all when reckoned in 32 bits, and the room for frames
        // was divided by them; 65,535 each way came to four thousand million.
        for (w, h) in [(32768, 32768), (65535, 65535), (65535, 1100), (1, 65535)] {
            assert_eq!(decode_image(&gif(w, h)).is_some(), (w as usize * h as usize * 4) <= 256 << 20, "{w} by {h}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(page: &Page, id: &str) -> String {
        let n = page.dom.descendants(Dom::ROOT).into_iter().find(|&n| page.dom.element(n).is_some_and(|e| e.id.as_deref() == Some(id))).unwrap();
        page.dom.text_content(n)
    }

    #[test]
    fn handlers_written_as_attributes_run_on_a_page_with_no_script_elements() {
        // HTML, "Event handlers": a content attribute such as onclick is a script of the page's
        // whether or not the page has any script element.
        let (mut net, mut fonts) = (Net::default(), Fonts::new());
        let url = Url::parse("http://site.example/").unwrap();
        let html = "<!DOCTYPE html><body style='margin:0'><button id=b style='display:block;width:100px;height:30px' onclick=\"this.textContent = 'pressed'\">press</button>\
            <input id=i style='display:block;width:100px;height:30px' oninput=\"document.getElementById('o').textContent = this.value\"><p id=o></p>";
        let mut page = Page::build(&url, html, &mut net, &mut fonts, 800.0, 600.0, true);
        assert!(page.is_live());
        page.pointer_down(&mut net, &mut fonts, 20.0, 15.0, 1);
        page.pointer_up(&mut net, &mut fonts, 20.0, 15.0, 1);
        assert_eq!(text(&page, "b"), "pressed");
        page.pointer_down(&mut net, &mut fonts, 20.0, 45.0, 1);
        page.pointer_up(&mut net, &mut fonts, 20.0, 45.0, 1);
        page.key(&mut net, &mut fonts, "h", "h", 0, true);
        page.key(&mut net, &mut fonts, "i", "i", 0, true);
        assert_eq!(text(&page, "o"), "hi");
        // With scripts turned off for a page there is still nothing to run them: a page of plain markup starts no engine.
        let plain = Page::build(&url, "<!DOCTYPE html><p id=o>plain</p>", &mut net, &mut fonts, 800.0, 600.0, true);
        assert!(!plain.is_live());
    }

    #[test]
    fn style_sheets_bring_in_others_and_come_before_what_brings_them() {
        // CSS Cascade 4, 2: @import. The sheets are files in a folder of their own.
        let dir = std::env::temp_dir().join(format!("swish-sheets-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let put = |name: &str, css: &str| std::fs::write(dir.join(name), css).unwrap();
        put("a.css", "@charset \"utf-8\"; @import url(sub/c.css); @import \"print-only.css\" print; @import url(\"wide.css\") (min-width: 100px); @import 'narrow.css' screen and (max-width: 100px);\
            @import url(layered.css) layer(base) screen; #one { background-color: rgb(255, 0, 0) } #two { background-color: rgb(1, 1, 1) }");
        // Addresses in a sheet are from where the sheet is. This one brings in the first again, which must end somewhere.
        put("sub/c.css", "@import 'd.css'; @import '../a.css'; #one { background-color: rgb(0, 0, 255) } #three { background-color: rgb(0, 0, 255) }");
        put("sub/d.css", "#four { background-color: rgb(255, 255, 0) }");
        put("d.css", "#four { background-color: rgb(9, 9, 9) }");
        put("print-only.css", "#five { background-color: rgb(8, 8, 8) }");
        put("print.css", "#five { background-color: rgb(7, 7, 7) }");
        put("late.css", "#five { background-color: rgb(6, 6, 6) }");
        put("narrow.css", "#five { background-color: rgb(5, 5, 5) }");
        put("wide.css", "#six { background-color: rgb(255, 0, 255) }");
        put("layered.css", "#seven { background-color: rgb(0, 255, 255) }");
        put("not.html", "#five { background-color: rgb(4, 4, 4) }");
        let html = "<!DOCTYPE html><link rel=stylesheet href=a.css><link rel=stylesheet href=print.css media=print><link rel=stylesheet href=missing.css><link rel=help href=d.css>\
            <style>@import 'missing-too.css'; #two { background-color: rgb(0, 255, 0) } @import 'late.css';</style>\
            <body><p id=one></p><p id=two></p><p id=three></p><p id=four></p><p id=five></p><p id=six></p><p id=seven></p><script></script>";
        std::fs::write(dir.join("index.html"), html).unwrap();
        let url = Url::from_file_path(dir.join("index.html")).unwrap();
        let (mut net, mut fonts) = (Net::default(), Fonts::new());
        let mut page = Page::build(&url, html, &mut net, &mut fonts, 800.0, 600.0, true);
        page.evaluate(&mut net, &mut fonts, "document.title = ['one', 'two', 'three', 'four', 'five', 'six', 'seven'].map(id => getComputedStyle(document.getElementById(id)).backgroundColor).join('|')").unwrap();
        let title = page.dom.descendants(Dom::ROOT).into_iter().find(|&n| page.dom.element(n).is_some_and(|e| e.tag == "title")).unwrap();
        let said = page.dom.text_content(title);
        let _ = std::fs::remove_dir_all(&dir);
        let said: Vec<&str> = said.split('|').collect();
        // What a sheet brings in comes before its own rules, which therefore win where they say the same.
        assert_eq!(said[0], "rgb(255, 0, 0)");
        // A later sheet wins over an earlier.
        assert_eq!(said[1], "rgb(0, 255, 0)");
        assert_eq!(said[2], "rgb(0, 0, 255)");
        assert_eq!(said[3], "rgb(255, 255, 0)");
        // Not brought in: for print, for a narrow window, after another rule, or by a link that is no style sheet.
        assert_eq!(said[4], "rgba(0, 0, 0, 0)");
        assert_eq!(said[5], "rgb(255, 0, 255)");
        assert_eq!(said[6], "rgb(0, 255, 255)");
    }
}
