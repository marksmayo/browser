//! A web browser written from scratch in Rust.
// A window of its own, and no console window beside it. See `console`.
#![cfg_attr(windows, windows_subsystem = "windows")]

/// Pages are made of a great many small things.
#[global_allocator]
static POOL: brio::pool::Pool = brio::pool::Pool;

mod anim;
mod apart;
mod brand;
mod cache;
mod computed;
mod canvas;
mod cookies;
mod csp;
mod css;
mod cssx;
mod devtools;
mod downloads;
mod svg;
mod dom;
mod effects;
mod entities;
mod events;
mod ext;
mod font;
mod frames;
mod forms;
mod gridcss;
mod html;
mod interact;
mod js;
mod jpeg;
mod layout;
mod loads;
mod map;
mod menu;
mod modules;
mod net;
mod page;
mod paint;
mod places;
mod reader;
mod shell;
mod socket;
mod shadow;
mod style;
mod tabhost;
mod trackers;
mod vector;
mod visit;
mod webfont;
mod idb;
mod workers;
#[cfg(test)]
mod tests;
mod xml;

use std::time::Instant;
use url::Url;

const USAGE: &str = "\
Usage: browser [OPTIONS] [URL]

Options:
  --screenshot=FILE     Render URL to a PNG and exit (no window)
  --window-size=W,H     Viewport size in CSS pixels (default 1024,768)
  --window-screenshot=FILE  Render the whole window, tabs and toolbar included, to a PNG (one tab per URL)
  --window-menu=NAME    With --window-screenshot: with this menu open (File, Edit, View, History,
                        Bookmarks, Help, or Page for the one a press of the other button opens)
  --device-scale-factor=N  Pixels per CSS pixel in screenshots (default 1)
  --zoom=PERCENT        In the window (and with --window-screenshot): show the page this much larger or smaller (30 to 500)
  --full-page           With --screenshot: capture the whole document height
  --dump-text           Print the document's text content and exit
  --dump-layout         Print the laid-out box tree and exit
  --eval=CODE           Evaluate JavaScript once the page has loaded and print the result
  --wait=SECONDS        With --eval: keep the page running and painted, in real time, until the
                        result is not empty and stays the same, for at most this long
  --no-script           Do not run the page's scripts
  --reader              With --screenshot or --dump-text: only the article of the page, set to be read
  --private             Keep nothing of this session: cookies, storage and the cache stay in memory
  --proxy=URL           Reach the network through a go-between, such as http://user:pass@host:3128
                        (or set SWISH_PROXY, HTTPS_PROXY or ALL_PROXY); the machine itself is reached directly
  --ca-file=FILE        Also trust the certificates in this PEM file (or set SWISH_CA_FILE)
  --allow-trackers      Let pages ask the hosts that follow people from site to site
  --console             Print console output and script errors to stderr
  --devtools[=PANE]     Open the window with the developer tools showing (console, elements, network,
                        sources or storage); with --window-screenshot they are in the picture
  --dump-dom            Print the document as the developer tools show it, as an indented tree, and exit
  --dump-network        Print the requests the page made (method, status, type, size, time, address) and exit
  --inspect=SELECTOR    Print the box, the matching style rules and the computed style of the first
                        element a CSS selector matches, and exit
  --visit=FILE          Load every address in a file, one after another, and print a line of JSON for each
                        (with --screenshot=DIR, also a picture of each in that directory)
  --query=SELECTOR      Print the text of the first element matching a CSS selector and exit
  --headless            Never open a window
  --timing              Print per-phase timings as JSON on stderr
  --hold-ms=N           Stay alive N ms after rendering (for memory measurement)
  --load-extension=PATH[,PATH]  Use a Chrome or Firefox extension for this run (.crx, .xpi, .zip or folder)
  --install-extension=PATH  Install an extension into the profile, then exit
  --remove-extension=ID     Remove an installed extension, then exit
  --list-extensions     Print the installed extensions and exit
  --version             Print version and exit
";

pub fn to_url(arg: &str) -> Url {
    if let Ok(u) = Url::parse(arg) {
        // "C:\path" parses as scheme "c"; treat single-letter schemes as paths.
        if u.scheme().len() > 1 {
            return u;
        }
    }
    let p = std::path::Path::new(arg);
    if p.exists() {
        if let Ok(abs) = std::fs::canonicalize(p) {
            if let Ok(u) = Url::from_file_path(&abs) {
                return u;
            }
        }
    }
    Url::parse(&format!("https://{arg}")).unwrap_or_else(|_| Url::parse("about:blank").unwrap())
}

fn write_png(path: &str, canvas: &paint::Canvas) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| format!("{path}: {e}"))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), canvas.w as u32, canvas.h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    let mut rgb = Vec::with_capacity(canvas.px.len() * 3);
    for &p in &canvas.px {
        rgb.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
    }
    w.write_image_data(&rgb).map_err(|e| e.to_string())?;
    w.finish().map_err(|e| e.to_string())
}

/// A program made for windows is given no console. Started from one, it joins it, so that what it
/// prints is read there; what was sent to a file or another program goes there as it always did.
#[cfg(windows)]
fn console() {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(process: u32) -> i32;
        fn GetStdHandle(which: u32) -> isize;
        fn SetStdHandle(which: u32, handle: isize) -> i32;
        fn CreateFileW(name: *const u16, access: u32, share: u32, security: *const c_void, how: u32, flags: u32, template: isize) -> isize;
    }
    const PARENT: u32 = u32::MAX;
    let (read, write, share, existing): (u32, u32, u32, u32) = (0x8000_0000, 0x4000_0000, 3, 3);
    // SAFETY: plain calls into the system with constants and a NUL-terminated name that outlives
    // the call; the handles they return are checked before they are used.
    unsafe {
        if AttachConsole(PARENT) == 0 {
            return;
        }
        for (which, name) in [(-10i32 as u32, "CONIN$"), (-11i32 as u32, "CONOUT$"), (-12i32 as u32, "CONOUT$")] {
            // Only what is not already going somewhere.
            let now = GetStdHandle(which);
            if now != 0 && now != -1 {
                continue;
            }
            let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
            let handle = CreateFileW(wide.as_ptr(), read | write, share, std::ptr::null(), existing, 0, 0);
            if handle != 0 && handle != -1 {
                SetStdHandle(which, handle);
            }
        }
    }
}

fn main() {
    #[cfg(windows)]
    console();
    // Pages nest deeply: without a window they need the room the window's page threads have.
    let headless = !std::env::args().any(|a| a.starts_with("--devtools")) && std::env::args().any(|a| ["--headless", "--screenshot", "--dump-text", "--dump-layout", "--dump-dom", "--dump-network", "--inspect", "--query", "--eval", "--visit"].iter().any(|h| a.starts_with(h)));
    if !headless {
        return run();
    }
    match std::thread::Builder::new().stack_size(64 << 20).spawn(run) {
        Ok(t) => {
            if t.join().is_err() {
                std::process::exit(101);
            }
        }
        Err(_) => run(),
    }
}

fn run() {
    let start = Instant::now();
    let mut screenshot: Option<String> = None;
    let mut size = (1024u32, 768u32);
    let mut scale = 1.0f32;
    let (mut dump_text, mut timing, mut full_page, mut dump_layout) = (false, false, false, false);
    let mut reader = false;
    let mut target: Option<String> = None;
    let mut wait: Option<f64> = None;
    let mut hold_ms = 0u64;
    let mut query: Option<String> = None;
    let mut visit: Option<String> = None;
    let mut window_shot: Option<String> = None;
    let mut window_menu: Option<String> = None;
    let mut zoom = 1.0f32;
    let mut targets: Vec<String> = Vec::new();
    let mut session_exts: Vec<String> = Vec::new();
    let mut list_exts = false;
    let (mut dump_dom, mut dump_network) = (false, false);

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        let mut value = |name: &str| -> Option<String> {
            if let Some(v) = a.strip_prefix(&format!("{name}=")) {
                Some(v.to_string())
            } else if a == name {
                i += 1;
                args.get(i).cloned()
            } else {
                None
            }
        };
        if let Some(v) = value("--window-screenshot") {
            window_shot = Some(v);
        } else if let Some(v) = value("--window-menu") {
            window_menu = Some(v);
        } else if let Some(v) = value("--zoom") {
            zoom = v.trim_end_matches('%').parse::<f32>().ok().map(|p| (p / 100.0).clamp(0.3, 5.0)).unwrap_or(1.0);
        } else if let Some(v) = value("--screenshot") {
            screenshot = Some(v);
        } else if let Some(v) = value("--device-scale-factor") {
            scale = v.parse::<f32>().ok().filter(|s| *s > 0.0 && *s <= 8.0).unwrap_or(1.0);
        } else if let Some(v) = value("--window-size") {
            let mut it = v.split([',', 'x']).filter_map(|s| s.trim().parse::<u32>().ok());
            if let (Some(w), Some(h)) = (it.next(), it.next()) {
                size = (w.clamp(1, 16384), h.clamp(1, 16384));
            }
        } else if let Some(v) = value("--load-extension") {
            session_exts.extend(v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()));
        } else if let Some(v) = value("--install-extension") {
            match ext::install(std::path::Path::new(&v)) {
                Ok(e) => println!("installed {} {} ({})", e.name, e.version, e.id),
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
            }
            return;
        } else if let Some(v) = value("--remove-extension") {
            match ext::remove(&v) {
                Ok(true) => println!("removed {v}"),
                Ok(false) => {
                    eprintln!("error: {v} is not installed");
                    std::process::exit(1);
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
            }
            return;
        } else if a == "--list-extensions" {
            list_exts = true;
        } else if let Some(v) = value("--hold-ms") {
            hold_ms = v.parse().unwrap_or(0);
        } else if a == "--dump-text" {
            dump_text = true;
        } else if let Some(v) = value("--query") {
            query = Some(v);
        } else if let Some(v) = value("--visit") {
            visit = Some(v);
        } else if let Some(v) = value("--eval") {
            *js::EVAL.lock().unwrap() = Some(v);
        } else if let Some(v) = value("--wait") {
            wait = v.parse::<f64>().ok().filter(|s| *s > 0.0);
            js::PATIENCE.fetch_max(wait.unwrap_or(0.0) as u64, std::sync::atomic::Ordering::Relaxed);
        } else if let Some(v) = value("--proxy") {
            let _ = net::PROXY.set(v);
        } else if let Some(v) = value("--ca-file") {
            let _ = net::CA_FILE.set(v);
        } else if a == "--private" || a == "--incognito" {
            ext::PRIVATE.store(true, std::sync::atomic::Ordering::Relaxed);
        } else if a == "--reader" {
            reader = true;
        } else if a == "--allow-trackers" {
            trackers::ALLOWED.store(true, std::sync::atomic::Ordering::Relaxed);
        } else if a == "--no-script" {
            js::NO_SCRIPT.store(true, std::sync::atomic::Ordering::Relaxed);
        } else if a == "--console" {
            js::CONSOLE.store(true, std::sync::atomic::Ordering::Relaxed);
        } else if a == "--devtools" || a.starts_with("--devtools=") {
            devtools::watch_all();
            *devtools::SHOW.lock().unwrap() = Some(a.strip_prefix("--devtools=").unwrap_or("console").to_string());
        } else if a == "--dump-dom" {
            dump_dom = true;
        } else if a == "--dump-network" {
            devtools::watch_all();
            dump_network = true;
        } else if let Some(v) = value("--inspect") {
            *devtools::INSPECT.lock().unwrap() = Some(v);
        } else if a == "--dump-layout" {
            dump_layout = true;
        } else if a == "--timing" {
            timing = true;
        } else if a == "--full-page" {
            full_page = true;
        } else if a == "--version" || a == "-V" {
            // Builds made by CI say which commit they are of.
            let commit = option_env!("GITHUB_SHA").and_then(|c| c.get(..7)).map(|c| format!(" ({c})")).unwrap_or_default();
            println!("Swish {}{commit}", env!("CARGO_PKG_VERSION"));
            return;
        } else if a == "--help" || a == "-h" {
            print!("{USAGE}");
            return;
        } else if a.starts_with("--") {
            // Unknown flags are accepted for command-line compatibility.
        } else {
            target = Some(a.clone());
            targets.push(a.clone());
        }
        i += 1;
    }

    ext::load_installed();
    for p in &session_exts {
        match ext::Extension::load(std::path::Path::new(p)) {
            Ok(e) => {
                ext::add(e);
            }
            Err(e) => eprintln!("extension {p}: {e}"),
        }
    }
    if list_exts {
        for e in ext::all() {
            println!("{}\t{}\t{}\tManifest V{}", e.id, e.name, e.version, e.manifest_version);
        }
        return;
    }

    let url = target.as_deref().map(to_url).unwrap_or_else(|| Url::parse("about:blank").unwrap());

    if let Some(path) = &window_shot {
        let urls: Vec<Url> = if targets.is_empty() { vec![url.clone()] } else { targets.iter().map(|t| to_url(t)).collect() };
        let canvas = shell::snapshot(&urls, size, scale, zoom, window_menu.as_deref());
        if let Err(e) = write_png(path, &canvas) {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
        return;
    }

    // Without a window there is always something to work out, if only so that the page runs.
    // What the developer tools know can be printed without a window.
    let inspect = devtools::INSPECT.lock().unwrap().clone().filter(|_| window_shot.is_none() && devtools::SHOW.lock().unwrap().is_none());
    let dev = dump_dom || dump_network || inspect.is_some();
    let asked = screenshot.is_some() || dump_text || dump_layout || query.is_some() || visit.is_some() || dev;
    if !asked && std::env::args().any(|a| a.starts_with("--headless")) {
        if let Ok(mut e) = js::EVAL.lock() {
            e.get_or_insert_with(|| "''".to_string());
        }
    }
    let has_eval = js::EVAL.lock().map(|e| e.is_some()).unwrap_or(false);
    if screenshot.is_none() && !dump_text && !dump_layout && query.is_none() && visit.is_none() && !has_eval && !dev {
        // A private session reads no cookies from the disk and writes none, nor anything to the cache.
        cookies::PERSIST.store(!ext::private(), std::sync::atomic::Ordering::Relaxed);
        shell::run(url, size, zoom);
        cookies::flush();
        return;
    }

    if let Some(path) = &visit {
        match std::fs::read_to_string(path) {
            Ok(list) => visit::run(&list, screenshot.as_deref(), size),
            Err(e) => {
                eprintln!("error: {path}: {e}");
                std::process::exit(1);
            }
        }
        return;
    }
    css::set_device_scale(scale);
    if let (Some(limit), true) = (wait, has_eval) {
        let code = js::EVAL.lock().ok().and_then(|mut e| e.take()).unwrap_or_default();
        let (answer, canvas) = visit::watch(&url, &code, std::time::Duration::from_secs_f64(limit), size);
        println!("{answer}");
        if let Some(Err(e)) = screenshot.as_deref().map(|p| write_png(p, &canvas)) {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
        return;
    }
    let mut fonts = font::Fonts::new();
    let mut net = net::Net::default();
    let (vw, vh) = (size.0 as f32, size.1 as f32);
    let mut page = page::Page::load(&url, &mut net, &mut fonts, vw, vh);
    if reader {
        match reader::page(&page.dom, &page.base, &page.title) {
            Some(html) => page = page::Page::from_html(&url, &html, &mut net, &mut fonts, vw, vh),
            None => eprintln!("There is no article on this page to show by itself"),
        }
    }
    if dump_text {
        if let Some(body) = page.dom.find_tag("body") {
            println!("{}", page.dom.text_content(body).trim());
        }
    }
    if let Some(q) = &query {
        if let Some(sel) = css::parse_selector(&css::tokenize(q)) {
            let hit = page.dom.descendants(dom::Dom::ROOT).into_iter().find(|&n| style::matches(&page.dom, n, &sel, sel.compounds.len() - 1));
            if let Some(n) = hit {
                println!("{}", page.dom.text_content(n).trim());
            }
        } else {
            eprintln!("error: invalid selector");
            std::process::exit(2);
        }
    }
    if dump_dom {
        print!("{}", devtools::dump_dom(&page.dom));
    }
    if dump_network {
        print!("{}", devtools::dump_network());
    }
    if let Some(sel) = &inspect {
        match devtools::query(&page.dom, sel) {
            Some(n) => print!("{}", devtools::describe(&devtools::inspect(&page, &mut net, n))),
            None => {
                eprintln!("error: nothing matches {sel}");
                std::process::exit(2);
            }
        }
    }
    if dump_layout {
        if let Some(root) = &page.root {
            let mut out = String::new();
            layout::dump(root, &page.dom, 0, &mut out);
            print!("{out}");
        }
    }
    let mut encode_ms = 0.0;
    if let Some(path) = &screenshot {
        let h = if full_page { (page.height.ceil() as usize).clamp(1, 32768) } else { size.1 as usize };
        let mut canvas = paint::Canvas::new((size.0 as f32 * scale).round() as usize, (h as f32 * scale).round() as usize);
        canvas.scale = scale;
        let scroll = if full_page { 0.0 } else { page.fragment_scroll(vh) };
        page.paint(&mut canvas, &mut fonts, 0.0, scroll);
        let t = Instant::now();
        if let Err(e) = write_png(path, &canvas) {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
        encode_ms = t.elapsed().as_secs_f64() * 1000.0;
    }
    if hold_ms > 0 {
        std::thread::sleep(std::time::Duration::from_millis(hold_ms));
    }
    if timing {
        let t = page.timing;
        eprintln!(
            "{{\"fetch_ms\":{:.3},\"parse_ms\":{:.3},\"style_ms\":{:.3},\"layout_ms\":{:.3},\"paint_ms\":{:.3},\"script_ms\":{:.3},\"encode_ms\":{:.3},\"total_ms\":{:.3},\"nodes\":{},\"doc_height\":{:.0}}}",
            t.fetch_ms,
            t.parse_ms,
            t.style_ms,
            t.layout_ms,
            t.paint_ms,
            t.script_ms,
            encode_ms,
            start.elapsed().as_secs_f64() * 1000.0,
            page.dom.nodes.len(),
            page.height
        );
    }
    // The system takes all memory back at once, quicker than taking the page apart would.
    let _ = std::io::Write::flush(&mut std::io::stdout());
    std::process::exit(0);
}
