//! Benchmarks of Gliss on the page corpus that `bench/run.py` times against other browsers:
//! parsing the HTML, loading a page (parse, style, scripts and layout), and painting it.
//!
//!   python3 bench/gen_pages.py
//!   cargo bench --bench render

use divan::Bencher;
use std::path::{Path, PathBuf};
use swish::{ext, font::Fonts, html, net::Net, page::Page, paint::Canvas};
use url::Url;

/// As in the browser.
#[global_allocator]
static POOL: brio::pool::Pool = brio::pool::Pool;

/// The window size of `bench/run.py`.
const W: f32 = 1024.0;
const H: f32 = 768.0;

const PAGES: [&str; 14] =
    ["blank", "article", "table", "floats", "nested", "big", "script", "selectors", "positioned", "inline", "images", "forms", "compute", "query"];

fn main() {
    // Nothing is read from the disk or written to it: no cookies, storage or cache.
    ext::PRIVATE.store(true, std::sync::atomic::Ordering::Relaxed);
    divan::main();
}

fn page(name: &str) -> (Url, String) {
    let path: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("bench/pages").join(format!("{name}.html"));
    let html = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}; generate the pages with `python3 bench/gen_pages.py`", path.display()));
    let url = Url::from_file_path(path.canonicalize().unwrap()).unwrap();
    (url, html)
}

/// Fonts that have been looked for once already, as in a browser that has shown a page.
fn fonts(url: &Url, html: &str) -> Fonts {
    let mut fonts = Fonts::new();
    Page::from_html(url, html, &mut Net::default(), &mut fonts, W, H);
    fonts
}

/// The HTML parser, from text to the document tree.
#[divan::bench(args = PAGES)]
fn parse_html(bencher: Bencher, name: &str) {
    let (_, html) = page(name);
    bencher.bench_local(|| html::parse(&html));
}

/// A page from its HTML to its boxes laid out: parsing, style sheets, the cascade, scripts and
/// layout.
#[divan::bench(args = PAGES)]
fn load(bencher: Bencher, name: &str) {
    let (url, html) = page(name);
    let mut fonts = fonts(&url, &html);
    bencher.with_inputs(Net::default).bench_local_values(|mut net| Page::from_html(&url, &html, &mut net, &mut fonts, W, H));
}

/// A loaded page painted into the pixels of the window.
#[divan::bench(args = PAGES)]
fn paint(bencher: Bencher, name: &str) {
    let (url, html) = page(name);
    let mut fonts = fonts(&url, &html);
    let mut page = Page::from_html(&url, &html, &mut Net::default(), &mut fonts, W, H);
    let scroll = page.fragment_scroll(H);
    bencher.with_inputs(|| Canvas::new(W as usize, H as usize)).bench_local_refs(|canvas| page.paint(canvas, &mut fonts, 0.0, scroll));
}
