//! The files the user gives a page, with `<input type=file>` or by dropping them on it.
//!
//! A script has a number for each, by which to ask for what is in it, and is told its name, type,
//! size and when it was last changed. Where it is kept the page never learns.

use crate::dom::{Dom, NodeId};
use crate::font::Fonts;
use crate::forms;
use crate::net::Net;
use crate::page::Page;
use std::cell::RefCell;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::rc::Rc;

enum Source {
    Path(PathBuf),
    Bytes(Vec<u8>),
}

/// A file the user chose, or one a script made and put into an input.
pub struct Picked {
    pub key: usize,
    pub name: String,
    pub kind: String,
    pub size: u64,
    /// In milliseconds since 1970.
    pub modified: f64,
    /// Where in the folder that was chosen it is, if one was.
    pub relative: String,
    source: Source,
}

thread_local! {
    /// The files given to the page of this thread. Their numbers are their places here.
    static KEPT: RefCell<Vec<Rc<Picked>>> = const { RefCell::new(Vec::new()) };
}

/// The files of the page before mean nothing to this one.
pub fn new_page() {
    KEPT.with(|k| k.borrow_mut().clear());
}

fn keep(make: impl FnOnce(usize) -> Picked) -> Rc<Picked> {
    KEPT.with(|k| {
        let mut all = k.borrow_mut();
        let file = Rc::new(make(all.len()));
        all.push(file.clone());
        file
    })
}

pub fn by_key(key: usize) -> Option<Rc<Picked>> {
    KEPT.with(|k| k.borrow().get(key).cloned())
}

/// A file made by a script.
pub fn made(name: String, kind: String, modified: f64, bytes: Vec<u8>) -> Rc<Picked> {
    keep(|key| Picked { key, name, kind, size: bytes.len() as u64, modified, relative: String::new(), source: Source::Bytes(bytes) })
}

fn stamp(m: &std::fs::Metadata) -> f64 {
    m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0.0, |d| d.as_millis() as f64)
}

/// A file of the user's, if it is there to be read.
fn from_disk(path: PathBuf, relative: String) -> Option<Rc<Picked>> {
    let m = std::fs::metadata(&path).ok().filter(|m| m.is_file())?;
    let name = path.file_name()?.to_string_lossy().into_owned();
    Some(keep(|key| Picked { key, kind: mime(&name).to_string(), name, size: m.len(), modified: stamp(&m), relative, source: Source::Path(path) }))
}

impl Picked {
    /// The bytes from one place in it to another. One that has changed since it was given is not read.
    pub fn read(&self, from: u64, to: u64) -> Option<Vec<u8>> {
        let (from, to) = (from.min(self.size), to.min(self.size));
        let len = to.saturating_sub(from) as usize;
        match &self.source {
            Source::Bytes(b) => Some(b[from as usize..from as usize + len].to_vec()),
            Source::Path(p) => {
                let mut f = std::fs::File::open(p).ok()?;
                f.metadata().ok().filter(|m| m.len() == self.size && stamp(m) == self.modified)?;
                f.seek(SeekFrom::Start(from)).ok()?;
                let mut out = vec![0; len];
                f.read_exact(&mut out).ok()?;
                Some(out)
            }
        }
    }
}

/// Endings of file names and the types they stand for, as Chrome has them.
const KINDS: &[(&str, &str)] = &[
    ("png", "image/png"), ("jpg", "image/jpeg"), ("jpeg", "image/jpeg"), ("jfif", "image/jpeg"), ("gif", "image/gif"), ("webp", "image/webp"), ("svg", "image/svg+xml"), ("bmp", "image/bmp"),
    ("ico", "image/x-icon"), ("avif", "image/avif"), ("tif", "image/tiff"), ("tiff", "image/tiff"), ("heic", "image/heic"), ("mp3", "audio/mpeg"), ("wav", "audio/wav"), ("ogg", "audio/ogg"), ("oga", "audio/ogg"),
    ("flac", "audio/flac"), ("m4a", "audio/x-m4a"), ("aac", "audio/aac"), ("opus", "audio/ogg"), ("weba", "audio/webm"), ("mid", "audio/midi"), ("mp4", "video/mp4"), ("m4v", "video/x-m4v"), ("webm", "video/webm"),
    ("ogv", "video/ogg"), ("mov", "video/quicktime"), ("avi", "video/x-msvideo"), ("mkv", "video/x-matroska"), ("mpg", "video/mpeg"), ("mpeg", "video/mpeg"), ("html", "text/html"), ("htm", "text/html"),
    ("txt", "text/plain"), ("csv", "text/csv"), ("css", "text/css"), ("js", "text/javascript"), ("mjs", "text/javascript"), ("md", "text/markdown"), ("xml", "text/xml"), ("ics", "text/calendar"),
    ("vcf", "text/vcard"), ("pdf", "application/pdf"), ("json", "application/json"), ("zip", "application/x-zip-compressed"), ("zip", "application/zip"), ("gz", "application/x-gzip"), ("rtf", "application/rtf"), ("doc", "application/msword"),
    ("xls", "application/vnd.ms-excel"), ("ppt", "application/vnd.ms-powerpoint"), ("docx", "application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
    ("xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"), ("pptx", "application/vnd.openxmlformats-officedocument.presentationml.presentation"), ("wasm", "application/wasm"),
    ("xhtml", "application/xhtml+xml"), ("woff", "font/woff"), ("woff2", "font/woff2"), ("ttf", "font/ttf"), ("otf", "font/otf"),
];

/// The type a file is of by its name; empty if that is not known.
fn mime(name: &str) -> &'static str {
    let end = Path::new(name).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    KINDS.iter().find(|k| k.0 == end).map_or("", |k| k.1)
}

/// What the user is to be asked for.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Ask {
    /// The endings of the names of the files asked for; none for any.
    pub ends: Vec<String>,
    pub many: bool,
    pub folder: bool,
    /// The page that asks.
    pub from: Option<url::Url>,
}

/// The endings an `accept` attribute asks for. They go into what the system's chooser is told, so
/// nothing but letters, digits and what ties them together is let through.
fn endings(accept: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in accept.split(',').map(|w| w.trim().to_ascii_lowercase()) {
        match word.strip_prefix('.') {
            Some(end) => {
                if !end.is_empty() && end.len() < 32 && end.chars().all(|c| c.is_alphanumeric() || "._-+".contains(c)) {
                    out.push(end.to_string());
                }
            }
            None => {
                let (of, all) = (word.strip_suffix('*'), word == "*/*");
                out.extend(KINDS.iter().filter(|k| !all && (k.1 == word || of.is_some_and(|o| o.ends_with('/') && k.1.starts_with(o)))).map(|k| k.0.to_string()));
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|e| seen.insert(e.clone()));
    out
}

/// The files of a folder and of those in it, each with where it is from the folder on, sorted.
pub fn within(folder: &Path) -> Vec<(PathBuf, String)> {
    const MOST: usize = 20_000;
    let mut out = Vec::new();
    let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut left = vec![(folder.to_path_buf(), name)];
    while let Some((dir, at)) = left.pop() {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(kind) = e.file_type() else { continue };
            let place = format!("{at}/{}", e.file_name().to_string_lossy());
            // What only points somewhere else is not gone into.
            if kind.is_dir() {
                left.push((e.path(), place));
            } else if kind.is_file() && out.len() < MOST {
                out.push((e.path(), place));
            }
        }
    }
    out.sort();
    out
}

/// What is shown beside the button of an input for files.
pub fn shown(dom: &Dom, n: NodeId) -> String {
    match dom.files.get(&n).map(|f| &f[..]) {
        None | Some([]) => "No file chosen".into(),
        Some([one]) => one.name.clone(),
        Some(all) => format!("{} files", all.len()),
    }
}

impl Page {
    /// Have the user asked for the files of an input. What is chosen comes to `chosen`.
    pub(crate) fn ask_files(&mut self, n: NodeId) {
        // The user is busy answering already.
        let Some(e) = self.dom.element(n).filter(|_| self.choosing.is_none() && !forms::disabled(&self.dom, n)) else { return };
        let folder = e.attr("webkitdirectory").is_some();
        self.pending_ask = Some(Ask { ends: if folder { Vec::new() } else { endings(e.attr("accept").unwrap_or("")) }, many: e.attr("multiple").is_some(), folder, from: Some(self.url.clone()) });
        self.choosing = Some(n);
        // One press opens one chooser.
        crate::apart::spend();
    }

    /// The user chose these files, or none at all.
    pub fn chosen(&mut self, net: &mut Net, fonts: &mut Fonts, files: Vec<(PathBuf, String)>) {
        let Some(n) = self.choosing.take().filter(|&n| n < self.dom.nodes.len()) else { return };
        let same = |was: &[Rc<Picked>]| was.len() == files.len() && was.iter().zip(&files).all(|(a, b)| matches!(&a.source, Source::Path(p) if *p == b.0) && std::fs::metadata(&b.0).is_ok_and(|m| stamp(&m) == a.modified));
        if files.is_empty() || self.dom.files.get(&n).is_some_and(|was| same(was)) {
            self.send(net, fonts, "cancel", Some(n), (0.0, 0.0), "");
            return;
        }
        self.give(net, fonts, n, files);
    }

    /// Put files of the user's into an input.
    pub(crate) fn give(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId, files: Vec<(PathBuf, String)>) {
        let list: Vec<Rc<Picked>> = files.into_iter().filter_map(|(p, at)| from_disk(p, at)).collect();
        if list.is_empty() {
            return;
        }
        self.dom.files.insert(n, list);
        self.value_changed(&[n]);
        self.send(net, fonts, "input", Some(n), (0.0, 0.0), "");
        self.send(net, fonts, "change", Some(n), (0.0, 0.0), "");
    }

    /// The input for files at a place, if files can be dropped there.
    fn taker(&self, x: f32, y: f32) -> Option<NodeId> {
        let mut cur = self.find(x, y).map(|f| f.0);
        while let Some(n) = cur {
            if self.dom.element(n).is_some_and(|e| e.tag == "input" && forms::input_type(e) == "file") && !forms::disabled(&self.dom, n) {
                return Some(n);
            }
            cur = self.dom.up(n);
        }
        None
    }

    /// Files are held over a place of the page, or (with `None`) no longer. Scripts hear of it.
    /// Answers whether the page would take them.
    pub fn drag_files(&mut self, net: &mut Net, fonts: &mut Fonts, at: Option<(f32, f32)>) -> bool {
        self.sync(net, fonts);
        let at = if self.far_files(at, None) { None } else { at };
        let node = at.and_then(|p| self.find(p.0, p.1)).map(|f| f.0);
        let old = std::mem::replace(&mut self.dragged, node);
        let place = at.unwrap_or_default();
        if let Some(o) = old.filter(|&o| node != Some(o) && o < self.dom.nodes.len()) {
            self.send(net, fonts, "dragleave", Some(o), place, "");
        }
        let Some(n) = node else { return false };
        if old != node {
            self.send(net, fonts, "dragenter", Some(n), place, "");
        }
        // A page says that it takes them by not letting the event go its way.
        !self.send(net, fonts, "dragover", Some(n), place, "") || self.taker(place.0, place.1).is_some()
    }

    /// Files were dropped on a place of the page. Answers whether it had use for them.
    /// A whole folder is only given to it once the user has said so: then this waits in `pending_folders`.
    pub fn drop_files(&mut self, net: &mut Net, fonts: &mut Fonts, at: (f32, f32), paths: Vec<PathBuf>) -> bool {
        self.dropping(net, fonts, at, paths, false)
    }

    /// The same once the user has agreed to what folders there are among them.
    pub fn drop_folders(&mut self, net: &mut Net, fonts: &mut Fonts, at: (f32, f32), paths: Vec<PathBuf>) -> bool {
        self.dropping(net, fonts, at, paths, true)
    }

    fn dropping(&mut self, net: &mut Net, fonts: &mut Fonts, (x, y): (f32, f32), paths: Vec<PathBuf>, agreed: bool) -> bool {
        self.sync(net, fonts);
        if self.far_files(Some((x, y)), Some(&paths)) {
            self.drag_files(net, fonts, None);
            return true;
        }
        crate::ext::page::dropped(&paths);
        let wanted = self.drag_files(net, fonts, Some((x, y)));
        if wanted && !agreed && !crate::ext::page::ours() && paths.iter().any(|p| p.is_dir()) {
            self.pending_folders = Some(((x, y), paths));
            return true;
        }
        let node = self.dragged.take();
        let Some(n) = node.filter(|_| wanted) else {
            if let Some(n) = node {
                self.send(net, fonts, "dragleave", Some(n), (x, y), "");
            }
            return false;
        };
        let key = |p: PathBuf| from_disk(p, String::new()).map(|f| f.key);
        let all = paths.iter().filter_map(|p| {
            if !p.is_dir() {
                return key(p.clone()).map(|k| serde_json::json!(k));
            }
            let name = p.file_name()?.to_string_lossy().into_owned();
            // Where each is from the folder on.
            let inside: Vec<(String, usize)> = within(p).into_iter().filter_map(|(f, at)| Some((at.get(name.len() + 1..)?.to_string(), key(f)?))).collect();
            Some(serde_json::json!([name, inside]))
        });
        let all = serde_json::Value::Array(all.collect()).to_string();
        if !self.send(net, fonts, "drop", Some(n), (x, y), &all) {
            return true;
        }
        // Left to itself, an input takes what is dropped on it: one, or as many as it has room for.
        let Some(n) = self.taker(x, y) else { return true };
        let (many, folder) = self.dom.element(n).map_or((false, false), |e| (e.attr("multiple").is_some(), e.attr("webkitdirectory").is_some()));
        let files = if folder {
            paths.iter().filter(|p| p.is_dir()).flat_map(|p| within(p)).collect()
        } else {
            paths.into_iter().filter(|p| p.is_file()).take(if many { usize::MAX } else { 1 }).map(|p| (p, String::new())).collect()
        };
        self.give(net, fonts, n, files);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interact::tests::Hands;

    /// A folder with files in it, gone at the end.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let at = std::env::temp_dir().join(format!("swish-files-{}-{name}", std::process::id()));
            std::fs::create_dir_all(at.join("sub")).unwrap();
            for (n, text) in [("a.txt", "one"), ("b.PNG", "picture"), ("sub/c.unknown", "deep")] {
                std::fs::write(at.join(n), text).unwrap();
            }
            Folder(at)
        }

        fn file(&self, name: &str) -> (PathBuf, String) {
            (self.0.join(name), String::new())
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn give(h: &mut Hands, files: Vec<(PathBuf, String)>) {
        h.page.chosen(&mut h.net, &mut h.fonts, files);
    }

    #[test]
    fn a_press_asks_for_the_files_the_input_is_for() {
        let mut h = Hands::on("<input type=file id=i accept='.TXT, image/png,.a;b, text/*' multiple><input type=file id=d webkitdirectory accept='.x'><input type=file id=off disabled>");
        h.click("i");
        h.settle();
        let ask = h.page.pending_ask.take().unwrap();
        assert!(ask.many && !ask.folder);
        // What could say more to the chooser than an ending is left out.
        assert_eq!(ask.ends[..3], ["txt", "png", "html"]);
        assert!(ask.ends.iter().all(|e| !e.contains(';')) && ask.ends.contains(&"csv".into()));
        // One question at a time.
        h.click("d");
        h.settle();
        assert!(h.page.pending_ask.is_none());
        give(&mut h, Vec::new());
        h.click("off");
        h.click("d");
        h.settle();
        assert_eq!(h.page.pending_ask.take(), Some(Ask { folder: true, from: Some(h.page.url.clone()), ..Ask::default() }));
        give(&mut h, Vec::new());
        // By the keyboard too, but not by a script alone.
        h.key(" ", 0);
        h.settle();
        assert!(h.page.pending_ask.take().is_some());
        give(&mut h, Vec::new());
        assert_eq!(h.eval("i.click(); try { i.showPicker() } catch (e) { e.name }"), "NotAllowedError");
        h.settle();
        assert!(h.page.pending_ask.is_none());
        assert_eq!((endings("*/*"), endings("video/*,video/mp4").len(), endings("nonsense, .")), (Vec::<String>::new(), 9, Vec::new()));
    }

    #[test]
    fn scripts_get_what_was_chosen_but_not_where_it_is() {
        let at = Folder::new("chosen");
        let mut h = Hands::on("<form id=f><input type=file id=i name=up required multiple></form><script>for (const k of ['input','change','cancel']) document.addEventListener(k, (e) => heard.push(k))</script>");
        assert_eq!(h.eval("[i.files.length, i.value, i.validity.valueMissing, i.files === i.files]"), "0,,true,true");
        h.click("i");
        h.settle();
        h.heard();
        give(&mut h, vec![at.file("a.txt"), at.file("b.PNG")]);
        assert_eq!(h.heard(), "input i, input, change i, change");
        assert_eq!(h.eval("[i.files.length, i.value, i.files[0].name, i.files[0].type, i.files[0].size, i.files.item(1).type, i.files[0] instanceof File, i.files[0].webkitRelativePath, i.checkValidity()]"), "2,C:\\fakepath\\a.txt,a.txt,text/plain,3,image/png,true,,true");
        assert!(h.eval("JSON.stringify(Object.getOwnPropertyNames(i.files[0]).map(k => String(i.files[0][k])))").find("swish-files").is_none());
        // Read whole and in part, and sent with a form.
        h.eval("var got = []; i.files[0].text().then(t => got.push(t)); i.files[1].slice(1, 4).text().then(t => got.push(t)); 1");
        assert_eq!(h.eval("got.join()"), "one,ict");
        assert_eq!(h.eval("new FormData(f).getAll('up').map(x => x.name).join()"), "a.txt,b.PNG");
        // The same again changes nothing, and neither does choosing none.
        for files in [vec![at.file("a.txt"), at.file("b.PNG")], Vec::new()] {
            h.click("i");
            h.settle();
            h.heard();
            give(&mut h, files);
            assert_eq!(h.heard(), "cancel");
        }
        // Nothing comes of an answer nobody asked for.
        give(&mut h, vec![at.file("a.txt")]);
        assert_eq!(h.heard(), "");
        // A file that has changed is no longer the one that was given.
        std::fs::write(at.0.join("a.txt"), "another").unwrap();
        h.eval("got = []; i.files[0].text().then(t => got.push(t), e => got.push(e.name)); 1");
        assert_eq!(h.eval("got.join()"), "NotReadableError");
        assert_eq!(h.eval("try { i.value = 'x' } catch (e) { e.name }"), "InvalidStateError");
        assert_eq!(h.eval("i.value = ''; [i.files.length, i.value]"), "0,");
    }

    #[test]
    fn scripts_can_put_files_of_their_own_into_an_input() {
        let mut h = Hands::on("<form id=f method=post enctype='multipart/form-data' action=/up><input type=file id=i name=up></form>");
        assert_eq!(h.eval("const d = new DataTransfer(); d.items.add(new File(['abc'], 'm.txt', {type: 'text/plain', lastModified: 5})); i.files = d.files; [i.value, i.files[0].size, i.files[0].lastModified]"), "C:\\fakepath\\m.txt,3,5");
        assert_eq!(h.eval("i.files = null; try { i.files = [] } catch (e) { e.name + i.files.length }"), "TypeError1");
        h.eval("f.submit(); 1");
        let (_, body) = h.page.pending_nav.take().unwrap();
        let text = String::from_utf8(body.unwrap().1).unwrap();
        assert!(text.contains("name=\"up\"; filename=\"m.txt\"\r\nContent-Type: text/plain\r\n\r\nabc\r\n"), "{text}");
    }

    #[test]
    fn a_folder_is_given_with_all_that_is_in_it() {
        let at = Folder::new("folder");
        let all = within(&at.0);
        let top = at.0.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(all.iter().map(|f| f.1.clone()).collect::<Vec<_>>(), [format!("{top}/a.txt"), format!("{top}/b.PNG"), format!("{top}/sub/c.unknown")]);
        let mut h = Hands::on("<input type=file id=i webkitdirectory>");
        h.click("i");
        h.settle();
        give(&mut h, all);
        assert_eq!(h.eval("[i.files.length, i.files[2].type, i.files[2].webkitRelativePath.split('/').slice(1)]"), "3,,sub,c.unknown");
        assert_eq!(shown(&h.page.dom, h.id("i")), "3 files");
    }

    #[test]
    fn files_can_be_dropped_on_an_input_or_a_page_that_takes_them() {
        let at = Folder::new("dropped");
        let mut h = Hands::on("<input type=file id=i style='display:block'><div id=t style='height:50px'></div><p id=p>text</p><script>for (const k of ['dragenter','dragover','dragleave','drop']) t.addEventListener(k, (e) => { heard.push(k + [...e.dataTransfer.types]); if (k === 'drop') heard.push(e.dataTransfer.files[0].name); e.preventDefault(); })</script>");
        let files = || vec![at.file("a.txt").0, at.file("b.PNG").0];
        let (x, y) = h.middle("i");
        assert!(h.page.drop_files(&mut h.net, &mut h.fonts, (x, y), files()));
        assert_eq!((h.eval("i.files.length + i.files[0].name"), h.heard()), ("1a.txt".into(), "input i, change i".into()));
        let (x, y) = h.middle("t");
        assert!(h.page.drag_files(&mut h.net, &mut h.fonts, Some((x, y))));
        assert!(!h.page.drag_files(&mut h.net, &mut h.fonts, None));
        assert_eq!(h.heard(), "dragenterFiles, dragoverFiles, dragleaveFiles");
        assert!(h.page.drop_files(&mut h.net, &mut h.fonts, (x, y), files()));
        assert_eq!(h.heard(), "dragenterFiles, dragoverFiles, dropFiles, a.txt");
        let (x, y) = h.middle("p");
        assert!(!h.page.drop_files(&mut h.net, &mut h.fonts, (x, y), files()));
    }

    #[test]
    fn a_folder_is_dropped_only_once_the_user_agrees() {
        let at = Folder::new("whole");
        let mut h = Hands::on("<div id=t style='height:50px'></div><p id=p>text</p><script>var got = [];\
            const walk = (e) => { if (e.isFile) { e.file((f) => f.text().then((x) => got.push(e.fullPath.split('/').slice(2).join('/') + '=' + x + ':' + f.webkitRelativePath))); return; }\
              const r = e.createReader(), more = () => r.readEntries((l) => { got.push(l.length); if (l.length) { l.forEach(walk); more(); } }); more(); };\
            t.ondragover = (e) => e.preventDefault(); t.ondragleave = () => heard.push('leave');\
            t.ondrop = (e) => { e.preventDefault(); top.items = e.dataTransfer.items; top.entries = [...e.dataTransfer.items].map((i) => i.webkitGetAsEntry()); heard.push(entries.map((x) => x.isDirectory + ':' + x.fullPath.length).join()); entries.forEach(walk); }</script>");
        let (x, y) = h.middle("t");
        let paths = || vec![at.0.clone(), at.0.join("a.txt")];
        // The page hears of nothing but that something is over it.
        assert!(h.page.drop_files(&mut h.net, &mut h.fonts, (x, y), paths()));
        assert_eq!((h.page.pending_folders.take().unwrap().1, h.heard()), (paths(), String::new()));
        // The user said no.
        h.page.drag_files(&mut h.net, &mut h.fonts, None);
        assert_eq!(h.heard(), "leave");
        assert!(h.page.drop_folders(&mut h.net, &mut h.fonts, (x, y), paths()));
        let name = at.0.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(h.heard(), format!("true:{},false:6", name.len() + 1));
        let wait = |h: &mut Hands| for _ in 0..40 {
            h.page.pump(&mut h.net, &mut h.fonts, 0.0, 800.0, 600.0);
            std::thread::sleep(std::time::Duration::from_millis(3));
        };
        wait(&mut h);
        assert_eq!(h.eval("got.sort().join()"), "0,0,1,3,=one:,a.txt=one:,b.PNG=picture:,sub/c.unknown=deep:");
        // What is not there, or is something else, is an error; and so is changing anything.
        h.eval("got = []; var d = entries[0]; const no = (e) => got.push(e.name), ok = (e) => got.push(e.name + '!'); d.getFile('sub/c.unknown', {}, ok, no); d.getFile('sub', {}, ok, no); d.getDirectory('sub', {}, ok, no); d.getFile('../../../x', {}, ok, no); d.getFile('new', { create: true }, ok, no); d.getParent(ok); d.getFile('none'); 1");
        wait(&mut h);
        assert_eq!(h.eval("got.join()"), "c.unknown!,TypeMismatchError,sub!,NotFoundError,SecurityError,!");
        assert_eq!(h.eval("[d.filesystem.root.isDirectory, d.filesystem === entries[1].filesystem, entries[0] === d, items.length, FileSystemEntry.name, (() => { try { new FileSystemEntry() } catch (e) { return e.name } })()]"), "true,true,true,0,FileSystemEntry,TypeError");
        // A page that has no use for it is not asked about.
        let (x, y) = h.middle("p");
        assert!(!h.page.drop_files(&mut h.net, &mut h.fonts, (x, y), paths()));
        assert!(h.page.pending_folders.is_none());
    }
}
