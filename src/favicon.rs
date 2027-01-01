//! The small pictures of sites: fetched once a page has loaded, kept in the profile folder (no
//! more than two thousand of them), and drawn on tabs, on the bookmarks bar, in the menus and in
//! the browser's own pages.
//!
//! A page names its picture with `<link rel=icon>`; one that names none may still have one at
//! `/favicon.ico`. PNG, SVG and the rest are read as any picture is; `.ico` files are read here.
//! Each is kept as a PNG no more than 32 pixels a side, one for a site.

use crate::map::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use url::Url;

/// No picture is kept larger than this a side.
const SIDE: u32 = 32;
/// And no more of them on the disk than this.
const MOST: usize = 2000;

pub struct Icon {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
    /// The same as a PNG file.
    png: Vec<u8>,
}

struct Known {
    /// By site: its picture, or that it is known to have none.
    icons: HashMap<String, Option<Arc<Icon>>>,
    /// The sites whose picture has been asked for since the browser began.
    tried: HashSet<String>,
}

static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
static GEN: AtomicU64 = AtomicU64::new(0);

/// A number that changes whenever a picture arrives.
pub fn generation() -> u64 {
    GEN.load(Ordering::Relaxed)
}

fn known<R>(f: impl FnOnce(&mut Known) -> R) -> R {
    let mut k = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    f(k.get_or_insert_with(|| Known { icons: HashMap::default(), tried: HashSet::default() }))
}

/// The site an address belongs to, as pictures are kept: its host, or nothing for what has none.
fn site(url: &str) -> Option<String> {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return None;
    }
    Some(crate::places::store::host_of(url).to_ascii_lowercase()).filter(|h| !h.is_empty())
}

fn dir() -> Option<PathBuf> {
    // Tests keep their pictures in memory, and a private window writes none down.
    if cfg!(test) {
        return None;
    }
    Some(crate::ext::data_dir()?.join("favicons"))
}

fn file(site: &str) -> Option<PathBuf> {
    let h = site.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3));
    Some(dir()?.join(format!("{h:016x}.png")))
}

/// The picture of the site of an address, if one is known.
pub fn get(url: &str) -> Option<Arc<Icon>> {
    let site = site(url)?;
    if let Some(icon) = known(|k| k.icons.get(&site).cloned()) {
        return icon;
    }
    let icon = file(&site).and_then(|f| std::fs::read(f).ok()).and_then(|b| decode(&b)).map(Arc::new);
    known(|k| k.icons.insert(site, icon.clone()));
    icon
}

/// The picture of the site of an address as a `data:` address, for the browser's own pages.
pub fn data_url(url: &str) -> Option<String> {
    Some(format!("data:image/png;base64,{}", crate::socket::base64(&get(url)?.png)))
}

fn put(site: &str, icon: Icon) {
    if let Some(f) = file(site) {
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(&f, &icon.png);
        static TIDIED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !TIDIED.swap(true, Ordering::Relaxed) {
            tidy();
        }
    }
    known(|k| k.icons.insert(site.to_string(), Some(Arc::new(icon))));
    GEN.fetch_add(1, Ordering::Relaxed);
    crate::places::nudge();
}

/// Once a session: if there are too many pictures on the disk, those not written for longest go.
fn tidy() {
    let Some(dir) = dir() else { return };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path()))).collect();
    if files.len() <= MOST {
        return;
    }
    files.sort();
    let over = files.len() - MOST * 3 / 4;
    for (_, path) in files.into_iter().take(over) {
        let _ = std::fs::remove_file(path);
    }
}

/// Take a picture that came with bookmarks from another browser, for a site that has none yet.
pub fn adopt(url: &str, data: &str) {
    let Some(site) = site(url) else { return };
    if get(url).is_some() {
        return;
    }
    let Some((_, b64)) = data.split_once(";base64,") else { return };
    if let Some(icon) = decode(&crate::net::base64_decode(b64)) {
        put(&site, icon);
    }
}

/// The pictures a page names for itself, the most fitting first, and the place where sites keep
/// one without saying so.
pub fn named(dom: &crate::dom::Dom, base: &Url) -> Vec<Url> {
    let mut found: Vec<(u32, Url)> = Vec::new();
    for n in dom.descendants(crate::dom::Dom::ROOT) {
        let Some(e) = dom.element(n).filter(|e| e.tag == "link") else { continue };
        let rel = e.attr("rel").unwrap_or("").to_ascii_lowercase();
        let apple = rel.split_whitespace().any(|r| r.starts_with("apple-touch-icon"));
        if !apple && !rel.split_whitespace().any(|r| r == "icon") {
            continue;
        }
        let Some(url) = e.attr("href").filter(|h| !h.trim().is_empty()).and_then(|h| base.join(h.trim()).ok()) else { continue };
        if !matches!(url.scheme(), "http" | "https" | "data") {
            continue;
        }
        // How large it says it is: one that scales to any size is as good as the size wanted.
        let side = e.attr("sizes").and_then(|s| s.split(['x', 'X']).next()?.trim().parse::<u32>().ok()).unwrap_or(if apple { 180 } else { SIDE + 1 });
        // The smallest that is large enough is best; then the largest of those too small.
        let cost = if side >= SIDE { side - SIDE } else { 1000 + (SIDE - side) } + if apple { 500 } else { 0 };
        found.push((cost, url));
    }
    found.sort_by_key(|f| f.0);
    let mut out: Vec<Url> = found.into_iter().map(|f| f.1).take(3).collect();
    if let Some(usual) = Some(base).filter(|b| matches!(b.scheme(), "http" | "https")).and_then(|b| b.join("/favicon.ico").ok()) {
        if !out.contains(&usual) {
            out.push(usual);
        }
    }
    out
}

/// A page has loaded: if its site has no picture yet, fetch the one it names, on a thread of its
/// own so that nothing waits for it.
pub fn wanted(page: &crate::page::Page) {
    let Some(site) = site(page.url.as_str()) else { return };
    if cfg!(test) || page.failed.is_some() || !known(|k| k.tried.insert(site.clone())) || get(page.url.as_str()).is_some() {
        return;
    }
    let from = named(&page.dom, &page.base);
    let _ = std::thread::Builder::new().name("favicon".into()).spawn(move || {
        let mut net = crate::net::Net::default();
        for url in from {
            let Ok(r) = net.fetch(&url) else { continue };
            if !(200..300).contains(&r.status) || r.bytes.len() > (2 << 20) {
                continue;
            }
            if let Some(icon) = decode(&r.bytes) {
                put(&site, icon);
                return;
            }
        }
        // It has none: that is known now, and not asked again while the browser runs.
        known(|k| k.icons.insert(site, None));
    });
}

/// Read a picture of any kind and make it no more than 32 pixels a side.
pub fn decode(bytes: &[u8]) -> Option<Icon> {
    let (w, h, rgba) = if bytes.starts_with(&[0, 0, 1, 0]) || bytes.starts_with(&[0, 0, 2, 0]) {
        ico(bytes)?
    } else {
        let img = crate::page::decode_image(bytes)?;
        (img.w, img.h, img.rgba)
    };
    if w == 0 || h == 0 || rgba.len() != (w * h * 4) as usize {
        return None;
    }
    let (w, h, rgba) = shrink(w, h, rgba);
    let mut png = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut out = enc.write_header().ok()?;
        out.write_image_data(&rgba).ok()?;
        out.finish().ok()?;
    }
    Some(Icon { w, h, rgba, png })
}

/// Make a picture small enough: each pixel of the small one is the average of those it covers.
fn shrink(w: u32, h: u32, rgba: Vec<u8>) -> (u32, u32, Vec<u8>) {
    if w <= SIDE && h <= SIDE {
        return (w, h, rgba);
    }
    let scale = (SIDE as f32 / w as f32).min(SIDE as f32 / h as f32);
    let (nw, nh) = (((w as f32 * scale).round() as u32).clamp(1, SIDE), ((h as f32 * scale).round() as u32).clamp(1, SIDE));
    let mut out = Vec::with_capacity((nw * nh * 4) as usize);
    for y in 0..nh {
        let (y0, y1) = (y * h / nh, ((y + 1) * h / nh).max(y * h / nh + 1).min(h));
        for x in 0..nw {
            let (x0, x1) = (x * w / nw, ((x + 1) * w / nw).max(x * w / nw + 1).min(w));
            // Colours count for as much as they show: a clear pixel does not darken its neighbours.
            let (mut r, mut g, mut b, mut a, mut n) = (0u32, 0u32, 0u32, 0u32, 0u32);
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let p = &rgba[((sy * w + sx) * 4) as usize..][..4];
                    let pa = p[3] as u32;
                    r += p[0] as u32 * pa;
                    g += p[1] as u32 * pa;
                    b += p[2] as u32 * pa;
                    a += pa;
                    n += 1;
                }
            }
            match a {
                0 => out.extend_from_slice(&[0, 0, 0, 0]),
                _ => out.extend_from_slice(&[(r / a) as u8, (g / a) as u8, (b / a) as u8, (a / n) as u8]),
            }
        }
    }
    (nw, nh, out)
}

/// Read an `.ico` file: several pictures of different sizes, each a PNG or a bitmap as Windows
/// keeps them. The one nearest the size wanted is taken. Answers its width, height and RGBA.
pub fn ico(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let le = |at: usize, n: usize| -> Option<usize> { Some(bytes.get(at..at + n)?.iter().rev().fold(0usize, |v, &b| (v << 8) | b as usize)) };
    let count = le(4, 2)?;
    let mut best: Option<(u32, usize, usize)> = None;
    for i in 0..count.min(64) {
        let e = 6 + 16 * i;
        let side = |at: usize| le(at, 1).map(|v| if v == 0 { 256 } else { v as u32 });
        let (w, h, bpp, size, offset) = (side(e)?, side(e + 1)?, le(e + 6, 2)?, le(e + 8, 4)?, le(e + 12, 4)?);
        let side = w.max(h);
        // The smallest that is large enough; then the largest; of two the same size, the one with more colours.
        let cost = if side >= SIDE { side - SIDE } else { 1000 + (SIDE - side) } * 64 + (32u32.saturating_sub(bpp as u32));
        if best.is_none_or(|b| cost < b.0) {
            best = Some((cost, offset, size));
        }
    }
    let (_, offset, size) = best?;
    let data = bytes.get(offset..offset.checked_add(size)?)?;
    if data.starts_with(&[0x89, b'P', b'N', b'G']) {
        let img = crate::page::decode_image(data)?;
        return Some((img.w, img.h, img.rgba));
    }
    // A bitmap: a header, the colours if they are few, the rows from the bottom up, then a row
    // of bits for each row saying which pixels are clear.
    let le = |at: usize, n: usize| -> Option<usize> { Some(data.get(at..at + n)?.iter().rev().fold(0usize, |v, &b| (v << 8) | b as usize)) };
    let (head, w, h2, bpp, packed, used) = (le(0, 4)?, le(4, 4)?, le(8, 4)?, le(14, 2)?, le(16, 4)?, le(32, 4)?);
    let h = h2 / 2;
    if head < 40 || w == 0 || h == 0 || w > 256 || h > 256 || !matches!(bpp, 1 | 4 | 8 | 24 | 32) || !matches!(packed, 0 | 3) {
        return None;
    }
    let colours = if bpp <= 8 { if used == 0 { 1 << bpp } else { used.min(256) } } else { 0 };
    let palette = data.get(head..head + colours * 4)?;
    let (stride, mask_stride) = ((w * bpp).div_ceil(32) * 4, w.div_ceil(32) * 4);
    let pixels = data.get(head + colours * 4..head + colours * 4 + stride * h)?;
    let mask = data.get(head + colours * 4 + stride * h..head + colours * 4 + stride * h + mask_stride * h);
    let mut rgba = vec![0u8; w * h * 4];
    let mut any_alpha = false;
    for y in 0..h {
        let row = &pixels[(h - 1 - y) * stride..][..stride];
        for x in 0..w {
            let (b, g, r, a) = match bpp {
                32 => (row[x * 4], row[x * 4 + 1], row[x * 4 + 2], row[x * 4 + 3]),
                24 => (row[x * 3], row[x * 3 + 1], row[x * 3 + 2], 255),
                _ => {
                    let i = match bpp {
                        8 => row[x] as usize,
                        4 => ((row[x / 2] >> (4 - 4 * (x % 2))) & 15) as usize,
                        _ => ((row[x / 8] >> (7 - x % 8)) & 1) as usize,
                    };
                    let c = palette.get(i * 4..i * 4 + 3)?;
                    (c[0], c[1], c[2], 255)
                }
            };
            any_alpha |= bpp == 32 && a != 0;
            rgba[(y * w + x) * 4..][..4].copy_from_slice(&[r, g, b, a]);
        }
    }
    // The bits say what is clear, unless the picture has its own word on that.
    if !any_alpha {
        for y in 0..h {
            for x in 0..w {
                let clear = mask.is_some_and(|m| (m[(h - 1 - y) * mask_stride + x / 8] >> (7 - x % 8)) & 1 == 1);
                rgba[(y * w + x) * 4 + 3] = if clear { 0 } else { 255 };
            }
        }
    }
    Some((w as u32, h as u32, rgba))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// An `.ico` file with one bitmap in it.
    pub fn ico_of(w: usize, h: usize, bpp: usize, palette: &[[u8; 4]], pixels: &[u8], mask: &[u8]) -> Vec<u8> {
        let mut data = Vec::new();
        data.extend_from_slice(&40u32.to_le_bytes());
        data.extend_from_slice(&(w as u32).to_le_bytes());
        data.extend_from_slice(&(h as u32 * 2).to_le_bytes());
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&(bpp as u16).to_le_bytes());
        data.extend_from_slice(&[0; 16]);
        data.extend_from_slice(&(palette.len() as u32).to_le_bytes());
        data.extend_from_slice(&[0; 4]);
        palette.iter().for_each(|c| data.extend_from_slice(c));
        data.extend_from_slice(pixels);
        data.extend_from_slice(mask);
        let mut out = vec![0, 0, 1, 0, 1, 0, w as u8, h as u8, palette.len() as u8, 0, 1, 0, bpp as u8, 0];
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&22u32.to_le_bytes());
        out.extend_from_slice(&data);
        out
    }

    /// A picture of one colour, as an `.ico` file.
    pub fn plain(r: u8, g: u8, b: u8) -> Vec<u8> {
        let pixels: Vec<u8> = (0..16 * 16).flat_map(|_| [b, g, r, 255]).collect();
        ico_of(16, 16, 32, &[], &pixels, &[0; 64])
    }

    #[test]
    fn ico_files_are_read() {
        // Two by two, a byte for each pixel naming one of three colours; rows from the bottom, padded to four bytes.
        let palette = [[0, 0, 255, 0], [0, 255, 0, 0], [255, 0, 0, 0]];
        let file = ico_of(2, 2, 8, &palette, &[2, 1, 0, 0, 0, 1, 0, 0], &[0b0100_0000, 0, 0, 0, 0, 0, 0, 0]);
        let (w, h, rgba) = ico(&file).unwrap();
        assert_eq!((w, h), (2, 2));
        // The top row is the last in the file: red, green; under it blue, and green made clear by the mask.
        assert_eq!(rgba, [255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 0, 255, 0, 0]);
        // A bit for each pixel, and four bits.
        let two = [[0, 0, 0, 0], [255, 255, 255, 0]];
        let (_, _, rgba) = ico(&ico_of(2, 1, 1, &two, &[0b0100_0000, 0, 0, 0], &[0; 4])).unwrap();
        assert_eq!(rgba, [0, 0, 0, 255, 255, 255, 255, 255]);
        let (_, _, rgba) = ico(&ico_of(2, 1, 4, &palette, &[0x21, 0, 0, 0], &[0; 4])).unwrap();
        assert_eq!(rgba, [0, 0, 255, 255, 0, 255, 0, 255]);
        // Three bytes a pixel, and four with how clear each is (when any says so).
        let (_, _, rgba) = ico(&ico_of(1, 1, 24, &[], &[10, 20, 30, 0], &[0; 4])).unwrap();
        assert_eq!(rgba, [30, 20, 10, 255]);
        let (_, _, rgba) = ico(&ico_of(1, 1, 32, &[], &[10, 20, 30, 128], &[0; 4])).unwrap();
        assert_eq!(rgba, [30, 20, 10, 128]);
        let (_, _, rgba) = ico(&ico_of(1, 1, 32, &[], &[10, 20, 30, 0], &[0; 4])).unwrap();
        assert_eq!(rgba, [30, 20, 10, 255], "a picture that calls every pixel clear means none of them");
        // Of several sizes the one nearest thirty-two is taken; a PNG inside is read as one.
        let mut png = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png, 48, 48);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&[7, 8, 9, 255].repeat(48 * 48)).unwrap();
        }
        let small = &plain(1, 2, 3)[22..];
        let mut both = vec![0, 0, 1, 0, 2, 0];
        both.extend_from_slice(&[16, 16, 0, 0, 1, 0, 32, 0]);
        both.extend_from_slice(&(small.len() as u32).to_le_bytes());
        both.extend_from_slice(&38u32.to_le_bytes());
        both.extend_from_slice(&[48, 48, 0, 0, 1, 0, 32, 0]);
        both.extend_from_slice(&(png.len() as u32).to_le_bytes());
        both.extend_from_slice(&(38 + small.len() as u32).to_le_bytes());
        both.extend_from_slice(small);
        both.extend_from_slice(&png);
        let (w, h, rgba) = ico(&both).unwrap();
        assert_eq!((w, h, &rgba[..4]), (48, 48, &[7u8, 8, 9, 255][..]));
        // Kept, it is no more than thirty-two a side, and a PNG.
        let icon = decode(&both).unwrap();
        assert_eq!((icon.w, icon.h, &icon.rgba[..4], &icon.png[1..4]), (32, 32, &[7u8, 8, 9, 255][..], &b"PNG"[..]));
        assert_eq!(decode(&icon.png).map(|i| (i.w, i.rgba.len())), Some((32, 32 * 32 * 4)));
        // What is cut short or makes no sense is no picture.
        for cut in [3, 10, 30, file.len() - 9] {
            assert!(ico(&file[..cut]).is_none(), "{cut}");
        }
        assert!(decode(b"<html>not a picture").is_none() && decode(&[0, 0, 1, 0, 0, 0]).is_none());
    }

    #[test]
    fn a_page_names_its_picture() {
        let base = Url::parse("https://site.example/dir/page.html").unwrap();
        let dom = crate::html::parse(
            "<link rel=stylesheet href=s.css><link rel='apple-touch-icon' href='/touch.png'><link rel='shortcut icon' href='old.ico'>\
             <link rel=icon sizes=192x192 href='/big.png'><link rel='ICON' sizes='32x32' href='https://cdn.example/32.png'><link rel=icon href=''>",
        );
        let urls: Vec<String> = named(&dom, &base).iter().map(Url::to_string).collect();
        assert_eq!(urls, ["https://cdn.example/32.png", "https://site.example/dir/old.ico", "https://site.example/big.png", "https://site.example/favicon.ico"]);
        assert_eq!(named(&crate::html::parse("<p>none"), &base), [Url::parse("https://site.example/favicon.ico").unwrap()]);
        assert_eq!(named(&crate::html::parse("<p>none"), &Url::parse("file:///C:/page.html").unwrap()), []);
    }

    #[test]
    fn pictures_are_kept_by_site() {
        assert!(get("https://www.pictured.example/a").is_none() && get("file:///C:/x.html").is_none() && get("about:blank").is_none());
        let before = generation();
        adopt("https://www.pictured.example/a", &format!("data:image/x-icon;base64,{}", crate::socket::base64(&plain(200, 100, 50))));
        assert!(generation() > before);
        let icon = get("http://pictured.example/another/page?x").unwrap();
        assert_eq!((icon.w, icon.h, &icon.rgba[..4]), (16, 16, &[200u8, 100, 50, 255][..]));
        assert!(data_url("https://pictured.example/").unwrap().starts_with("data:image/png;base64,iVBOR"));
        // One that is there is not replaced by what comes with bookmarks.
        adopt("https://pictured.example/", &format!("data:image/x-icon;base64,{}", crate::socket::base64(&plain(1, 1, 1))));
        assert_eq!(get("https://pictured.example/").unwrap().rgba[0], 200);
        adopt("https://unpictured.example/", "data:image/png;base64,AAAA");
        assert!(get("https://unpictured.example/").is_none());
    }
}
