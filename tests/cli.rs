//! The browser as it is run from a command line, without a window: what each option prints
//! or writes for pages kept in files of the test's own.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const P: &str = "This is a sentence of the article, which goes on for a while, and then goes on some more so that it says enough to count.";

/// A folder of the test's own, taken away again when the test is over.
struct Folder(PathBuf);

impl std::ops::Deref for Folder {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for Folder {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A folder with these files in it.
fn folder(name: &str, files: &[(&str, &str)]) -> Folder {
    let dir = std::env::temp_dir().join(format!("swish-cli-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (file, text) in files {
        std::fs::write(dir.join(file), text).unwrap();
    }
    Folder(dir)
}

/// Run the browser with a profile of its own, so that nothing of the user's is read or written.
fn swish(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_swish")).args(args).current_dir(dir).env("SWISH_PROFILE", dir.join("profile")).output().unwrap()
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n")
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).replace("\r\n", "\n")
}

/// The width and height a PNG file says it has.
fn png_size(path: &Path) -> (u32, u32) {
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "{} is not a PNG", path.display());
    let n = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
    (n(16), n(20))
}

const PAGE: &str = "<!DOCTYPE html><title>Page</title><style>p { color: red }</style>\
    <script>console.log('said'); addEventListener('DOMContentLoaded', function () { document.querySelector('.b').textContent = 'scripted'; });</script>\
    <body style='margin:0'><h1 id=h>Heading</h1><p class=a>first <b>bold</b></p><p class=b>second</p>";

#[test]
fn it_says_what_it_is_and_what_it_takes() {
    let dir = folder("version", &[]);
    let v = swish(&dir, &["--version"]);
    assert!(v.status.success());
    assert!(out(&v).starts_with(&format!("Swish {}", env!("CARGO_PKG_VERSION"))), "{}", out(&v));
    assert_eq!(out(&swish(&dir, &["-V"])), out(&v));
    let help = out(&swish(&dir, &["--help"]));
    for option in ["--screenshot=FILE", "--dump-text", "--eval=CODE", "--private", "--window-size=W,H", "--version"] {
        assert!(help.contains(option), "the help names {option}");
    }
    assert_eq!(out(&swish(&dir, &["-h"])), help);
}

#[test]
fn the_text_and_the_parts_of_a_page_are_printed() {
    let dir = folder("dump", &[("page.html", PAGE)]);
    let text = swish(&dir, &["--dump-text", "page.html"]);
    assert!(text.status.success());
    assert_eq!(out(&text), "Headingfirst boldscripted\n");
    // Without scripts the page is as it was written; unknown options are let be.
    assert_eq!(out(&swish(&dir, &["--no-script", "--some-option-of-another-browser", "--dump-text", "page.html"])), "Headingfirst boldsecond\n");
    // So it is when the user has set that in the profile; a damaged file of settings says nothing.
    let set = |text: &str| std::fs::create_dir_all(dir.join("profile")).and_then(|_| std::fs::write(dir.join("profile/settings.json"), text)).unwrap();
    set(r#"{"scripts": "off"}"#);
    assert_eq!(out(&swish(&dir, &["--dump-text", "page.html"])), "Headingfirst boldsecond\n");
    set(r#"{"scripts": "of"#);
    assert_eq!(out(&swish(&dir, &["--dump-text", "page.html"])), "Headingfirst boldscripted\n");
    std::fs::remove_dir_all(dir.join("profile")).unwrap();
    // The page of the settings runs its scripts all the same, and says what this run was told, but no password.
    let says = out(&swish(&dir, &["--no-script", "--zoom=120", "--allow-trackers", "--proxy=http://me:secret@proxy.example:1", "--ca-file=ca.pem", "--dump-text", "about:settings"]));
    for flag in ["--no-script", "--zoom", "--allow-trackers", "--proxy", "--ca-file"] {
        assert!(says.contains(&format!("Set by {flag} for this run")), "{flag}: {says}");
    }
    assert!(!says.contains("secret"));
    // The first element a selector matches.
    assert_eq!(out(&swish(&dir, &["--query=p.a b", "page.html"])), "bold\n");
    assert_eq!(out(&swish(&dir, &["--query", "body > p", "page.html"])), "first bold\n");
    assert_eq!(out(&swish(&dir, &["--query=article", "page.html"])), "", "nothing matches, nothing is printed");
    let bad = swish(&dir, &["--query=p >", "page.html"]);
    assert_eq!((bad.status.code(), err(&bad).trim()), (Some(2), "error: invalid selector"));
    // What the console is told goes to the standard error only when asked for.
    assert!(!err(&text).contains("said"));
    assert!(err(&swish(&dir, &["--console", "--dump-text", "page.html"])).contains("said"));
    // The boxes of the page, laid out.
    let layout = out(&swish(&dir, &["--dump-layout", "--window-size=400,300", "page.html"]));
    assert!(layout.lines().count() > 4 && layout.contains("400"), "{layout}");
    // The document as a tree.
    let dom = out(&swish(&dir, &["--dump-dom", "page.html"]));
    assert!(dom.starts_with("<!DOCTYPE html>\n<html>\n"), "{dom}");
    assert!(dom.contains("<h1 id=\"h\">") && dom.contains("scripted"), "{dom}");
    // The requests made: the page itself is one.
    let network = out(&swish(&dir, &["--dump-network", "page.html"]));
    assert!(network.lines().any(|l| l.starts_with("GET") && l.ends_with("/page.html")), "{network}");
    // An element looked into: where it lies, the rules that match it and what they come to.
    let seen = out(&swish(&dir, &["--inspect=p.a", "page.html"]));
    assert!(seen.contains("html > body > p.a") && seen.contains("color: rgb(255, 0, 0)"), "{seen}");
    let none = swish(&dir, &["--inspect=video", "page.html"]);
    assert_eq!((none.status.code(), err(&none).trim()), (Some(2), "error: nothing matches video"));
    // How long each part took, for those who measure.
    let timed = swish(&dir, &["--timing", "--hold-ms=1", "--dump-text", "page.html"]);
    let line = err(&timed);
    let line = line.lines().find(|l| l.starts_with('{')).expect("a line of JSON");
    for part in ["fetch_ms", "parse_ms", "style_ms", "layout_ms", "paint_ms", "script_ms", "encode_ms", "total_ms", "nodes", "doc_height"] {
        assert!(line.contains(&format!("\"{part}\":")), "{part} in {line}");
    }
}

#[test]
fn scripts_are_asked_what_they_make_of_a_page() {
    let dir = folder("eval", &[("page.html", PAGE), ("later.html", "<!DOCTYPE html><title>Soon</title><script>setTimeout(function () { document.title = 'Later'; }, 30);</script>")]);
    assert_eq!(out(&swish(&dir, &["--eval=document.title + ' ' + document.querySelectorAll('p').length", "page.html"])), "Page 2\n");
    assert_eq!(out(&swish(&dir, &["--eval", "1 + 1", "page.html"])), "2\n");
    // Timers have run by the time the question is put.
    assert_eq!(out(&swish(&dir, &["--eval=document.title", "later.html"])), "Later\n");
    // With nothing asked for, a page without a window still runs, and nothing is printed of it but a line.
    let quiet = swish(&dir, &["--headless", "--private", "--allow-trackers", "page.html"]);
    assert!(quiet.status.success());
    assert_eq!(out(&quiet), "\n");
    // The start page, when no address is given.
    assert_eq!(out(&swish(&dir, &["--headless", "--eval=location.href"])), "about:blank\n");
    // Watched in real time, until the answer has settled or time is up.
    let watched = swish(&dir, &["--wait=2.5", "--eval=document.title", "--screenshot=watched.png", "--window-size=120,80", "later.html"]);
    assert_eq!(out(&watched), "Later\n");
    assert_eq!(png_size(&dir.join("watched.png")), (120, 80));
}

#[test]
fn pictures_are_taken_of_pages_and_of_the_window() {
    let tall = "<!DOCTYPE html><title>Tall</title><body style='margin:0;background:rgb(0,0,255)'><div style='height:1000px'></div>";
    let dir = folder("shots", &[("tall.html", tall), ("page.html", PAGE)]);
    assert!(swish(&dir, &["--screenshot=view.png", "--window-size=320,200", "tall.html"]).status.success());
    assert_eq!(png_size(&dir.join("view.png")), (320, 200));
    // The whole page, and at twice as many pixels to each of the page's.
    assert!(swish(&dir, &["--screenshot", "whole.png", "--full-page", "--window-size", "320x200", "--device-scale-factor=2", "tall.html"]).status.success());
    assert_eq!(png_size(&dir.join("whole.png")), (640, 2000));
    // Sizes and scales that make no sense are not taken.
    assert!(swish(&dir, &["--screenshot=odd.png", "--window-size=wide", "--device-scale-factor=-3", "tall.html"]).status.success());
    assert_eq!(png_size(&dir.join("odd.png")), (1024, 768));
    // The picture is of the page: blue all over.
    let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(dir.join("view.png")).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut pixels).unwrap();
    assert_eq!(&pixels[..6], [0, 0, 255, 0, 0, 255]);
    // Somewhere that cannot be written to is an error.
    let lost = swish(&dir, &["--screenshot=no/such/folder/x.png", "tall.html"]);
    assert_eq!(lost.status.code(), Some(1));
    assert!(err(&lost).starts_with("error: no/such/folder/x.png"), "{}", err(&lost));
    // The window with its tabs and toolbar, a tab for each address, a menu open if asked for.
    let shot = swish(&dir, &["--window-screenshot=window.png", "--window-menu=View", "--zoom=150%", "--window-size=640,400", "tall.html", "page.html"]);
    assert!(shot.status.success(), "{}", err(&shot));
    assert_eq!(png_size(&dir.join("window.png")), (640, 400 + 108));
    assert!(swish(&dir, &["--window-screenshot", "tools.png", "--devtools=elements", "--window-size=640,400"]).status.success());
    assert_eq!(png_size(&dir.join("tools.png")), (640, 400 + 108));
    assert_eq!(swish(&dir, &["--window-screenshot=no/such/folder/x.png"]).status.code(), Some(1));
}

#[test]
fn the_article_of_a_page_is_shown_by_itself() {
    let article = format!("<!DOCTYPE html><title>Piece</title><nav>Elsewhere</nav><article><p>{P}</p><p>{P}</p><p>{P}</p></article><footer>Foot</footer>");
    let dir = folder("reader", &[("article.html", &article), ("page.html", PAGE)]);
    let read = out(&swish(&dir, &["--reader", "--dump-text", "article.html"]));
    assert!(read.starts_with("Piece") && read.contains(P) && !read.contains("Elsewhere") && !read.contains("Foot"), "{read}");
    // A page with no article is shown whole, and the reader is told.
    let whole = swish(&dir, &["--reader", "--dump-text", "page.html"]);
    assert_eq!(out(&whole), "Headingfirst boldscripted\n");
    assert!(err(&whole).contains("There is no article on this page to show by itself"));
}

#[test]
fn a_list_of_addresses_is_visited() {
    let hop = "<!DOCTYPE html><title>Hop</title><script>location.href = 'page.html';</script>";
    let dir = folder("visit", &[("page.html", PAGE), ("hop.html", hop), ("blank.html", "<!DOCTYPE html><title>Nothing</title>")]);
    std::fs::write(dir.join("list.txt"), "# pages to go to\npage.html\n\nhop.html\nblank.html\n").unwrap();
    std::fs::create_dir_all(dir.join("shots")).unwrap();
    let visited = swish(&dir, &["--visit=list.txt", "--screenshot=shots", "--window-size=200,100"]);
    assert!(visited.status.success(), "{}", err(&visited));
    let lines: Vec<serde_json::Value> = out(&visited).lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.len(), 3);
    assert_eq!((lines[0]["site"].as_str(), lines[0]["title"].as_str(), lines[0]["error"].is_null()), (Some("page.html"), Some("Page"), true));
    assert!(lines[0]["url"].as_str().unwrap().ends_with("/page.html") && lines[0]["ms"].is_number());
    // A page that sends its visitor on is followed to where it sends them.
    assert_eq!((lines[1]["site"].as_str(), lines[1]["title"].as_str()), (Some("hop.html"), Some("Page")));
    assert!(lines[1]["url"].as_str().unwrap().ends_with("/page.html"));
    // A page that shows nothing is said to.
    assert_eq!((lines[2]["title"].as_str(), lines[2]["error"].as_str()), (Some("Nothing"), Some("blank page")));
    for shot in ["000.png", "001.png", "002.png"] {
        assert_eq!(png_size(&dir.join("shots").join(shot)), (200, 100));
    }
    let lost = swish(&dir, &["--visit=no-such-list.txt"]);
    assert_eq!(lost.status.code(), Some(1));
    assert!(err(&lost).starts_with("error: no-such-list.txt"));
}

#[test]
fn extensions_are_installed_listed_used_and_removed() {
    let manifest = r#"{"manifest_version": 3, "name": "Titler", "version": "2.1", "content_scripts": [{"matches": ["<all_urls>"], "js": ["title.js"]}]}"#;
    let dir = folder("extensions", &[("page.html", PAGE)]);
    std::fs::create_dir_all(dir.join("titler")).unwrap();
    std::fs::write(dir.join("titler/manifest.json"), manifest).unwrap();
    std::fs::write(dir.join("titler/title.js"), "document.title = 'Titled';").unwrap();
    assert_eq!(out(&swish(&dir, &["--list-extensions"])), "", "a new profile has none");
    // For one run only.
    assert_eq!(out(&swish(&dir, &["--load-extension=titler", "--eval=document.title", "page.html"])), "Titled\n");
    assert_eq!(out(&swish(&dir, &["--eval=document.title", "page.html"])), "Page\n");
    let lost = swish(&dir, &["--load-extension", "no-such-folder, ,titler", "--eval=document.title", "page.html"]);
    assert_eq!(out(&lost), "Titled\n", "what cannot be loaded is passed over");
    assert!(err(&lost).contains("extension no-such-folder:"));
    // Installed into the profile, it is there for every run until it is removed.
    let installed = swish(&dir, &["--install-extension=titler"]);
    assert!(installed.status.success(), "{}", err(&installed));
    let said = out(&installed);
    let id = said.trim().rsplit_once('(').unwrap().1.trim_end_matches(')').to_string();
    assert_eq!(said, format!("installed Titler 2.1 ({id})\n"));
    assert_eq!(out(&swish(&dir, &["--list-extensions"])), format!("{id}\tTitler\t2.1\tManifest V3\n"));
    assert_eq!(out(&swish(&dir, &["--eval=document.title", "page.html"])), "Titled\n");
    // The page shows it, and where it came from; one that was turned off there does nothing, and is listed as off.
    let page = out(&swish(&dir, &["--dump-text", "about:extensions"]));
    assert!(page.contains("Titler 2.1") && page.contains("Added from") && page.contains("titler"), "{page}");
    let marks = dir.join("profile/extensions.json");
    let said: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&marks).unwrap()).unwrap();
    let mut off = said.clone();
    off["extensions"][&id]["off"] = true.into();
    std::fs::write(&marks, off.to_string()).unwrap();
    assert_eq!(out(&swish(&dir, &["--eval=document.title", "page.html"])), "Page\n");
    assert_eq!(out(&swish(&dir, &["--list-extensions"])), format!("{id}\tTitler\t2.1\tManifest V3\tOff\n"));
    // A profile from before there was such a file has every extension on.
    std::fs::remove_file(&marks).unwrap();
    assert_eq!(out(&swish(&dir, &["--eval=document.title", "page.html"])), "Titled\n");
    assert_eq!(out(&swish(&dir, &[&format!("--remove-extension={id}")])), format!("removed {id}\n"));
    assert_eq!(out(&swish(&dir, &["--list-extensions"])), "");
    // What is not there cannot be removed or installed.
    let gone = swish(&dir, &["--remove-extension", &id]);
    assert_eq!((gone.status.code(), err(&gone).trim()), (Some(1), format!("error: {id} is not installed").as_str()));
    assert_eq!(swish(&dir, &["--remove-extension=../elsewhere"]).status.code(), Some(1));
    let none = swish(&dir, &["--install-extension=no-such-folder"]);
    assert_eq!(none.status.code(), Some(1));
    assert!(err(&none).starts_with("error: "));
}

#[test]
fn an_extension_keeps_what_it_stores_and_reads_its_own_files() {
    let manifest = r#"{"manifest_version": 3, "name": "Counter", "version": "1.5", "description": "Counts <visits> & greets", "default_locale": "en",
        "content_scripts": [{"matches": ["<all_urls>"], "js": ["count.js"]}]}"#;
    let script = "const api = typeof browser === 'object' ? browser : chrome;\
        const seen = [];\
        api.storage.onChanged.addListener((changes, area) => seen.push(area + ':' + Object.keys(changes).map(k => k + '=' + changes[k].oldValue + '>' + changes[k].newValue)));\
        api.storage.local.get({ visits: 0 }).then(got => api.storage.local.set({ visits: got.visits + 1 })).then(() => api.storage.local.get('visits')).then(got => {\
            const file = new XMLHttpRequest(); file.open('GET', api.runtime.getURL('/kept.txt'), false); file.send();\
            document.title = [got.visits, seen, api.i18n.getMessage('GREETING', ['you', 'unused']), api.i18n.getMessage('none'), file.responseText.trim(), api.runtime.getManifest().version, api.runtime.getURL('a.txt') === 'chrome-extension://' + api.runtime.id + '/a.txt'].join(' | ');\
        });";
    let dir = folder("extension-data", &[("page.html", PAGE)]);
    std::fs::create_dir_all(dir.join("counter/_locales/en")).unwrap();
    std::fs::write(dir.join("counter/manifest.json"), manifest).unwrap();
    std::fs::write(dir.join("counter/count.js"), script).unwrap();
    std::fs::write(dir.join("counter/kept.txt"), "kept in the package\n").unwrap();
    std::fs::write(dir.join("counter/_locales/en/messages.json"), r#"{"greeting": {"message": "Hello, $1! It costs $$5"}}"#).unwrap();
    let title = |more: &[&str]| out(&swish(&dir, &[more, &["--load-extension=counter", "--eval=document.title", "page.html"]].concat()));
    assert_eq!(title(&[]), "1 | local:visits=undefined>1 | Hello, you! It costs $5 | | kept in the package | 1.5 | true\n");
    // What it stored is there the next time, in the profile.
    assert_eq!(title(&[]), "2 | local:visits=1>2 | Hello, you! It costs $5 | | kept in the package | 1.5 | true\n");
    let kept: Vec<_> = std::fs::read_dir(dir.join("profile/extension-data")).unwrap().flatten().collect();
    assert_eq!(kept.len(), 1);
    assert_eq!(std::fs::read_to_string(kept[0].path()).unwrap(), r#"{"local":{"visits":2}}"#);
    // A private session is shown nothing that was kept and writes nothing down, though what it stores is there while it runs.
    assert!(title(&["--private"]).starts_with("1 | local:visits=undefined>1 | "));
    assert!(title(&["--incognito"]).starts_with("1 | "));
    assert_eq!(std::fs::read_to_string(kept[0].path()).unwrap(), r#"{"local":{"visits":2}}"#);
    // The page that lists the extensions says what each is, with what it says of itself made harmless.
    let listed = out(&swish(&dir, &["--load-extension=counter", "--dump-text", "about:extensions"]));
    assert!(listed.contains("Counter 1.5") && listed.contains("Counts <visits> & greets") && listed.contains("what you see and type on every site") && listed.contains("For this run only"), "{listed}");
    let none = out(&swish(&dir, &["--dump-text", "about:extensions"]));
    assert!(none.contains("No extensions yet") && !none.contains("Counter"), "{none}");
}
