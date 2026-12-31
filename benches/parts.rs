//! Benchmarks of the parts of Gliss that loading a page of the corpus does not single out: reading
//! style sheets, laying a page out again at another width, what scripts ask of the DOM, the pointer
//! and find-in-page, decoding pictures, and pages made here for flex, grid, text and effects.
//!
//!   python3 bench/gen_pages.py
//!   cargo bench --bench parts

use divan::Bencher;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use swish::{css, ext, font::Fonts, net::Net, page, page::Page, paint::Canvas};
use url::Url;

/// As in the browser.
#[global_allocator]
static POOL: brio::pool::Pool = brio::pool::Pool;

/// The window size of `bench/run.py`.
const W: f32 = 1024.0;
const H: f32 = 768.0;

fn main() {
    // Nothing is read from the disk or written to it: no cookies, storage or cache.
    ext::PRIVATE.store(true, std::sync::atomic::Ordering::Relaxed);
    divan::main();
}

/// A page of the corpus of `bench/gen_pages.py`.
fn corpus(name: &str) -> (Url, String) {
    let path: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("bench/pages").join(format!("{name}.html"));
    let html = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}; generate the pages with `python3 bench/gen_pages.py`", path.display()));
    (Url::from_file_path(path.canonicalize().unwrap()).unwrap(), html)
}

fn here() -> Url {
    Url::parse("https://bench.example/page.html").unwrap()
}

/// A loaded page, and fonts that have been looked for once already.
fn loaded(url: &Url, html: &str) -> (Page, Fonts) {
    let mut fonts = Fonts::new();
    let page = Page::from_html(url, html, &mut Net::default(), &mut fonts, W, H);
    (page, fonts)
}

/// A style sheet of so many rules, with the kinds of selectors and values that sheets on the web have.
fn sheet(rules: usize) -> String {
    let mut s = String::from(":root { --gap: 8px; --ink: #223; --accent: rgb(40 90 200 / 0.9) }\n");
    for i in 0..rules {
        let _ = match i % 6 {
            0 => writeln!(s, ".card-{i} > .title:hover, .card-{i} .title:focus-visible {{ color: var(--accent); margin: 0 auto calc(var(--gap) * 2); font: 600 1.{}rem/1.4 system-ui, sans-serif }}", i % 9),
            1 => writeln!(s, "#item{i}::before {{ content: \"\\201C\"; background: linear-gradient(to right, #fff {}%, rgba(0, 0, 0, 0.1)) no-repeat; border-radius: 4px 8px }}", i % 100),
            2 => writeln!(s, "ul.nav li:nth-child({}n + 1):not(.off) a[href^=\"https\"] {{ padding: {}px 1em; transition: color 0.2s ease-in-out, transform 150ms; transform: translate(2px, -1px) scale(1.05) }}", i % 5 + 2, i % 12),
            3 => writeln!(s, "@media (min-width: {}px) and (max-width: 1600px) {{ .grid-{i} {{ display: grid; grid-template-columns: repeat(auto-fill, minmax(12rem, 1fr)); gap: var(--gap) }} }}", 300 + i % 900),
            4 => writeln!(s, ".box{i}, .box{i} + p ~ span {{ box-shadow: 0 1px 3px rgba(0,0,0,.2), inset 0 0 0 1px hsl({} 60% 50%); width: clamp(10rem, 50%, 40rem); z-index: {} !important }}", i % 360, i % 10),
            _ => writeln!(s, "@supports (display: flex) {{ .row{i} {{ display: flex; flex: 1 1 0%; align-items: center; justify-content: space-between; border: 1px solid currentColor }} }}"),
        };
    }
    s
}

/// A style sheet from its text to its rules.
#[divan::bench(args = [200, 2000])]
fn parse_css(bencher: Bencher, rules: usize) {
    let text = sheet(rules);
    bencher.bench_local(|| css::parse_stylesheet(&text));
}

/// A loaded page laid out again for a window of another width, as when the window is resized: the
/// cascade, for what depends on the window, and layout.
#[divan::bench(args = ["article", "table", "floats", "inline", "positioned", "forms", "big"])]
fn relayout(bencher: Bencher, name: &str) {
    let (url, html) = corpus(name);
    let (mut page, mut fonts) = loaded(&url, &html);
    let mut net = Net::default();
    let mut narrow = false;
    bencher.bench_local(|| {
        narrow = !narrow;
        page.layout(&mut net, &mut fonts, if narrow { 800.0 } else { W }, H);
    });
}

/// A loaded page painted where it has been scrolled half way down.
#[divan::bench(args = ["article", "table", "big", "images"])]
fn paint_scrolled(bencher: Bencher, name: &str) {
    let (url, html) = corpus(name);
    let (mut page, mut fonts) = loaded(&url, &html);
    let middle = ((page.height - H) / 2.0).max(0.0);
    bencher.with_inputs(|| Canvas::new(W as usize, H as usize)).bench_local_refs(|canvas| page.paint(canvas, &mut fonts, 0.0, middle));
}

/// What scripts ask of the DOM: the page `benches/dom.html` and the pieces of work in it, each with
/// what it counts, which is what other browsers count too.
const DOM_PAGE: &str = include_str!("dom.html");
const WORK: [(&str, &str); 8] =
    [("build", "1504"), ("query", "19380"), ("markup", "118200"), ("styles", "7750"), ("measure", "10896"), ("classes", "1500"), ("events", "900"), ("walk", "10279")];

#[divan::bench(args = ["build", "query", "markup", "styles", "measure", "classes", "events", "walk"])]
fn dom(bencher: Bencher, name: &str) {
    let want = WORK.iter().find(|w| w.0 == name).expect("a piece of work").1;
    // A page that stays, as a tab's does: its scripts are there to be asked.
    let mut fonts = Fonts::new();
    let mut net = Net::default();
    let mut page = Page::live_from_html(&here(), DOM_PAGE, &mut net, &mut fonts, W, H);
    let call = format!("work.{name}()");
    assert_eq!(page.ask(&call, &mut net, &mut fonts), want, "{name} counted otherwise");
    bencher.bench_local(|| page.ask(&call, &mut net, &mut fonts));
}

/// The pointer moved across a page: what is under it found, and what it hovers over told.
#[divan::bench(args = ["article", "table", "nested", "positioned"])]
fn hover(bencher: Bencher, name: &str) {
    let (url, html) = corpus(name);
    let (mut page, mut fonts) = loaded(&url, &html);
    let mut net = Net::default();
    bencher.bench_local(|| {
        for i in 0..64 {
            let (x, y) = (16.0 + (i % 8) as f32 * 124.0, 12.0 + (i / 8) as f32 * 93.0);
            divan::black_box(page.pointer_move(&mut net, &mut fonts, x, y));
        }
    });
}

/// A word looked for in a page, and the next place it is found gone to.
#[divan::bench(args = ["article", "big"])]
fn find(bencher: Bencher, name: &str) {
    let (url, html) = corpus(name);
    let (mut page, mut fonts) = loaded(&url, &html);
    let mut net = Net::default();
    bencher.bench_local(|| divan::black_box(page.seek(&mut net, &mut fonts, "the", 1)));
}

/// A picture of 512 by 512 with shapes in it, in a format.
fn picture(kind: &str) -> Vec<u8> {
    const N: usize = 512;
    let at = |x: usize, y: usize| -> [u8; 3] {
        let ring = ((x as i32 - 256).pow(2) + (y as i32 - 256).pow(2)) / 900 % 3;
        [(x / 2) as u8, (y / 2) as u8, (ring * 100) as u8]
    };
    let mut out = Vec::new();
    if kind == "png" {
        let mut enc = png::Encoder::new(&mut out, N as u32, N as u32);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().unwrap();
        let rgb: Vec<u8> = (0..N * N).flat_map(|i| at(i % N, i / N)).collect();
        w.write_image_data(&rgb).unwrap();
        w.finish().unwrap();
    } else {
        // 64 colours, and each pixel the nearest of them.
        let palette: Vec<u8> = (0..64u8).flat_map(|i| [(i & 3) * 85, ((i >> 2) & 3) * 85, ((i >> 4) & 3) * 85]).collect();
        let mut enc = gif::Encoder::new(&mut out, N as u16, N as u16, &palette).unwrap();
        let pixels: Vec<u8> = (0..N * N).map(|i| at(i % N, i / N)).map(|[r, g, b]| (r / 64) | (g / 64) << 2 | (b / 64) << 4).collect();
        let frame = gif::Frame { width: N as u16, height: N as u16, buffer: pixels.into(), ..gif::Frame::default() };
        enc.write_frame(&frame).unwrap();
    }
    out
}

/// A picture from its bytes to its pixels.
#[divan::bench(args = ["png", "gif"])]
fn decode(bencher: Bencher, kind: &str) {
    let bytes = picture(kind);
    assert!(page::decode_image(&bytes).is_some(), "the {kind} was not read");
    bencher.bench_local(|| page::decode_image(&bytes));
}

/// Pages made here for what the corpus has little of.
fn made(name: &str) -> String {
    let mut s = String::from("<!DOCTYPE html><meta charset=utf-8><style>body { margin: 8px; font: 14px/1.4 sans-serif }");
    match name {
        // Rows of items that grow, shrink and wrap, some of them rows themselves.
        "flex" => {
            s += ".row { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; margin-bottom: 6px } .row > div { flex: 1 1 90px; padding: 4px; border: 1px solid #99a } \
                  .row > .wide { flex: 3 2 200px } .col { display: flex; flex-direction: column; justify-content: space-between; min-height: 60px } .end { align-self: flex-end; order: -1 }</style>";
            for r in 0..60 {
                s += "<div class=row>";
                for i in 0..12 {
                    let _ = match i % 4 {
                        0 => write!(s, "<div class=wide>wide item {r}.{i} with words enough to wrap</div>"),
                        1 => write!(s, "<div class=col><span>top {i}</span><span>bottom</span></div>"),
                        2 => write!(s, "<div class=end>end {i}</div>"),
                        _ => write!(s, "<div>item {i}</div>"),
                    };
                }
                s += "</div>";
            }
        }
        // Grids with tracks of several kinds, items across more than one of them, and named areas.
        "grid" => {
            s += ".g { display: grid; grid-template-columns: 120px repeat(4, minmax(60px, 1fr)) auto; grid-auto-rows: minmax(24px, auto); gap: 4px 8px; margin-bottom: 8px } .g > div { border: 1px solid #a99; padding: 2px } \
                  .two { grid-column: span 2 } .tall { grid-row: span 2 } .last { grid-column: -2 / -1 } \
                  .areas { display: grid; grid-template: \"head head\" auto \"side main\" 1fr \"foot foot\" auto / 200px 1fr; gap: 4px } .h { grid-area: head } .s { grid-area: side } .m { grid-area: main } .f { grid-area: foot }</style>";
            for g in 0..25 {
                s += "<div class=g>";
                for i in 0..36 {
                    let class = match i % 9 { 2 => " class=two", 5 => " class=tall", 8 => " class=last", _ => "" };
                    let _ = write!(s, "<div{class}>cell {g}.{i}</div>");
                }
                s += "</div><div class=areas><div class=h>head</div><div class=s>side</div><div class=m>main part with a line of text in it</div><div class=f>foot</div></div>";
            }
        }
        // Paragraphs of words in several styles, sizes and scripts, justified and with breaks.
        "text" => {
            s += "p { text-align: justify; margin: 0 0 8px } .n { width: 300px; hyphens: auto; word-break: break-word } em { letter-spacing: 1px } .big { font-size: 22px } code { font-family: monospace; white-space: pre }</style>";
            for p in 0..120 {
                let _ = write!(s, "<p{}>", if p % 3 == 0 { " class=n" } else { "" });
                for w in 0..40 {
                    let _ = match w % 10 {
                        0 => write!(s, "<b>bold{p}</b> "),
                        3 => write!(s, "<em>spaced words</em> "),
                        5 => write!(s, "<span class=big>Larger</span> "),
                        7 => write!(s, "<code>x = {w};</code> "),
                        8 => write!(s, "caf\u{e9} na\u{ef}ve \u{3b1}\u{3b2}\u{3b3} \u{43f}\u{440}\u{438}\u{432}\u{435}\u{442} "),
                        9 => write!(s, "supercalifragilisticexpialidocious{w} "),
                        _ => write!(s, "plain words of text "),
                    };
                }
                s += "</p>";
            }
        }
        // Boxes with what costs most to paint: gradients, shadows, round corners, opacity, transforms, filters.
        _ => {
            s += ".b { display: inline-block; width: 110px; height: 70px; margin: 8px; border-radius: 14px; border: 2px solid #446 } \
                  .a { background: linear-gradient(135deg, #f06, #48f 60%, #fd0) } .c { background: radial-gradient(circle at 30% 30%, #fff, #284) ; box-shadow: 0 4px 12px rgba(0, 0, 0, 0.4) } \
                  .d { background: conic-gradient(red, yellow, lime, aqua, blue, magenta, red); opacity: 0.7; transform: rotate(8deg) scale(0.9) } \
                  .e { background: #268; box-shadow: inset 0 0 10px #000, 0 0 0 4px rgba(255, 200, 0, 0.5); filter: blur(1px) } .f { background: repeating-linear-gradient(45deg, #333 0 6px, #eee 6px 12px); clip-path: circle(45%) }</style>";
            for i in 0..90 {
                let _ = write!(s, "<div class=\"b {}\"></div>", ["a", "c", "d", "e", "f"][i % 5]);
            }
        }
    }
    s
}

/// One of the pages made here from its HTML to its boxes laid out.
#[divan::bench(args = ["flex", "grid", "text", "effects"])]
fn load_made(bencher: Bencher, name: &str) {
    let (url, html) = (here(), made(name));
    let mut fonts = loaded(&url, &html).1;
    bencher.with_inputs(Net::default).bench_local_values(|mut net| Page::from_html(&url, &html, &mut net, &mut fonts, W, H));
}

/// One of the pages made here painted into the pixels of the window.
#[divan::bench(args = ["flex", "grid", "text", "effects"])]
fn paint_made(bencher: Bencher, name: &str) {
    let (mut page, mut fonts) = loaded(&here(), &made(name));
    bencher.with_inputs(|| Canvas::new(W as usize, H as usize)).bench_local_refs(|canvas| page.paint(canvas, &mut fonts, 0.0, 0.0));
}
