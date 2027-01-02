//! The marks of Swish, Gliss and Brio, and the pages that carry them.

use crate::layout::Image;
use std::sync::LazyLock;

const SWISH: &[u8] = include_bytes!("../assets/swish.png");
const GLISS: &[u8] = include_bytes!("../assets/gliss.png");
const BRIO: &[u8] = include_bytes!("../assets/brio.png");

/// The Swish mark, for the window to draw.
pub fn swish() -> Option<Image> {
    crate::page::decode_image(SWISH)
}

/// The icon of the window: width, height and RGBA.
pub fn icon() -> Option<(u32, u32, Vec<u8>)> {
    crate::page::decode_image(include_bytes!("../assets/icon.png")).map(|i| (i.w, i.h, i.rgba))
}

fn src(png: &[u8]) -> String {
    format!("data:image/png;base64,{}", crate::socket::base64(png))
}

const LOOK: &str = "<style>body{font-family:sans-serif;margin:0;background:#f8f7f3;color:#1b1d26;text-align:center}\
h1{font-size:44px;margin:14px 0 0;letter-spacing:-1px}.by{color:#7c7d84;margin:8px 0 34px}\
table{margin:0 auto;border-spacing:0;font-size:14px;color:#55565e;text-align:left}td{padding:5px 22px 5px 0}\
.with{margin:44px auto 0;font-size:13px;color:#7c7d84}.with img{vertical-align:middle;margin:0 8px 0 26px}\
.cards{display:flex;justify-content:center;gap:22px;margin:0 20px 36px}.card{width:220px;background:#1e2836;border-radius:14px;padding:26px 14px 20px;color:#fff}\
.card h2{margin:14px 0 6px;font-size:24px;letter-spacing:1px}.card p{margin:0;font-size:13px;color:#aab4c3;line-height:1.45}</style>";

const KEYS: &str = "<table>\
<tr><td><b>Alt</b> or <b>F10</b><td>Open the menus: arrows to move, <b>Enter</b> to choose, <b>Esc</b> to leave\
<tr><td><b>Shift+F10</b> or the <b>Menu</b> key<td>Open the menu for what is in hand on the page, as the other mouse button does; with <b>Shift</b> that button opens it even where a page has a menu of its own\
<tr><td><b>Ctrl+L</b><td>Type an address or a search\
<tr><td><b>Ctrl+T</b> / <b>Ctrl+W</b><td>Open or close a tab\
<tr><td><b>Ctrl+N</b> / <b>Ctrl+Shift+N</b><td>Open a new window, or a private one that keeps nothing\
<tr><td><b>Ctrl+Tab</b> / <b>Ctrl+Shift+Tab</b><td>Next or previous tab\
<tr><td><b>Alt+Left</b> / <b>Alt+Right</b><td>Back and forward\
<tr><td><b>F5</b><td>Reload\
<tr><td><b>Esc</b><td>Stop loading\
<tr><td><b>Ctrl+O</b><td>Open a file\
<tr><td><b>Ctrl++</b> / <b>Ctrl+-</b> / <b>Ctrl+0</b><td>Make the page larger or smaller, or its own size again\
<tr><td><b>Ctrl+F</b><td>Find in the page: <b>Enter</b> for the next place, <b>Shift+Enter</b> for the last, <b>Esc</b> to stop\
<tr><td><b>Ctrl+A</b> / <b>Ctrl+C</b><td>Pick all the text of the page; copy what is picked\
<tr><td><b>Ctrl+X</b> / <b>Ctrl+V</b><td>Cut from a field, or paste into it\
<tr><td><b>Ctrl+D</b> / <b>Ctrl+Shift+D</b><td>Bookmark this page, or name, move or remove its bookmark; bookmark every tab in a new folder\
<tr><td><b>Ctrl+Shift+B</b><td>Show the bookmarks bar under the toolbar, or put it away; <b>F6</b> takes the keys to the address, then to the bar, then back to the page\
<tr><td><b>Ctrl+Shift+O</b> / <b>Ctrl+H</b><td>Bookmarks; history (<b>Ctrl+Shift+Delete</b> chooses what to clear, and from how long ago)\
<tr><td><b>Ctrl+Shift+T</b><td>Open the tab or window closed last again, with where it had been, also after a restart\
<tr><td><b>Down</b> / <b>Tab</b> in the address<td>Go through the places offered; <b>Shift+Delete</b> forgets the one in hand\
<tr><td><b>F9</b><td>Show only the article of the page, or the whole page again\
<tr><td><b>F12</b><td>Developer tools: the console, the elements, the requests (<b>Ctrl+Shift+C</b> picks an element out of the page)\
<tr><td><b>Ctrl+,</b><td>Settings\
<tr><td><b>F1</b><td>Help\
</table>";

/// What a new tab shows.
pub static START_PAGE: LazyLock<String> = LazyLock::new(|| {
    format!(
        "<!DOCTYPE html><title>New Tab</title>{LOOK}<div style='padding-top:9vh'><img src='{}' width=132 height=132 alt=''><h1>Swish</h1>\
         <p class=by>A small, fast web browser, written from scratch in Rust.</p>{}{KEYS}\
         <p class=with><img src='{}' width=30 height=30 alt=''>Gliss, the engine<img src='{}' width=30 height=30 alt=''>Brio, the JavaScript engine to come</p></div>",
        src(SWISH),
        crate::places::pages::NEW_TAB,
        src(GLISS),
        src(BRIO)
    )
});

/// The `about:help` page.
pub fn help_page() -> String {
    let card = |png, name, what| format!("<div class=card><img src='{}' width=110 height=110 alt=''><h2>{name}</h2><p>{what}</p></div>", src(png));
    format!(
        "<!DOCTYPE html><title>Help</title>{LOOK}<h1 style='padding:34px 0 26px'>Help</h1><div class=cards>{}{}{}</div>{KEYS}\
         <p class=with>Version {} &middot; <a href='about:settings'>Settings</a> &middot; <a href='about:extensions'>Extensions</a> &middot; <a href='https://github.com/marksmayo/browser'>Source and roadmap</a></p>",
        card(SWISH, "Swish", "The browser: windows, tabs and everything around the page"),
        card(GLISS, "Gliss", "The engine: parses, styles, lays out and paints pages"),
        card(BRIO, "Brio", "The JavaScript engine: compiles scripts to bytecode and runs them"),
        env!("CARGO_PKG_VERSION")
    )
}

/// The `about:swish` page: what this is, and which one.
pub fn about_page() -> String {
    format!(
        "<!DOCTYPE html><title>About Swish</title>{LOOK}<div style='padding-top:9vh'><img src='{}' width=132 height=132 alt=''><h1>Swish</h1>\
         <p class=by>A small, fast web browser, written from scratch in Rust.</p>\
         <p>Version {}</p>\
         <p class=with style='margin-top:26px'><img src='{}' width=30 height=30 alt=''>Gliss, the engine<img src='{}' width=30 height=30 alt=''>Brio, the JavaScript engine</p>\
         <p class=with><a href='about:help'>Help and keyboard shortcuts</a> &middot; <a href='about:extensions'>Extensions</a> &middot; <a href='https://github.com/marksmayo/browser'>Source and roadmap</a></p></div>",
        src(SWISH),
        env!("CARGO_PKG_VERSION"),
        src(GLISS),
        src(BRIO)
    )
}
