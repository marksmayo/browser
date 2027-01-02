//! Gliss, the engine of Swish: the page, its parsers, style, layout and painting, and the browser
//! around them. `main.rs` is the program; benchmarks in `benches` use the engine directly.

pub mod anim;
pub mod apart;
pub mod apps;
pub mod audio;
pub mod brand;
pub mod cache;
pub mod computed;
pub mod breaks;
pub mod canvas;
pub mod colour;
pub mod cookies;
pub mod csp;
pub mod css;
pub mod cssx;
pub mod devtools;
pub mod dialogs;
pub mod downloads;
pub mod smil;
pub mod svg;
pub mod rare;
pub mod svgcss;
pub mod svgdom;
pub mod svgfilter;
pub mod svgtext;
pub mod dates;
pub mod dom;
pub mod editing;
pub mod effects;
pub mod emoji;
pub mod entities;
pub mod events;
pub mod ext;
pub mod favicon;
pub mod fields;
pub mod caret;
pub mod files;
pub mod font;
#[cfg(test)]
pub(crate) mod fontkit;
pub mod frames;
pub mod clip;
pub mod find;
pub mod forms;
pub mod gridcss;
pub mod halt;
pub mod hoard;
pub mod html;
pub mod interact;
pub mod js;
pub mod jpeg;
pub mod layout;
pub mod loads;
pub mod manifest;
pub mod look;
pub mod map;
pub mod menu;
pub mod modules;
pub mod net;
pub mod page;
pub mod paint;
pub mod pdf;
pub mod places;
pub mod policy;
pub mod pickers;
pub mod print;
pub mod raster;
pub mod reader;
pub mod rtc;
pub mod sandbox;
pub mod scroll;
pub mod select;
pub mod service;
pub mod settings;
pub mod shape;
pub mod shell;
pub mod socket;
pub mod shadow;
pub mod picking;
pub mod floats;
pub mod spell;
pub mod stops;
pub mod suffixes;
pub mod style;
pub mod tabhost;
pub mod trackers;
pub mod trail;
pub mod validity;
pub mod vector;
pub mod visit;
pub mod webfont;
pub mod idb;
pub mod ime;
mod installed;
pub mod workers;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod servicetests;
pub mod xml;
pub mod xmldoc;
pub mod xmlout;
pub mod xpath;
pub mod zstd;
pub mod charsets;

use url::Url;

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

pub fn write_png(path: &str, canvas: &paint::Canvas) -> Result<(), String> {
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
