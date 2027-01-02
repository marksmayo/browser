//! Pictures in a page (PDF 32000-1, 8.9): samples in a colour space, turned into red, green,
//! blue and alpha, at no more than about the size they are drawn.

use super::color::{cmyk, Space};
use super::doc::Doc;
use super::file::LARGEST;
use super::filter::{Codec, Decoded};
use super::object::{Dict, Obj};
use crate::layout::Image;
use std::rc::Rc;

pub enum Painted {
    Picture(Image),
    /// A stencil: how much of each pixel is painted with the colour of the moment.
    Stencil(usize, usize, Vec<u8>),
}

/// A JPEG's samples as the file model has them: grey, RGB, or four inks.
fn jpeg(data: &[u8]) -> Option<(Vec<u8>, usize, usize, usize)> {
    use zune_jpeg::zune_core::colorspace::ColorSpace;
    use zune_jpeg::zune_core::options::DecoderOptions;
    let options = DecoderOptions::default().set_max_width(65535).set_max_height(65535);
    let mut probe = zune_jpeg::JpegDecoder::new_with_options(std::io::Cursor::new(data), options);
    probe.decode_headers().ok()?;
    let input = probe.input_colorspace()?;
    let info = probe.info()?;
    let (out, n) = match input {
        ColorSpace::Luma => (ColorSpace::Luma, 1),
        ColorSpace::CMYK | ColorSpace::YCCK => (ColorSpace::CMYK, 4),
        _ => (ColorSpace::RGB, 3),
    };
    let (w, h) = (info.width as usize, info.height as usize);
    if w == 0 || h == 0 || w * h * n > LARGEST {
        return None;
    }
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(std::io::Cursor::new(data), options.jpeg_set_out_colorspace(out));
    let mut px = decoder.decode().ok()?;
    if px.len() < w * h * n {
        return None;
    }
    // The decoder turns the inks of a file written the Adobe way over; the PDF says itself
    // (in `Decode`) when they are to be, so they are turned back.
    if input == ColorSpace::YCCK {
        px.chunks_exact_mut(4).for_each(|p| p[..3].iter_mut().for_each(|v| *v = 255 - *v));
    }
    Some((px, n, w, h))
}

/// The samples of one row, each as a byte: those of sixteen bits lose their lower half.
fn unpack(src: &[u8], bpc: u32, out: &mut [u8]) {
    match bpc {
        16 => out.iter_mut().enumerate().for_each(|(i, o)| *o = src.get(i * 2).copied().unwrap_or(0)),
        1 | 2 | 4 => {
            let mask = (1u8 << bpc) - 1;
            for (i, o) in out.iter_mut().enumerate() {
                let bit = i * bpc as usize;
                *o = src.get(bit / 8).map_or(0, |b| b >> (8 - bpc as usize - bit % 8) & mask);
            }
        }
        _ => {
            let n = src.len().min(out.len());
            out[..n].copy_from_slice(&src[..n]);
            out[n..].fill(0);
        }
    }
}

/// Read a picture. `spaces` is the list of colour spaces its names may be found in; `want` is
/// about how many pixels wide and high it will be drawn.
pub fn load(doc: &Doc, dict: &Dict, mut parts: Decoded, spaces: Option<&Dict>, want: (f32, f32), depth: usize) -> Option<Painted> {
    let file = &doc.file;
    let size = |key: &str, short: &str| file.at2(dict, key, short).int().filter(|v| (1..=65535).contains(v)).map(|v| v as usize);
    let (mut w, mut h) = (size("Width", "W")?, size("Height", "H")?);
    let stencil = file.at2(dict, "ImageMask", "IM").bool() == Some(true);
    let decode = file.at2(dict, "Decode", "D").nums();
    if parts.unknown {
        return None;
    }
    if let Some((Codec::Jbig2, p)) = &parts.image {
        let shared = file.at(p, "JBIG2Globals").stream().map(|s| file.stream_bytes(s)).unwrap_or_default();
        let data = super::jbig2::decode(&parts.data, &shared, w, h)?;
        parts = Decoded { data, image: None, unknown: false };
    }
    let named = file.at2(dict, "ColorSpace", "CS");
    // Pictures that say themselves how many numbers a pixel is, where the file does not say what those are.
    let by_count = |n: usize| Rc::new([Space::Gray, Space::Rgb, Space::Rgb, Space::Cmyk].into_iter().nth(n - 1).unwrap_or(Space::Rgb));
    let (space, n, bpc, data) = match &parts.image {
        Some((Codec::Dct, _)) => {
            let (data, n, jw, jh) = jpeg(&parts.data)?;
            (w, h) = (jw, jh);
            let space = Space::load(file, &named, spaces).filter(|s| s.n() == n && !matches!(**s, Space::Pattern(_))).unwrap_or_else(|| by_count(n));
            (space, n, 8, data)
        }
        Some((Codec::Jpx, _)) => {
            let space = Space::load(file, &named, spaces);
            // Numbers that stand for colours cannot be made smaller, and are numbers again.
            let by_number = space.as_ref().is_some_and(|s| matches!(**s, Space::Indexed(_)));
            let mut p = super::jpx::decode(&parts.data, if by_number { (f32::MAX, f32::MAX) } else { want })?;
            if by_number && p.bits < 8 {
                p.data.iter_mut().for_each(|v| *v = ((*v as u32 * ((1 << p.bits) - 1) + 127) / 255) as u8);
            }
            (w, h) = (p.w, p.h);
            let space = space.filter(|s| s.n() == p.n && !matches!(**s, Space::Pattern(_))).unwrap_or_else(|| by_count(p.n));
            (space, p.n, 8, p.data)
        }
        Some(_) => return None,
        None if stencil => (Rc::new(Space::Gray), 1, 1, parts.data),
        None => {
            let space = Space::load(file, &named, spaces).filter(|s| !matches!(**s, Space::Pattern(_)) && s.n() > 0)?;
            let bpc = file.at2(dict, "BitsPerComponent", "BPC").int().filter(|b| matches!(b, 1 | 2 | 4 | 8 | 16)).unwrap_or(8) as u32;
            let n = space.n();
            (space, n, bpc, parts.data)
        }
    };
    let row = (w * n * bpc as usize).div_ceil(8);
    if data.is_empty() || w * h > 1 << 28 || row.checked_mul(h).is_none_or(|all| all > LARGEST) {
        return None;
    }
    // Made smaller as it is read, when it is drawn much smaller than it is.
    let k = ((w as f32 / want.0.max(1.0)).min(h as f32 / want.1.max(1.0)).floor() as usize).clamp(1, 64);
    let (mut ow, mut oh) = (w.div_ceil(k), h.div_ceil(k));
    let mut samples = vec![0u8; w * n];
    let line = |y: usize| data.get(y * row..).map_or(&[][..], |d| &d[..row.min(d.len())]);
    if stencil {
        // 8.9.6.2: a nought paints, unless `Decode` turns it about.
        let paints = if decode.first() == Some(&1.0) { 1 } else { 0 };
        let mut cov = vec![0u8; ow * oh];
        let mut sums = vec![(0u32, 0u32); ow];
        for y in 0..h {
            unpack(line(y), 1, &mut samples);
            for (x, &v) in samples.iter().enumerate() {
                let s = &mut sums[x / k];
                *s = (s.0 + (v == paints) as u32, s.1 + 1);
            }
            if (y + 1) % k == 0 || y + 1 == h {
                sums.iter_mut().enumerate().for_each(|(x, s)| cov[(y / k) * ow + x] = (s.0 * 255 / s.1.max(1)) as u8);
                sums.fill((0, 0));
            }
        }
        return Some(Painted::Stencil(ow, oh, cov));
    }
    let top = ((1u32 << bpc.min(8)) - 1) as f32;
    let ranges: Vec<(f32, f32)> = if decode.len() >= n * 2 { decode.chunks_exact(2).take(n).map(|p| (p[0], p[1])).collect() } else { space.decode(bpc.min(8)) };
    let plain = decode.len() < n * 2 || ranges.iter().all(|r| *r == (0.0, 1.0));
    let to8 = |c: [f32; 3]| [(c[0] * 255.0 + 0.5) as u8, (c[1] * 255.0 + 0.5) as u8, (c[2] * 255.0 + 0.5) as u8];
    let value = |v: u8, i: usize| ranges[i].0 + v as f32 / top * (ranges[i].1 - ranges[i].0);
    // One number to a pixel: every colour there can be is worked out once.
    let table: Option<Vec<[u8; 3]>> = (n == 1).then(|| (0..=top as usize).map(|v| to8(space.rgb(&[value(v as u8, 0)]))).collect());
    // 8.9.6.4: colours between these are not painted.
    let key: Option<Vec<(u8, u8)>> = match file.at(dict, "Mask") {
        Obj::Array(a) if a.len() >= n * 2 && depth == 0 => {
            let shift = if bpc == 16 { 8 } else { 0 };
            Some(a.chunks_exact(2).take(n).map(|p| ((file.resolve(&p[0]).int().unwrap_or(0) >> shift).clamp(0, 255) as u8, (file.resolve(&p[1]).int().unwrap_or(0) >> shift).clamp(0, 255) as u8)).collect())
        }
        _ => None,
    };
    let mut rgba = vec![0u8; ow * oh * 4];
    let mut sums = vec![[0u32; 5]; ow];
    let mut last: (Vec<u8>, [u8; 3]) = (Vec::new(), [0; 3]);
    let mut numbers = vec![0.0f32; n];
    // A profile works out a table for a large picture; `Decode` comes before it.
    let profile = match &*space {
        Space::Profiled(p) if p.prepare(w * h) => {
            let turned: Vec<Vec<u8>> = (0..n).map(|i| (0..=top as usize).map(|v| (value(v as u8, i).clamp(0.0, 1.0) * 255.0 + 0.5) as u8).collect()).collect();
            Some((p, turned))
        }
        _ => None,
    };
    for y in 0..h {
        unpack(line(y), bpc, &mut samples);
        for x in 0..w {
            let px = &samples[x * n..x * n + n];
            let s = &mut sums[x / k];
            s[4] += 1;
            if key.as_ref().is_some_and(|k| px.iter().zip(k).all(|(v, r)| *v >= r.0 && *v <= r.1)) {
                continue;
            }
            let c = match (&table, &*space) {
                (Some(t), _) => t[px[0] as usize],
                (_, Space::Rgb) if plain && bpc >= 8 => [px[0], px[1], px[2]],
                (_, Space::Cmyk) if plain && bpc >= 8 => to8(cmyk(px[0] as f32 / 255.0, px[1] as f32 / 255.0, px[2] as f32 / 255.0, px[3] as f32 / 255.0)),
                _ => {
                    if last.0 != px {
                        last.0.clear();
                        last.0.extend(px);
                        last.1 = if let Some((p, turned)) = &profile {
                            let mut c = [0u8; 4];
                            c.iter_mut().zip(px).zip(turned).for_each(|((c, v), t)| *c = t[*v as usize]);
                            p.quick(&c)
                        } else {
                            numbers.iter_mut().enumerate().for_each(|(i, v)| *v = value(px[i], i));
                            to8(space.rgb(&numbers))
                        };
                    }
                    last.1
                }
            };
            (s[0], s[1], s[2], s[3]) = (s[0] + c[0] as u32, s[1] + c[1] as u32, s[2] + c[2] as u32, s[3] + 1);
        }
        if (y + 1) % k == 0 || y + 1 == h {
            for (x, s) in sums.iter_mut().enumerate() {
                let o = &mut rgba[((y / k) * ow + x) * 4..][..4];
                let shown = s[3].max(1);
                o.copy_from_slice(&[(s[0] / shown) as u8, (s[1] / shown) as u8, (s[2] / shown) as u8, (s[3] * 255 / s[4].max(1)) as u8]);
                *s = [0; 5];
            }
        }
    }
    // A mask of its own (8.9.6.3), or a soft one (11.6.5.3): another picture, of any size.
    if depth == 0 {
        let soft = file.at(dict, "SMask");
        let hard = file.at(dict, "Mask");
        let alpha: Option<(usize, usize, Vec<u8>)> = if let Some(s) = soft.stream() {
            match load(doc, &s.dict, file.stream_parts(s, LARGEST), None, want, 1) {
                Some(Painted::Picture(m)) => Some((m.w as usize, m.h as usize, m.rgba.chunks_exact(4).map(|p| p[0]).collect())),
                _ => None,
            }
        } else if let Some(s) = hard.stream() {
            match load(doc, &s.dict, file.stream_parts(s, LARGEST), None, want, 1) {
                Some(Painted::Stencil(mw, mh, cov)) => Some((mw, mh, cov)),
                _ => None,
            }
        } else {
            None
        };
        if let Some((mw, mh, a)) = alpha {
            // A finer mask over a coarse picture (letters over their colours, in scans): the picture is made as fine.
            if mw > ow || mh > oh {
                let (nw, nh) = (mw.max(ow), mh.max(oh));
                let mut finer = Vec::with_capacity(nw * nh * 4);
                for (y, x) in (0..nh).flat_map(|y| (0..nw).map(move |x| (y, x))) {
                    let i = ((y * oh / nh) * ow + x * ow / nw) * 4;
                    finer.extend_from_slice(&rgba[i..i + 4]);
                }
                (rgba, ow, oh) = (finer, nw, nh);
            }
            for y in 0..oh {
                let my = (y * mh / oh).min(mh - 1);
                for x in 0..ow {
                    let o = &mut rgba[(y * ow + x) * 4 + 3];
                    *o = (*o as u32 * a[my * mw + (x * mw / ow).min(mw - 1)] as u32 / 255) as u8;
                }
            }
        }
    }
    Some(Painted::Picture(Image::new(ow as u32, oh as u32, rgba)))
}

#[cfg(test)]
mod tests {
    use super::super::doc::tests::{build, stream};
    use super::*;

    fn picture(dict: &str, data: &[u8], more: &[Vec<u8>]) -> Option<Painted> {
        let mut objects = vec![b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(), b"<< /Type /Pages /Kids [3 0 R] >>".to_vec(), b"<< /Type /Page >>".to_vec(), stream(dict, data)];
        objects.extend(more.iter().cloned());
        let doc = Doc::open(build(&objects)).ok().unwrap();
        let s = doc.file.get(4);
        let s = s.stream().unwrap();
        load(&doc, &s.dict, doc.file.stream_parts(s, LARGEST), None, (1000.0, 1000.0), 0)
    }

    fn pixels(p: Option<Painted>) -> (u32, u32, Vec<u8>) {
        match p {
            Some(Painted::Picture(i)) => (i.w, i.h, i.rgba),
            _ => panic!("no picture"),
        }
    }

    #[test]
    fn samples_become_colours() {
        // 8.9.5: samples of 8 bits, rows of 1 bit padded to whole bytes, 4 bits through a palette.
        assert_eq!(pixels(picture("/Width 2 /Height 1 /ColorSpace /DeviceRGB /BitsPerComponent 8", &[255, 0, 0, 0, 0, 255], &[])), (2, 1, vec![255, 0, 0, 255, 0, 0, 255, 255]));
        assert_eq!(pixels(picture("/Width 3 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 1", &[0b1010_0000, 0b0100_0000], &[])).2, [255, 255, 255, 255, 0, 0, 0, 255, 255, 255, 255, 255, 0, 0, 0, 255, 255, 255, 255, 255, 0, 0, 0, 255]);
        assert_eq!(pixels(picture("/Width 2 /Height 1 /ColorSpace [/Indexed /DeviceRGB 2 <FF0000 00FF00 0000FF>] /BitsPerComponent 4", &[0x21], &[])).2, [0, 0, 255, 255, 0, 255, 0, 255]);
        // `Decode` turns grey about; sixteen bits are read by their upper halves.
        assert_eq!(pixels(picture("/Width 2 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8 /Decode [1 0]", &[0, 255], &[])).2, [255, 255, 255, 255, 0, 0, 0, 255]);
        assert_eq!(pixels(picture("/Width 1 /Height 1 /ColorSpace /DeviceRGB /BitsPerComponent 16", &[255, 255, 0, 0, 128, 0], &[])).2, [255, 0, 128, 255]);
        // Short of samples: what is missing is nought, and nothing is read past the end.
        assert_eq!(pixels(picture("/Width 2 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8", &[9, 9, 9], &[])).2[12..], [0, 0, 0, 255]);
    }

    #[test]
    fn masks_take_parts_of_a_picture_away() {
        // 8.9.6.2: a stencil. 8.9.6.3 and 8.9.6.4: masks by picture and by colour. 11.6.5.3: soft masks.
        assert!(matches!(picture("/Width 4 /Height 1 /ImageMask true", &[0b0101_0000], &[]), Some(Painted::Stencil(4, 1, c)) if c == [255, 0, 255, 0]));
        assert!(matches!(picture("/Width 4 /Height 1 /ImageMask true /Decode [1 0]", &[0b0101_0000], &[]), Some(Painted::Stencil(4, 1, c)) if c == [0, 255, 0, 255]));
        let rgb = [10, 10, 10, 20, 20, 20];
        assert_eq!(pixels(picture("/Width 2 /Height 1 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Mask [20 30 20 30 20 30]", &rgb, &[])).2, [10, 10, 10, 255, 0, 0, 0, 0]);
        let soft = stream("/Width 2 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8", &[255, 64]);
        assert_eq!(pixels(picture("/Width 2 /Height 1 /ColorSpace /DeviceRGB /BitsPerComponent 8 /SMask 5 0 R", &rgb, &[soft])).2, [10, 10, 10, 255, 20, 20, 20, 64]);
        let hard = stream("/Width 2 /Height 1 /ImageMask true", &[0b0100_0000]);
        assert_eq!(pixels(picture("/Width 2 /Height 1 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Mask 5 0 R", &rgb, &[hard])).2, [10, 10, 10, 255, 20, 20, 20, 0]);
    }

    #[test]
    fn a_picture_far_larger_than_it_is_drawn_is_read_small() {
        let data = vec![200u8; 400 * 300];
        let mut objects = vec![b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(), b"<< /Type /Pages /Kids [3 0 R] >>".to_vec(), b"<< /Type /Page >>".to_vec()];
        objects.push(stream("/Width 400 /Height 300 /ColorSpace /DeviceGray /BitsPerComponent 8", &data));
        let doc = Doc::open(build(&objects)).ok().unwrap();
        let s = doc.file.get(4);
        let s = s.stream().unwrap();
        let Some(Painted::Picture(small)) = load(&doc, &s.dict, doc.file.stream_parts(s, LARGEST), None, (100.0, 75.0), 0) else { panic!() };
        assert_eq!((small.w, small.h, &small.rgba[..4]), (100, 75, &[200, 200, 200, 255][..]));
        // Sizes that are absurd, or none, make no picture and take no memory.
        assert!(picture("/Width 65535 /Height 65535 /ColorSpace /DeviceRGB /BitsPerComponent 16", &[1, 2, 3], &[]).is_none());
        assert!(picture("/Width 0 /Height 5 /ColorSpace /DeviceRGB /BitsPerComponent 8", &[1, 2, 3], &[]).is_none());
        assert!(picture("/Width 5 /Height 5 /ColorSpace /NoSuch /BitsPerComponent 8", &[1, 2, 3], &[]).is_none());
    }
}
