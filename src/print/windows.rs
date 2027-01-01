//! Printers of Windows: its spooler lists them, and pages are drawn for them through GDI, as pictures.

use super::{bands, bleach, fineness, placed, sheets, About, Job, Pages, Paper, Printer, Progress, Sides, Spooler, STOPPED};
use std::ffi::c_void;
use std::ptr::{null, null_mut};

/// What a job is to be like, as a driver has it (DEVMODEW); the driver's own part follows it.
#[repr(C)]
struct DevMode {
    name: [u16; 32],
    spec: u16,
    driver: u16,
    size: u16,
    extra: u16,
    fields: u32,
    orientation: i16,
    paper: i16,
    length: i16,
    width: i16,
    scale: i16,
    copies: i16,
    source: i16,
    quality: i16,
    colour: i16,
    duplex: i16,
    y_resolution: i16,
    true_type: i16,
    collate: i16,
    form: [u16; 32],
    log_pixels: u16,
    rest: [u32; 13],
}

#[repr(C)]
struct PrinterInfo4 {
    name: *const u16,
    server: *const u16,
    attributes: u32,
}

#[repr(C)]
struct DocInfo {
    size: i32,
    name: *const u16,
    output: *const u16,
    kind: *const u16,
    flags: u32,
}

#[repr(C)]
struct BitmapInfo {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bits: u16,
    compression: u32,
    image: u32,
    x_per_metre: i32,
    y_per_metre: i32,
    used: u32,
    important: u32,
    colours: [u32; 256],
}

#[link(name = "winspool")]
unsafe extern "system" {
    fn EnumPrintersW(flags: u32, name: *const u16, level: u32, out: *mut u8, size: u32, needed: *mut u32, count: *mut u32) -> i32;
    fn GetDefaultPrinterW(out: *mut u16, size: *mut u32) -> i32;
    fn OpenPrinterW(name: *const u16, out: *mut isize, defaults: *const c_void) -> i32;
    fn ClosePrinter(printer: isize) -> i32;
    fn DocumentPropertiesW(window: isize, printer: isize, name: *const u16, out: *mut DevMode, given: *const DevMode, mode: u32) -> i32;
    fn DeviceCapabilitiesW(name: *const u16, port: *const u16, what: u16, out: *mut u16, mode: *const DevMode) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateDCW(driver: *const u16, device: *const u16, port: *const u16, mode: *const DevMode) -> isize;
    fn ResetDCW(dc: isize, mode: *const DevMode) -> isize;
    fn DeleteDC(dc: isize) -> i32;
    fn GetDeviceCaps(dc: isize, what: i32) -> i32;
    fn StartDocW(dc: isize, info: *const DocInfo) -> i32;
    fn EndDoc(dc: isize) -> i32;
    fn AbortDoc(dc: isize) -> i32;
    fn StartPage(dc: isize) -> i32;
    fn EndPage(dc: isize) -> i32;
    #[allow(clippy::too_many_arguments)]
    fn StretchDIBits(dc: isize, x: i32, y: i32, w: i32, h: i32, sx: i32, sy: i32, sw: i32, sh: i32, bits: *const u8, info: *const BitmapInfo, usage: u32, op: u32) -> i32;
}

const IN: u32 = 8;
const OUT: u32 = 2;
/// The fields of a `DevMode` that are set here.
const ORIENTATION: u32 = 1;
const PAPER: u32 = 2;
const COPIES: u32 = 0x100;
const COLOUR: u32 = 0x800;
const DUPLEX: u32 = 0x1000;
const COLLATE: u32 = 0x8000;
/// What a printer is asked (DeviceCapabilities).
const HAS_PAPERS: u16 = 2;
const HAS_SIZES: u16 = 3;
const HAS_DUPLEX: u16 = 7;
const HAS_NAMES: u16 = 16;
const HAS_COPIES: u16 = 18;
const HAS_COLLATE: u16 = 22;
const HAS_COLOUR: u16 = 32;
/// The user thought better of it, when the printer itself asked something.
const CANCELLED: i32 = 1223;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().filter(|c| *c != 0).chain([0]).collect()
}

fn narrow(s: &[u16]) -> String {
    String::from_utf16_lossy(&s[..s.iter().position(|c| *c == 0).unwrap_or(s.len())])
}

fn failed(what: &str) -> String {
    format!("{what}: {}", std::io::Error::last_os_error())
}

/// What a job for a printer is to be like, in the space its driver wants for it.
struct Mode(Vec<u64>);

impl Mode {
    fn new(name: &[u16], change: impl FnOnce(&mut DevMode)) -> Result<Mode, String> {
        let mut printer = 0;
        // SAFETY: the name ends in a nought and outlives the calls. The buffer is as large as the
        // driver says it has to be, and aligned for the structure at its start, every value of whose
        // fields is allowed. The printer is closed once, by the guard.
        unsafe {
            if OpenPrinterW(name.as_ptr(), &mut printer, null()) == 0 {
                return Err(failed("The printer cannot be opened"));
            }
            struct Guard(isize);
            impl Drop for Guard {
                fn drop(&mut self) {
                    // SAFETY: opened above, and closed only here.
                    unsafe { ClosePrinter(self.0) };
                }
            }
            let _guard = Guard(printer);
            let size = DocumentPropertiesW(0, printer, name.as_ptr(), null_mut(), null(), 0);
            if size < size_of::<DevMode>() as i32 {
                return Err(failed("The printer does not say what it can do"));
            }
            let mut mode = Mode(vec![0; (size as usize).div_ceil(8)]);
            if DocumentPropertiesW(0, printer, name.as_ptr(), mode.raw(), null(), OUT) < 0 {
                return Err(failed("The printer does not say what it can do"));
            }
            change(mode.get());
            // The driver makes of it what goes together. Nothing is asked of the user.
            let given = mode.raw();
            if DocumentPropertiesW(0, printer, name.as_ptr(), given, given, IN | OUT) < 0 {
                return Err(failed("The printer does not take these settings"));
            }
            Ok(mode)
        }
    }

    fn raw(&mut self) -> *mut DevMode {
        self.0.as_mut_ptr().cast()
    }

    fn get(&mut self) -> &mut DevMode {
        // SAFETY: the buffer is at least as large as the structure, and aligned to eight bytes.
        unsafe { &mut *self.raw() }
    }
}

/// A printer to draw for, let go of in the end.
struct Dc(isize);

impl Dc {
    fn new(name: &[u16], mode: &mut Mode) -> Result<Dc, String> {
        // SAFETY: names that end in a nought, and a mode that the driver itself has filled in.
        let dc = unsafe { CreateDCW(wide("WINSPOOL").as_ptr(), name.as_ptr(), null(), mode.raw()) };
        if dc == 0 { Err(failed("The printer cannot be drawn for")) } else { Ok(Dc(dc)) }
    }

    fn cap(&self, what: i32) -> f32 {
        // SAFETY: a device that is there until this is dropped.
        unsafe { GetDeviceCaps(self.0, what) as f32 }
    }

    /// The dots to an inch each way, the sheet as it lies, and how much of each edge is not reached, in dots.
    fn sheet(&self) -> ((f32, f32), (f32, f32), [f32; 4]) {
        let (w, h, l, t) = (self.cap(110), self.cap(111), self.cap(112), self.cap(113));
        ((self.cap(88).max(1.0), self.cap(90).max(1.0)), (w, h), [l, t, (w - l - self.cap(8)).max(0.0), (h - t - self.cap(10)).max(0.0)])
    }
}

impl Drop for Dc {
    fn drop(&mut self) {
        // SAFETY: made by `new`, and deleted only here.
        unsafe { DeleteDC(self.0) };
    }
}

fn capability(name: &[u16], what: u16) -> i32 {
    // SAFETY: with nowhere to write to it only answers a number.
    unsafe { DeviceCapabilitiesW(name.as_ptr(), null(), what, null_mut(), null()) }
}

/// A list a printer has, each entry so many units of two bytes.
fn list(name: &[u16], what: u16, each: usize) -> Vec<u16> {
    let n = capability(name, what);
    if !(1..=4096).contains(&n) {
        return Vec::new();
    }
    // Room for some more, should it have grown since; and aligned for the numbers of four bytes in some.
    let mut out = vec![0u32; (n as usize + 64) * each.div_ceil(2)];
    // SAFETY: the buffer holds more entries than the printer has just said there are.
    let got = unsafe { DeviceCapabilitiesW(name.as_ptr(), null(), what, out.as_mut_ptr().cast(), null()) };
    let units: Vec<u16> = out.iter().flat_map(|v| [*v as u16, (*v >> 16) as u16]).collect();
    units[..(got.clamp(0, n) as usize * each).min(units.len())].to_vec()
}

pub struct Gdi;

impl Spooler for Gdi {
    fn printers(&self) -> Result<Vec<Printer>, String> {
        let (mut needed, mut count) = (0u32, 0u32);
        // SAFETY: first asked how much room it takes, then given that much, aligned for the pointers
        // in it, which point into the same buffer at names that end in a nought.
        unsafe {
            const HERE: u32 = 2 | 4;
            EnumPrintersW(HERE, null(), 4, null_mut(), 0, &mut needed, &mut count);
            if needed == 0 {
                return Ok(Vec::new());
            }
            let mut room = vec![0u64; (needed as usize).div_ceil(8)];
            if EnumPrintersW(HERE, null(), 4, room.as_mut_ptr().cast(), needed, &mut needed, &mut count) == 0 {
                return Err(failed("The printers cannot be listed"));
            }
            let (mut first, mut len) = ([0u16; 512], 512u32);
            let first = if GetDefaultPrinterW(first.as_mut_ptr(), &mut len) != 0 { narrow(&first) } else { String::new() };
            let infos = std::slice::from_raw_parts(room.as_ptr().cast::<PrinterInfo4>(), count as usize);
            Ok(infos
                .iter()
                .filter(|i| !i.name.is_null())
                .map(|i| {
                    let long = (0..1024).take_while(|&k| *i.name.add(k) != 0).count();
                    let name = narrow(std::slice::from_raw_parts(i.name, long));
                    Printer { default: name == first, name }
                })
                .collect())
        }
    }

    fn about(&self, printer: &str) -> Result<About, String> {
        let name = wide(printer);
        let mut mode = Mode::new(&name, |m| {
            m.orientation = 1;
            m.fields |= ORIENTATION;
        })?;
        let dc = Dc::new(&name, &mut mode)?;
        let ((dx, dy), sheet, e) = dc.sheet();
        let pt = |v: f32, dots: f32| v / dots * 72.0;
        let (ids, sizes, names) = (list(&name, HAS_PAPERS, 1), list(&name, HAS_SIZES, 4), list(&name, HAS_NAMES, 64));
        // Sizes are in tenths of a millimetre.
        let long = |p: &[u16]| (p[0] as u32 | (p[1] as u32) << 16) as f32 * 72.0 / 254.0;
        let papers = ids.iter().zip(sizes.chunks_exact(4)).zip(names.chunks_exact(64)).map(|((id, size), name)| Paper { id: id.to_string(), name: narrow(name), size: (long(size), long(&size[2..])) }).filter(|p| p.size.0 > 36.0 && p.size.1 > 36.0).collect();
        let paper = mode.get().paper.to_string();
        Ok(About { colour: capability(&name, HAS_COLOUR) == 1, both: capability(&name, HAS_DUPLEX) == 1, papers, paper, size: (pt(sheet.0, dx), pt(sheet.1, dy)), edges: [pt(e[0], dx), pt(e[1], dy), pt(e[2], dx), pt(e[3], dy)] })
    }

    fn print(&self, job: &Job, pages: &mut dyn Pages, progress: &Progress) -> Result<(), String> {
        print_to(job, pages, progress, None)
    }
}

/// Print a job; into a file, if one is named, as a printer that writes files has it.
fn print_to(job: &Job, pages: &mut dyn Pages, progress: &Progress, output: Option<&str>) -> Result<(), String> {
    let name = wide(&job.printer);
    // Copies are made by the printer where it can put them in order, and else here.
    let own = job.copies > 1 && capability(&name, HAS_COPIES) >= job.copies as i32 && (!job.collate || capability(&name, HAS_COLLATE) == 1);
    let all = sheets(job, if own { 1 } else { job.copies });
    progress.of.store(all.len(), std::sync::atomic::Ordering::Relaxed);
    let mut sideways = false;
    let mut mode = Mode::new(&name, |m| {
        (m.orientation, m.copies, m.collate) = (1, if own { job.copies as i16 } else { 1 }, job.collate as i16);
        m.colour = if job.colour { 2 } else { 1 };
        m.duplex = match job.sides {
            Sides::One => 1,
            Sides::Long => 2,
            Sides::Short => 3,
        };
        m.fields |= ORIENTATION | COPIES | COLLATE | COLOUR | DUPLEX;
        if let Ok(paper) = job.paper.parse::<i16>() {
            m.paper = paper;
            // The one of this number, whatever size was named before.
            m.fields = (m.fields | PAPER) & !(4 | 8 | 0x10000);
        }
    })?;
    let dc = Dc::new(&name, &mut mode)?;
    let (title, file) = (wide(&job.title), output.map(wide));
    let info = DocInfo { size: size_of::<DocInfo>() as i32, name: title.as_ptr(), output: file.as_ref().map_or(null(), |f| f.as_ptr()), kind: null(), flags: 0 };
    // SAFETY: the names outlive the call.
    if unsafe { StartDocW(dc.0, &info) } <= 0 {
        let e = std::io::Error::last_os_error();
        return Err(if e.raw_os_error() == Some(CANCELLED) { STOPPED.into() } else { format!("The printer does not take it: {e}") });
    }
    let mut each = || -> Result<(), String> {
        for page in &all {
            progress.step()?;
            let Some(page) = *page else {
                // SAFETY: a document is begun, and no page of it is open.
                unsafe { (StartPage(dc.0), EndPage(dc.0)) };
                continue;
            };
            let (upright, edges) = {
                let ((dx, dy), (w, h), e) = dc.sheet();
                let (w, h, e) = (w / dx * 72.0, h / dy * 72.0, [e[0] / dx * 72.0, e[1] / dy * 72.0, e[2] / dx * 72.0, e[3] / dy * 72.0]);
                if sideways { ((h, w), [e[3], e[0], e[1], e[2]]) } else { ((w, h), e) }
            };
            let p = placed(pages.size(page), upright, edges, job.fit, job.turn);
            if p.sideways != sideways {
                sideways = p.sideways;
                mode.get().orientation = if sideways { 2 } else { 1 };
                // SAFETY: between pages, with the mode the driver has filled in.
                if unsafe { ResetDCW(dc.0, mode.raw()) } == 0 {
                    return Err(failed("The sheet cannot be turned"));
                }
            }
            let ((dx, dy), _, e) = dc.sheet();
            let fine = fineness(pages, page, p.size, dx, job.colour) / 72.0;
            let mut img = pages.draw(page, (p.size.0 * fine).round().max(1.0) as usize, (p.size.1 * fine).round().max(1.0) as usize).ok_or("A page could not be drawn")?;
            if !job.colour {
                bleach(&mut img);
            }
            // SAFETY: a document is begun, and no page of it is open.
            if unsafe { StartPage(dc.0) } <= 0 {
                return Err(failed("The printer does not take a page"));
            }
            // From pixels of the picture to dots, which are counted from where the printer reaches.
            let (kx, ky) = (dx / 72.0 / fine, dy / 72.0 / fine);
            let (ox, oy) = (p.at.0 / 72.0 * dx - e[0], p.at.1 / 72.0 * dy - e[1]);
            for b in bands(&img) {
                strip(&dc, &img, &b, (ox, oy), (kx, ky))?;
            }
            // SAFETY: the page begun above.
            if unsafe { EndPage(dc.0) } <= 0 {
                return Err(failed("The printer does not take a page"));
            }
        }
        Ok(())
    };
    let done = each();
    // SAFETY: the document begun above ends, or is given up as a whole.
    unsafe {
        if done.is_err() {
            AbortDoc(dc.0);
        } else if EndDoc(dc.0) <= 0 {
            return Err(failed("The printer does not take it"));
        }
    }
    done
}

/// Send one band of a picture, in grey or in colour.
fn strip(dc: &Dc, img: &crate::layout::Image, b: &super::Band, from: (f32, f32), k: (f32, f32)) -> Result<(), String> {
    let deep = if b.grey { 1 } else { 3 };
    let long = (b.w * deep).next_multiple_of(4);
    let mut bits = vec![0u8; long * b.h];
    for (y, row) in bits.chunks_exact_mut(long).enumerate() {
        let at = ((b.y + y) * img.w as usize + b.x) * 4;
        for (out, p) in row.chunks_exact_mut(deep).zip(img.rgba[at..at + b.w * 4].chunks_exact(4)) {
            if b.grey { out[0] = p[1] } else { out.copy_from_slice(&[p[2], p[1], p[0]]) }
        }
    }
    let info = BitmapInfo { size: 40, width: b.w as i32, height: -(b.h as i32), planes: 1, bits: deep as u16 * 8, compression: 0, image: 0, x_per_metre: 0, y_per_metre: 0, used: if b.grey { 256 } else { 0 }, important: 0, colours: std::array::from_fn(|i| i as u32 * 0x010101) };
    let at = |v: usize, from: f32, k: f32| (from + v as f32 * k).round() as i32;
    let (x0, y0, x1, y1) = (at(b.x, from.0, k.0), at(b.y, from.1, k.1), at(b.x + b.w, from.0, k.0), at(b.y + b.h, from.1, k.1));
    // SAFETY: the bits are as many as the header says, rows of whole fours of bytes; the page is open.
    let got = unsafe { StretchDIBits(dc.0, x0, y0, (x1 - x0).max(1), (y1 - y0).max(1), 0, 0, b.w as i32, b.h as i32, bits.as_ptr(), &info, 0, 0x00CC0020) };
    if got == 0 || got == -1 { Err(failed("The printer does not take a page")) } else { Ok(()) }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Print into a file with the printer Windows has for that.
    pub fn into_file(job: &Job, pages: &mut dyn Pages, path: &str) -> Result<(), String> {
        print_to(&Job { printer: "Microsoft Print to PDF".into(), ..job.clone() }, pages, &Progress::default(), Some(path))
    }

    /// To be run by hand, where that printer is: `SWISH_PRINT_TO=C:/…/a.pdf cargo test -- --ignored by_hand`.
    /// Where Windows looks after which printer is the default, it makes this one that: put yours back after.
    #[test]
    #[ignore = "needs the printer Windows has for PDF files"]
    fn by_hand_a_job_is_printed_into_a_file() {
        let path = std::env::var("SWISH_PRINT_TO").expect("SWISH_PRINT_TO says where to");
        println!("{:?}", Gdi.printers());
        println!("{:?}", Gdi.about("Microsoft Print to PDF").map(|a| About { papers: a.papers.into_iter().take(3).collect(), ..a }));
        let mut pages = crate::print::tests::Plain(vec![(595.0, 842.0, [0, 0, 0]), (842.0, 595.0, [200, 10, 10]), (200.0, 200.0, [0, 120, 0])]);
        let job = Job { copies: 2, ..crate::print::tests::job() };
        into_file(&job, &mut pages, &path).unwrap();
    }
}
