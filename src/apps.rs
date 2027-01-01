//! Sites kept as apps: which there are, the window each has of its own, and their entries in the
//! system's menu. The user agrees to each one, in the window, which no page can do for them.

use crate::css::Color;
use crate::hoard::digest;
use crate::layout::Image;
use crate::manifest::{Display, Manifest};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::AtomicBool;
use url::Url;

/// A site that was kept.
#[derive(Clone, PartialEq, Debug)]
pub struct App {
    /// The name of its folder, made from its identity.
    pub key: String,
    pub id: String,
    pub name: String,
    pub start: Url,
    pub scope: Url,
    pub display: Display,
    pub theme: Option<Color>,
    /// Its entry in the system's menu.
    pub entry: Option<PathBuf>,
}

/// A page that can be kept as an app.
pub struct Offer {
    pub manifest: Manifest,
    pub icon: Image,
}

/// There is a window, in which the user can be asked.
pub static WINDOW: AtomicBool = AtomicBool::new(false);
static OPEN: OnceLock<App> = OnceLock::new();

/// Be the window of the app that starts at this address: one that was kept, or any page.
pub fn open_as(url: &Url) {
    let kept = home().and_then(|h| list(&h).into_iter().find(|a| a.start == *url));
    let _ = OPEN.set(kept.unwrap_or_else(|| {
        let scope = url.join("/").unwrap_or_else(|_| url.clone());
        App { key: digest(url.as_str()), id: url.to_string(), name: url.host_str().unwrap_or("").to_string(), start: url.clone(), scope, display: Display::Standalone, theme: None, entry: None }
    }));
    if let Some(a) = open() {
        set_apart(a);
    }
}

/// The picture of the app whose window this is.
pub fn icon() -> Option<(u32, u32, Vec<u8>)> {
    let bytes = std::fs::read(home()?.join(&open()?.key).join("icon.png")).ok()?;
    crate::page::decode_image(&bytes).map(|i| (i.w, i.h, i.rgba))
}

/// Have the system tell the windows of this app from the browser's.
fn set_apart(_app: &App) {
    #[cfg(windows)]
    {
        #[link(name = "shell32")]
        unsafe extern "system" {
            fn SetCurrentProcessExplicitAppUserModelID(id: *const u16) -> i32;
        }
        let wide: Vec<u16> = user_model(_app).encode_utf16().chain([0]).collect();
        // SAFETY: a plain call with a NUL-terminated text that outlives it; it changes only this process.
        unsafe { SetCurrentProcessExplicitAppUserModelID(wide.as_ptr()) };
    }
}

/// The app whose window this is, if it is not the browser's.
pub fn open() -> Option<&'static App> {
    OPEN.get()
}

/// How much of a browser is around the page, as `display-mode` tells it.
pub fn display() -> Display {
    open().map_or(Display::Browser, |a| a.display)
}

/// Where what is kept of the apps is. None in a private session.
pub fn home() -> Option<PathBuf> {
    if cfg!(test) { None } else { Some(crate::ext::data_dir()?.join("apps")) }
}

fn hex(c: Color) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}

impl App {
    fn read(dir: &Path) -> Option<App> {
        let v: Value = serde_json::from_slice(&std::fs::read(dir.join("app.json")).ok()?).ok()?;
        let url = |k: &str| Url::parse(v[k].as_str()?).ok();
        Some(App {
            key: dir.file_name()?.to_str()?.to_string(),
            id: v["id"].as_str()?.to_string(),
            name: v["name"].as_str()?.to_string(),
            start: url("start")?,
            scope: url("scope")?,
            display: Display::parse(v["display"].as_str()?)?,
            theme: v["theme"].as_str().and_then(crate::manifest::color),
            entry: v["entry"].as_str().map(PathBuf::from),
        })
    }

    fn write(&self, home: &Path) -> std::io::Result<()> {
        let v = json!({ "id": self.id, "name": self.name, "start": self.start.as_str(), "scope": self.scope.as_str(), "display": self.display.name(), "theme": self.theme.map(hex), "entry": self.entry.as_ref().map(|e| e.to_string_lossy()) });
        crate::hoard::write_whole(&home.join(&self.key).join("app.json"), &[v.to_string().as_bytes()])
    }
}

/// The apps kept in this folder, by name.
pub fn list(home: &Path) -> Vec<App> {
    let mut all: Vec<App> = std::fs::read_dir(home).into_iter().flatten().flatten().filter_map(|d| App::read(&d.path())).collect();
    all.sort_by_key(|a| a.name.to_lowercase());
    all
}

/// Is the app of this manifest among those kept?
pub fn kept(home: &Path, m: &Manifest) -> bool {
    home.join(digest(m.id.as_str())).join("app.json").exists()
}

/// Where the system looks for the entries of its menu. With a profile of its own a browser is not
/// the one the user has, and leaves the menu alone, unless `SWISH_SHORTCUTS` names a folder.
pub fn menu() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(p) = env("SWISH_SHORTCUTS") {
        return Some(p);
    }
    if env("SWISH_PROFILE").is_some() {
        return None;
    }
    if cfg!(windows) {
        Some(env("APPDATA")?.join("Microsoft/Windows/Start Menu/Programs/Swish Apps"))
    } else if cfg!(target_os = "macos") {
        Some(env("HOME")?.join("Applications/Swish Apps"))
    } else {
        Some(env("XDG_DATA_HOME").or_else(|| env("HOME").map(|h| h.join(".local/share")))?.join("applications"))
    }
}

/// Keep an app that the user agreed to, with an entry in the menu if there is a folder for it.
pub fn keep(home: &Path, menu: Option<&Path>, exe: &Path, offer: &Offer) -> std::io::Result<App> {
    let m = &offer.manifest;
    let key = digest(m.id.as_str());
    let old = App::read(&home.join(&key));
    let mut app = App { key, id: m.id.to_string(), name: m.title().chars().take(80).collect(), start: m.start.clone(), scope: m.scope.clone(), display: m.display, theme: m.theme, entry: None };
    let dir = home.join(&app.key);
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("icon.png"), picture(&offer.icon, 256))?;
    if let Some(e) = old.and_then(|o| o.entry) {
        take_away(&e, &app.key);
    }
    if let Some(menu) = menu {
        app.entry = Some(SYSTEM.enter(menu, &dir, exe, &app, &offer.icon)?);
    }
    app.write(home)?;
    Ok(app)
}

/// Forget an app, and take its entry out of the menu. What its site keeps here stays the site's.
pub fn remove(home: &Path, key: &str) -> bool {
    // Only a name that was made here is the name of one.
    if key.len() != 32 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    let dir = home.join(key);
    let Some(app) = App::read(&dir) else { return false };
    if let Some(e) = &app.entry {
        take_away(e, key);
    }
    for f in ["icon.png", "icon.ico", "app.json"] {
        let _ = std::fs::remove_file(dir.join(f));
    }
    let _ = std::fs::remove_dir(&dir);
    true
}

/// Take an entry out of the menu, if it still is what was put there.
fn take_away(entry: &Path, key: &str) {
    let holds = |f: &Path| std::fs::read(f).is_ok_and(|b| {
        let wide: Vec<u8> = key.encode_utf16().flat_map(u16::to_le_bytes).collect();
        b.windows(key.len()).any(|w| w == key.as_bytes()) || b.windows(wide.len()).any(|w| w == wide)
    });
    if entry.is_dir() {
        // A bundle: only the files that were put in it.
        let c = entry.join("Contents");
        if holds(&c.join("Info.plist")) {
            for f in ["Info.plist", "MacOS/app", "Resources/app.icns"] {
                let _ = std::fs::remove_file(c.join(f));
            }
            for d in [c.join("MacOS"), c.join("Resources"), c.clone(), entry.to_path_buf()] {
                let _ = std::fs::remove_dir(d);
            }
        }
    } else if holds(entry) {
        let _ = std::fs::remove_file(entry);
    }
}

// ---------------------------------------------------------------- pictures

/// A picture made to fit a square of this side, clear around it.
fn square(img: &Image, side: u32) -> Vec<u8> {
    let mut out = vec![0u8; (side * side * 4) as usize];
    if img.w == 0 || img.h == 0 {
        return out;
    }
    let scale = img.w.max(img.h) as f64 / side as f64;
    let (dw, dh) = ((img.w as f64 / scale).round().max(1.0) as u32, (img.h as f64 / scale).round().max(1.0) as u32);
    let (ox, oy) = ((side - dw.min(side)) / 2, (side - dh.min(side)) / 2);
    // Each pixel is the middle of what it covers.
    let span = |i: u32, n: u32, of: u32| {
        let a = (i as u64 * of as u64 / n as u64) as u32;
        (a, (((i as u64 + 1) * of as u64).div_ceil(n as u64) as u32).clamp(a + 1, of))
    };
    for y in 0..dh.min(side) {
        let (y0, y1) = span(y, dh, img.h);
        for x in 0..dw.min(side) {
            let (x0, x1) = span(x, dw, img.w);
            let (mut sum, mut n) = ([0u64; 4], 0u64);
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let p = &img.rgba[((sy * img.w + sx) * 4) as usize..][..4];
                    for k in 0..3 {
                        sum[k] += p[k] as u64 * p[3] as u64;
                    }
                    sum[3] += p[3] as u64;
                    n += 1;
                }
            }
            let at = (((y + oy) * side + x + ox) * 4) as usize;
            for k in 0..3 {
                out[at + k] = (sum[k] / sum[3].max(1)) as u8;
            }
            out[at + 3] = (sum[3] / n) as u8;
        }
    }
    out
}

fn picture(img: &Image, side: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, side, side);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let done = enc.write_header().and_then(|mut w| {
        w.write_image_data(&square(img, side))?;
        w.finish()
    });
    if done.is_err() {
        out.clear();
    }
    out
}

/// The icon file of Windows: a list of pictures, each as large as the one before it is not.
fn ico(img: &Image) -> Vec<u8> {
    let sizes = [16u32, 24, 32, 48, 64, 256];
    let pics: Vec<Vec<u8>> = sizes.iter().map(|s| picture(img, *s)).collect();
    let mut out = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut at = 6 + 16 * sizes.len();
    for (s, p) in sizes.iter().zip(&pics) {
        // No width stands for 256.
        out.extend([*s as u8, *s as u8, 0, 0, 1, 0, 32, 0]);
        out.extend((p.len() as u32).to_le_bytes());
        out.extend((at as u32).to_le_bytes());
        at += p.len();
    }
    pics.into_iter().for_each(|p| out.extend(p));
    out
}

/// The icon file of macOS.
fn icns(img: &Image) -> Vec<u8> {
    let mut body = Vec::new();
    for (kind, side) in [(b"ic07", 128), (b"ic08", 256), (b"ic09", 512)] {
        let p = picture(img, side);
        body.extend(kind);
        body.extend((p.len() as u32 + 8).to_be_bytes());
        body.extend(p);
    }
    let mut out = b"icns".to_vec();
    out.extend((body.len() as u32 + 8).to_be_bytes());
    out.extend(body);
    out
}

// ---------------------------------------------------------------- the system's menu

/// The kinds of menu there are. Each can be written on any system, so that each can be tried.
#[derive(Clone, Copy, PartialEq, Debug)]
#[allow(dead_code)]
enum System {
    Windows,
    Linux,
    Mac,
}

const SYSTEM: System = if cfg!(windows) { System::Windows } else if cfg!(target_os = "macos") { System::Mac } else { System::Linux };

/// A name that can be the name of a file anywhere.
fn file_name(name: &str) -> String {
    let t: String = name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c }).collect();
    let t: String = t.split_whitespace().collect::<Vec<_>>().join(" ").trim_matches('.').chars().take(60).collect();
    let stem = t.split('.').next().unwrap_or("").trim().to_ascii_uppercase();
    let device = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit()));
    if t.trim().is_empty() || device { format!("App {t}").trim().to_string() } else { t.trim().to_string() }
}

impl System {
    /// Put an entry for an app into the menu at this folder; its pictures go into `dir`.
    fn enter(self, menu: &Path, dir: &Path, exe: &Path, app: &App, icon: &Image) -> std::io::Result<PathBuf> {
        std::fs::create_dir_all(menu)?;
        let name = file_name(&app.name);
        // Another app may have the same name: its entry is left alone.
        let free = |end: &str| (1..).map(|n| menu.join(if n == 1 { format!("{name}{end}") } else { format!("{name} ({n}){end}") })).find(|p| !p.exists()).unwrap_or_default();
        match self {
            System::Windows => {
                let pic = dir.join("icon.ico");
                std::fs::write(&pic, ico(icon))?;
                let at = free(".lnk");
                std::fs::write(&at, lnk(exe, &format!("--app={}", app.start), &app.name, &pic, &user_model(app)))?;
                Ok(at)
            }
            System::Linux => {
                let at = menu.join(format!("swish-app-{}.desktop", app.key));
                std::fs::write(&at, desktop(exe, app, &dir.join("icon.png")))?;
                Ok(at)
            }
            System::Mac => {
                let at = free(".app");
                let c = at.join("Contents");
                std::fs::create_dir_all(c.join("MacOS"))?;
                std::fs::create_dir_all(c.join("Resources"))?;
                std::fs::write(c.join("Info.plist"), plist(app))?;
                std::fs::write(c.join("Resources/app.icns"), icns(icon))?;
                let run = c.join("MacOS/app");
                std::fs::write(&run, format!("#!/bin/sh\nexec {} {}\n", sh(&exe.to_string_lossy()), sh(&format!("--app={}", app.start))))?;
                #[cfg(unix)]
                std::fs::set_permissions(&run, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
                Ok(at)
            }
        }
    }
}

fn sh(t: &str) -> String {
    format!("'{}'", t.replace('\'', "'\\''"))
}

fn plist(app: &App) -> String {
    let esc = |t: &str| t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let name = esc(&app.name);
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n\
<key>CFBundleName</key><string>{name}</string>\n<key>CFBundleDisplayName</key><string>{name}</string>\n<key>CFBundleIdentifier</key><string>swish.app.{}</string>\n\
<key>CFBundleExecutable</key><string>app</string>\n<key>CFBundleIconFile</key><string>app</string>\n<key>CFBundlePackageType</key><string>APPL</string>\n\
<key>CFBundleShortVersionString</key><string>1.0</string>\n<key>NSHighResolutionCapable</key><true/>\n<key>NSMicrophoneUsageDescription</key><string>A page you said yes to would like to listen.</string>\n</dict></plist>\n",
        app.key
    )
}

/// A desktop entry (https://specifications.freedesktop.org/desktop-entry-spec/).
fn desktop(exe: &Path, app: &App, icon: &Path) -> String {
    // A value of the file, and within one an argument of the command.
    let value = |t: &str| t.replace('\\', "\\\\").replace('\n', " ").replace('\r', " ");
    let arg = |t: &str| {
        let t: String = t.chars().flat_map(|c| if "\"`$\\".contains(c) { vec!['\\', c] } else if c == '%' { vec!['%', '%'] } else { vec![c] }).collect();
        format!("\"{t}\"")
    };
    format!(
        "[Desktop Entry]\nType=Application\nVersion=1.0\nName={}\nExec={} {}\nIcon={}\nTerminal=false\nCategories=Network;\nStartupWMClass=swish-app-{}\n",
        value(&app.name),
        value(&arg(&exe.to_string_lossy())),
        value(&arg(&format!("--app={}", app.start))),
        value(&icon.to_string_lossy()),
        app.key
    )
}

/// What tells the app's windows from the browser's on the taskbar of Windows.
pub fn user_model(app: &App) -> String {
    format!("Swish.App.{}", app.key)
}

/// The way to a file through the folders of Windows: this computer, a disk, each folder and the file.
/// The system tells people by this where a shortcut leads.
fn way(exe: &str) -> Vec<u8> {
    if exe.as_bytes().get(1..3) != Some(br":\") {
        return Vec::new();
    }
    // {20D04FE0-3AEA-1069-A2D8-08002B30309D}
    let mut items = vec![vec![0x1F, 0x50, 0xE0, 0x4F, 0xD0, 0x20, 0xEA, 0x3A, 0x69, 0x10, 0xA2, 0xD8, 0x08, 0, 0x2B, 0x30, 0x30, 0x9D]];
    let mut disk = vec![0x2F];
    disk.extend(exe[..3].bytes());
    disk.resize(23, 0);
    items.push(disk);
    let mut parts = exe[3..].split('\\').peekable();
    while let Some(p) = parts.next() {
        let (kind, attributes) = if parts.peek().is_some() { (0x35, 0x10) } else { (0x36, 0x20) };
        // Neither its size nor its date is said.
        let mut i = vec![kind, 0, 0, 0, 0, 0, 0, 0, 0, 0, attributes, 0];
        for _ in 0..2 {
            i.extend(p.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
        }
        items.push(i);
    }
    let mut list = Vec::new();
    for i in items {
        list.extend((i.len() as u16 + 2).to_le_bytes());
        list.extend(i);
    }
    list.extend([0; 2]);
    [&(list.len() as u16).to_le_bytes()[..], &list].concat()
}

/// A shortcut of Windows ([MS-SHLLINK]): the program, what it is told, a name and an icon.
fn lnk(exe: &Path, args: &str, name: &str, icon: &Path, model: &str) -> Vec<u8> {
    let wide = |t: &str| t.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    let exe = exe.to_string_lossy();
    let exe = exe.strip_prefix(r"\\?\").unwrap_or(&exe);
    let folder = Path::new(exe).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let mut out = Vec::new();
    out.extend(0x4Cu32.to_le_bytes());
    // {00021401-0000-0000-C000-000000000046}
    out.extend([1, 0x14, 2, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
    // Where it is, a name, a folder to work in, arguments, an icon; in Unicode; and where it is once more.
    let way = way(exe);
    out.extend((u32::from(!way.is_empty()) | 0x2 | 0x4 | 0x10 | 0x20 | 0x40 | 0x80 | 0x200).to_le_bytes());
    out.extend(0x20u32.to_le_bytes());
    out.extend([0; 24]);
    out.extend([0; 8]);
    out.extend(1u32.to_le_bytes());
    out.extend([0; 12]);
    out.extend(way);
    // Where it is: on a disk of this machine.
    let volume: &[u8] = &[0x11, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0x10, 0, 0, 0, 0];
    let plain: Vec<u8> = exe.chars().map(|c| if c.is_ascii() { c as u8 } else { b'?' }).chain([0]).collect();
    let (path, none) = (wide(exe), [0u8, 0]);
    let base = 0x24 + volume.len();
    let suffix = base + plain.len();
    let (upath, usuffix) = (suffix + 1, suffix + 1 + path.len());
    let size = usuffix + none.len();
    for n in [size, 0x24, 1, 0x24, base, 0, suffix, upath, usuffix] {
        out.extend((n as u32).to_le_bytes());
    }
    out.extend(volume);
    out.extend(&plain);
    out.push(0);
    out.extend(&path);
    out.extend(none);
    let icon = icon.to_string_lossy();
    for t in [name, &folder, args, icon.strip_prefix(r"\\?\").unwrap_or(&icon)] {
        let w: Vec<u16> = t.encode_utf16().collect();
        out.extend((w.len() as u16).to_le_bytes());
        out.extend(w.iter().flat_map(|c| c.to_le_bytes()));
    }
    // Where it is, once more, for a system that finds things by that.
    out.extend(0x314u32.to_le_bytes());
    out.extend(0xA0000001u32.to_le_bytes());
    let mut field = |t: Vec<u8>, room: usize| {
        let mut t = t;
        t.truncate(room - 2);
        t.resize(room, 0);
        out.extend(t);
    };
    field(plain, 260);
    field(path, 520);
    // Which windows are its: System.AppUserModel.ID.
    let text = wide(model);
    let mut value = vec![0x1F, 0, 0, 0];
    value.extend((text.len() as u32 / 2).to_le_bytes());
    value.extend(&text);
    value.resize(value.len().next_multiple_of(4), 0);
    let value_size = 9 + value.len();
    let store = 24 + value_size + 4;
    out.extend((8 + store as u32 + 4).to_le_bytes());
    out.extend(0xA0000009u32.to_le_bytes());
    out.extend((store as u32).to_le_bytes());
    out.extend(0x53505331u32.to_le_bytes());
    // {9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3}, 5
    out.extend([0x55, 0x28, 0x4C, 0x9F, 0x79, 0x9F, 0x39, 0x4B, 0xA8, 0xD0, 0xE1, 0xD4, 0x2D, 0xE1, 0xD5, 0xF3]);
    out.extend((value_size as u32).to_le_bytes());
    out.extend(5u32.to_le_bytes());
    out.push(0);
    out.extend(value);
    out.extend([0; 4]);
    out.extend([0; 4]);
    // The end of it all.
    out.extend([0; 4]);
    out
}

// ---------------------------------------------------------------- the page that lists them

/// What a link of the page has to hold to do anything: no other page can know it, and each is
/// good for once.
static WORD: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// The `about:apps` page. Its links open an app or take it away.
pub fn page(query: Option<&str>, home: Option<&Path>, open: impl Fn(&App)) -> String {
    let mut word = WORD.lock().unwrap_or_else(|e| e.into_inner());
    let asked: Vec<(String, String)> = url::form_urlencoded::parse(query.unwrap_or("").as_bytes()).into_owned().collect();
    let of = |k: &str| asked.iter().find(|p| p.0 == k).map(|p| p.1.clone()).unwrap_or_default();
    let mut said = String::new();
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;");
    if let Some(home) = home.filter(|_| !word.is_empty() && of("word") == *word) {
        if let Some(app) = list(home).into_iter().find(|a| a.key == of("app")) {
            match of("do").as_str() {
                "open" => open(&app),
                "remove" if remove(home, &app.key) => said = format!("<p class=said>{} is no longer kept as an app.</p>", esc(&app.name)),
                _ => {}
            }
        }
    }
    *word = crate::hoard::random_name();
    let rows: String = home.map(list).unwrap_or_default().iter().map(|a| {
        let pic = home.and_then(|h| std::fs::read(h.join(&a.key).join("icon.png")).ok()).map(|b| format!("<img width=48 height=48 alt='' src='data:image/png;base64,{}'>", crate::socket::base64(&b))).unwrap_or_default();
        let link = |what: &str| format!("about:apps?do={what}&amp;app={}&amp;word={word}", a.key);
        format!("<div class=e>{pic}<div class=t><b>{}</b><br><small>{}</small></div><a href=\"{}\">Open</a> <a href=\"{}\">Remove</a></div>", esc(&a.name), esc(a.start.as_str()), link("open"), link("remove"))
    }).collect();
    let none = if home.is_none() { "<p>A private window keeps no apps.</p>" } else { "<p>No site is kept as an app. Where one can be, there is a mark for it at the end of the address, and an entry in the File menu.</p>" };
    format!(
        "<!DOCTYPE html><title>Apps</title><style>body{{font-family:sans-serif;margin:40px auto;max-width:760px;color:#1b1d26;background:#f8f7f3}}h1{{font-size:26px}}small{{color:#7c7d84}}.e{{display:flex;align-items:center;gap:16px;background:#fff;border:1px solid #ddd9d2;border-radius:10px;padding:14px 18px;margin:12px 0}}.t{{flex:1;overflow-wrap:anywhere}}a{{color:#b8431a}}.said{{color:#55565e}}</style><h1>Apps</h1>{said}{}",
        if rows.is_empty() { none.to_string() } else { rows }
    )
}

/// Start another of these programs, told this.
pub fn launch(arg: &str) {
    if cfg!(test) {
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    if let Err(e) = std::process::Command::new(exe).arg(arg).spawn() {
        eprintln!("error: no new window: {e}");
    }
}

// ---------------------------------------------------------------- what a page is

thread_local! {
    /// The page asked for the user to be asked.
    static WANTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// When the user last did something to the page.
    static ACTED: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

pub fn acted() {
    ACTED.with(|a| a.set(Some(std::time::Instant::now())));
}

/// A script would have the user asked. It may only just after the user did something to its page.
pub fn want() -> bool {
    let just = ACTED.with(|a| a.take()).is_some_and(|t| t.elapsed().as_secs_f32() < 5.0);
    WANTED.with(|w| w.set(w.get() || just));
    just
}

pub fn wanted() -> bool {
    WANTED.with(|w| w.take())
}

/// The manifest a page names, and whether it is to be fetched with the user's cookies.
pub fn named(dom: &crate::dom::Dom, base: &Url) -> Option<(Url, bool)> {
    let link = dom.descendants(crate::dom::Dom::ROOT).into_iter().filter_map(|n| dom.element(n)).find(|e| e.tag == "link" && e.attr("rel").is_some_and(|r| r.split_ascii_whitespace().any(|r| r.eq_ignore_ascii_case("manifest"))))?;
    let href = link.attr("href").map(str::trim).filter(|h| !h.is_empty())?;
    let url = base.join(href).ok().filter(|u| matches!(u.scheme(), "http" | "https" | "data"))?;
    Some((url, link.attr("crossorigin").is_some_and(|c| c.eq_ignore_ascii_case("use-credentials"))))
}

/// Read a page's manifest and its icon, if it can be kept as an app and is not yet. `known`: with
/// the user's cookies.
pub fn look(net: &mut crate::net::Net, page: &Url, at: &Url, known: bool, home: &Path) -> Option<Offer> {
    use crate::net::{Credentials, Mode};
    net.page = Some(page.clone());
    net.dest = "manifest";
    let r = net.for_script(at, "GET", &[], None, Mode::Cors, if known { Credentials::Include } else { Credentials::Omit });
    net.dest = "";
    let r = r.ok().filter(|r| (200..300).contains(&r.status) || at.scheme() == "data")?;
    let manifest = Manifest::parse(&String::from_utf8_lossy(&r.bytes), &r.url, page)?;
    if manifest.lacks().is_some() || !crate::service::secure(page) || kept(home, &manifest) {
        return None;
    }
    let from = manifest.icon(192)?.src.clone();
    let icon = net.fetch_for("image", &from).ok().and_then(|r| crate::page::decode_image(&r.bytes)).filter(|i| i.w > 0 && i.h > 0)?;
    Some(Offer { manifest, icon })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(name: &str) -> Offer {
        let at = Url::parse("https://a.example/app/m.json").unwrap();
        let json = json!({ "name": name, "start_url": "/app/?a='b'&c=%20\"d\"", "display": "standalone", "theme_color": "#102030", "icons": [{ "src": "i.png", "sizes": "192x192" }] });
        let manifest = Manifest::parse(&json.to_string(), &at, &at).unwrap();
        Offer { manifest, icon: Image::new(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 255]) }
    }

    /// A folder of the test's own, gone when it is done.
    struct Folder(PathBuf);
    impl Folder {
        fn new() -> Folder {
            let p = std::env::temp_dir().join(format!("swish-apps-{}", crate::hoard::random_name()));
            std::fs::create_dir_all(&p).unwrap();
            Folder(p)
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn an_app_is_kept_listed_and_removed() {
        let f = Folder::new();
        let (home, menu, exe) = (f.0.join("apps"), f.0.join("menu"), f.0.join("swish.exe"));
        let o = offer("My: <App>");
        assert!(!kept(&home, &o.manifest));
        let app = keep(&home, Some(&menu), &exe, &o).unwrap();
        assert!(kept(&home, &o.manifest));
        assert_eq!(list(&home), [app.clone()]);
        assert_eq!((app.name.as_str(), app.display, app.theme), ("My: <App>", Display::Standalone, Some(Color { r: 16, g: 32, b: 48, a: 255 })));
        assert!(app.entry.as_ref().unwrap().starts_with(&menu));
        // Kept once more, it is still one app with one entry.
        keep(&home, Some(&menu), &exe, &o).unwrap();
        assert_eq!((list(&home).len(), std::fs::read_dir(&menu).unwrap().count()), (1, 1));
        // The page's links do what they say, but only those of the page as it was last shown.
        let html = page(None, Some(&home), |_| {});
        assert!(html.contains("My: &lt;App>"), "{html}");
        let forged = format!("do=remove&app={}&word=", app.key);
        assert!(!page(Some(&forged), Some(&home), |_| {}).contains("no longer"));
        let html = page(None, Some(&home), |_| {});
        let link = |html: &str, what: &str| html.split("about:apps?").find(|l| l.starts_with(&format!("do={what}"))).unwrap().split('"').next().unwrap().replace("&amp;", "&");
        let (gone, opened) = (link(&html, "remove"), std::cell::Cell::new(0));
        let html = page(Some(&link(&html, "open")), Some(&home), |_| opened.set(opened.get() + 1));
        assert_eq!(opened.get(), 1);
        assert!(!page(Some(&gone), Some(&home), |_| {}).contains("no longer"), "a link was good for longer than its page");
        let _ = html;
        let html = page(None, Some(&home), |_| {});
        assert!(page(Some(&link(&html, "remove")), Some(&home), |_| {}).contains("no longer kept"));
        assert_eq!((list(&home).len(), std::fs::read_dir(&menu).unwrap().count(), std::fs::read_dir(&home).unwrap().count()), (0, 0, 0));
        assert!(!remove(&home, "../menu") && !remove(&home, &app.key));
    }

    #[test]
    fn an_entry_that_is_no_longer_ours_is_left_alone() {
        let f = Folder::new();
        let (home, menu) = (f.0.join("apps"), f.0.join("menu"));
        let app = keep(&home, Some(&menu), Path::new("swish"), &offer("Mine")).unwrap();
        let e = app.entry.unwrap();
        if e.is_file() {
            std::fs::write(&e, "something else").unwrap();
            assert!(remove(&home, &app.key) && e.exists());
        }
    }

    #[test]
    fn each_system_has_its_kind_of_entry() {
        let f = Folder::new();
        let o = offer("A\u{e9} & B");
        let app = keep(&f.0.join("apps"), None, Path::new("x"), &o).unwrap();
        assert_eq!(app.entry, None);
        let exe = Path::new("/opt/my swish/swish");
        // Linux: what the command is told is quoted once for the command and once for the file.
        let e = System::Linux.enter(&f.0.join("l"), &f.0, exe, &app, &o.icon).unwrap();
        let text = std::fs::read_to_string(&e).unwrap();
        assert!(text.contains("\nName=A\u{e9} & B\n") && text.contains("\nExec=\"/opt/my swish/swish\" \"--app=https://a.example/app/?a=%%27b%%27&c=%%20%%22d%%22\"\n"), "{text}");
        take_away(&e, &app.key);
        assert!(!e.exists());
        // macOS: a bundle, and a script in it.
        let e = System::Mac.enter(&f.0.join("m"), &f.0, exe, &app, &o.icon).unwrap();
        assert!(e.ends_with("A\u{e9} & B.app"));
        assert_eq!(std::fs::read_to_string(e.join("Contents/MacOS/app")).unwrap(), "#!/bin/sh\nexec '/opt/my swish/swish' '--app=https://a.example/app/?a=%27b%27&c=%20%22d%22'\n");
        assert!(std::fs::read_to_string(e.join("Contents/Info.plist")).unwrap().contains("<string>A\u{e9} &amp; B</string>"));
        let icns = std::fs::read(e.join("Contents/Resources/app.icns")).unwrap();
        assert_eq!((&icns[..4], u32::from_be_bytes(icns[4..8].try_into().unwrap()) as usize, &icns[8..12]), (&b"icns"[..], icns.len(), &b"ic07"[..]));
        take_away(&e, &app.key);
        assert!(!e.exists());
        // Windows: two of one name lie beside one another.
        let (a, b) = (System::Windows.enter(&f.0.join("w"), &f.0, exe, &app, &o.icon).unwrap(), System::Windows.enter(&f.0.join("w"), &f.0, exe, &app, &o.icon).unwrap());
        assert!(a.ends_with("A\u{e9} & B.lnk") && b.ends_with("A\u{e9} & B (2).lnk"));
        assert_eq!(&std::fs::read(&a).unwrap()[..8], [0x4C, 0, 0, 0, 1, 0x14, 2, 0]);
        assert_eq!(sh("it's"), "'it'\\''s'");
        for (name, file) in [("a/b\\c:d", "a b c d"), ("..", "App"), ("con", "App con"), ("Com1.x", "App Com1.x"), ("", "App"), ("Comet", "Comet")] {
            assert_eq!(file_name(name), file);
        }
    }

    /// What Windows itself makes of a shortcut that was written here.
    #[cfg(windows)]
    #[test]
    fn windows_reads_the_shortcut() {
        let f = Folder::new();
        let o = offer("Caf\u{e9}");
        let exe = f.0.join("swish.exe");
        std::fs::write(&exe, "").unwrap();
        let app = keep(&f.0.join("apps"), Some(&f.0.join("menu")), &exe, &o).unwrap();
        let script = "[Console]::OutputEncoding = [Text.Encoding]::UTF8; $p = $env:LINK; $l = (New-Object -ComObject WScript.Shell).CreateShortcut($p); \
            $i = (New-Object -ComObject Shell.Application).Namespace((Split-Path $p)).ParseName((Split-Path -Leaf $p)); \
            $l.TargetPath; $l.Arguments; $l.Description; $l.IconLocation; $l.WorkingDirectory; $i.ExtendedProperty('System.AppUserModel.ID')";
        let Ok(out) = std::process::Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", script]).env("LINK", app.entry.as_ref().unwrap()).output() else { return };
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let got: Vec<&str> = text.lines().map(str::trim).collect();
        let icon = f.0.join("apps").join(&app.key).join("icon.ico");
        // The folder for temporary files may be known by a short name.
        let same = |a: &str, b: &Path| std::fs::canonicalize(a).ok().is_some_and(|a| Some(a) == std::fs::canonicalize(b).ok());
        assert_eq!(got.len(), 6, "{text} {}", String::from_utf8_lossy(&out.stderr));
        assert!(same(got[0], &exe) && same(got[3].trim_end_matches(",0"), &icon) && same(got[4], &f.0), "{text}");
        assert_eq!((got[1], got[2], got[5]), (format!("--app={}", app.start).as_str(), "Caf\u{e9}", user_model(&app).as_str()));
    }

    #[test]
    fn a_picture_is_made_to_fit_a_square() {
        let i = Image::new(4, 2, [[255u8, 0, 0, 255], [255, 0, 0, 255], [0, 0, 0, 0], [0, 0, 255, 255]].concat().repeat(2));
        // Two high of four, in the middle; what is clear lends no colour.
        assert_eq!(square(&i, 2), [255, 0, 0, 255, 0, 0, 255, 127, 0, 0, 0, 0, 0, 0, 0, 0]);
        let big = square(&i, 8);
        assert_eq!((&big[..4], &big[(2 * 8 * 4)..][..4], &big[(5 * 8 + 7) * 4..][..4]), (&[0; 4][..], &[255, 0, 0, 255][..], &[0, 0, 255, 255][..]));
        let ico = ico(&i);
        assert_eq!((ico[4], ico[6], ico[6 + 5 * 16]), (6, 16, 0));
    }

    #[test]
    fn a_page_names_its_manifest() {
        let base = Url::parse("https://a.example/x/").unwrap();
        let of = |h: &str| named(&crate::html::parse(h), &base).map(|n| (n.0.to_string(), n.1));
        assert_eq!(of("<link rel='icon Manifest' href=' m.json ' crossorigin=use-credentials>"), Some(("https://a.example/x/m.json".into(), true)));
        assert_eq!(of("<link rel=manifest href=/m>"), Some(("https://a.example/m".into(), false)));
        assert_eq!((of("<link rel=manifest>"), of("<link rel=stylesheet href=x>")), (None, None));
    }

    #[test]
    fn a_script_has_the_user_asked_only_after_the_user_did_something() {
        assert!(!want() && !wanted());
        acted();
        assert!(want() && wanted() && !wanted());
        assert!(!want(), "once for each thing the user does");
    }
}
