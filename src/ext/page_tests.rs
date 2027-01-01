use super::*;
use crate::font::Fonts;
use crate::net::Net;
use crate::page::Page;
use crate::tests::zip_of;
use std::path::Path;

const W: f32 = 1000.0;
const H: f32 = 800.0;

/// A page that is open, and the hands of its user.
struct Open {
    page: Page,
    net: Net,
    fonts: Fonts,
}

impl Open {
    fn at(address: &str) -> Open {
        let (mut net, mut fonts) = (Net::default(), Fonts::new());
        let page = Page::load_live(&Url::parse(address).unwrap(), &mut net, &mut fonts, W, H);
        Open { page, net, fonts }
    }

    fn with(address: &str, html: &str) -> Open {
        let (mut net, mut fonts) = (Net::default(), Fonts::new());
        let page = Page::build(&Url::parse(address).unwrap(), html, &mut net, &mut fonts, W, H, true);
        Open { page, net, fonts }
    }

    fn ask(&mut self, code: &str) -> String {
        self.page.ask(code, &mut self.net, &mut self.fonts)
    }

    fn click(&mut self, selector: &str) {
        self.page.layout(&mut self.net, &mut self.fonts, W, H);
        let at = self.ask(&format!("(function(){{var r=document.querySelector({selector:?}).getBoundingClientRect();return (r.left+r.width/2)+','+(r.top+r.height/2)}})()"));
        let (x, y) = at.split_once(',').unwrap_or_else(|| panic!("nothing is shown for {selector}: {at}"));
        let (x, y): (f32, f32) = (x.parse().unwrap(), y.parse().unwrap());
        self.page.pointer_down(&mut self.net, &mut self.fonts, x, y, 1);
        self.page.pointer_up(&mut self.net, &mut self.fonts, x, y, 1);
    }

    fn key(&mut self, name: &str) {
        let text = if name == " " { " " } else { "" };
        self.page.key(&mut self.net, &mut self.fonts, name, text, 0, true);
        self.page.key(&mut self.net, &mut self.fonts, name, text, 0, false);
    }

    fn text(&mut self, selector: &str) -> String {
        self.ask(&format!("Array.prototype.map.call(document.querySelectorAll({selector:?}),function(e){{return e.textContent}}).join('|')"))
    }

    fn focus(&mut self) -> String {
        self.ask("document.activeElement.dataset.do||document.activeElement.id||document.activeElement.tagName")
    }

    /// Let time pass until the page shows something, as its timers would in a window.
    fn until(&mut self, code: &str) {
        for _ in 0..500 {
            if self.ask(&format!("String(!!({code}))")) == "true" {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            self.page.pump(&mut self.net, &mut self.fonts, 0.0, W, H);
        }
        panic!("never came: {code}; the page says {}", self.text("#said"));
    }

    fn choose(&mut self, path: &Path, button: &str) {
        CHOSEN.with(|c| *c.borrow_mut() = Some(path.to_path_buf()));
        self.click(button);
    }
}

/// Files of a test, beside its profile and gone with it.
fn file(name: &str, bytes: &[u8]) -> PathBuf {
    let dir = crate::places::test_dir().join("from");
    let path = dir.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, bytes).unwrap();
    path
}

fn manifest(name: &str, version: &str, id: &str) -> String {
    format!(r#"{{"manifest_version": 2, "name": "{name}", "version": "{version}", "description": "Says <b>hello</b>", "applications": {{"gecko": {{"id": "{id}"}}}}, "permissions": ["tabs"],
        "content_scripts": [{{"matches": ["https://site.example/*"], "js": ["a.js"]}}]}}"#)
}

fn package(name: &str, version: &str, id: &str) -> Vec<u8> {
    zip_of(&[("manifest.json", &manifest(name, version, id)), ("a.js", "document.title = 'touched'")])
}

/// What a page of the site is called: an extension that is on changes that.
fn touched() -> bool {
    Open::with("https://site.example/", "<!DOCTYPE html><title>As it was</title><p>x").ask("document.title") == "touched"
}

fn fresh() -> Open {
    crate::places::reset();
    super::super::load_installed();
    Open::at(ADDRESS)
}

#[test]
fn an_extension_is_added_switched_and_removed() {
    let mut p = fresh();
    assert!(p.text("#none").contains("drop one on this page"), "an empty list says how to add one");
    let xpi = file("greeter.xpi", &package("Greeter <i>", "1.0", "greet@x.example"));
    // No is no.
    p.choose(&xpi, "#file");
    p.until("question");
    assert!(p.text(".box h2").starts_with("Add Greeter <i> 1.0?"), "{}", p.text(".box h2"));
    assert!(p.text(".box li").contains("what you see and type on site.example") && p.text(".box li").contains("address and title of every tab"), "{}", p.text(".box li"));
    assert_eq!(p.focus(), "no", "a key pressed for something else does no harm");
    p.key("Escape");
    assert_eq!((p.text(".e"), touched()), (String::new(), false));
    // Yes puts it in the profile, and what it asked about is what goes there, whatever the file is by then.
    let mut p = Open::at(ADDRESS);
    p.choose(&xpi, "#file");
    p.until("question");
    std::fs::write(&xpi, b"something else").unwrap();
    p.click(".box [data-do=yes]");
    assert!(p.text(".e h2").starts_with("Greeter <i> 1.0"), "{}", p.text("#said"));
    assert!(p.text(".e .from").contains("greeter.xpi") && p.text(".e .t").contains("Says <b>hello</b>"));
    assert!(touched());
    // Off holds for the pages after, and for the next start.
    let mut p = Open::at(ADDRESS);
    p.click(".sw");
    assert_eq!((p.ask("$('list').querySelector('.sw').getAttribute('aria-checked')"), p.focus()), ("false".to_string(), "switch".to_string()));
    assert!(p.text("#said").contains("reload"), "{}", p.text("#said"));
    assert!(!touched());
    held::load_installed();
    assert!(!touched() && held::all().len() == 1 && !held::all()[0].on);
    let mut p = Open::at(ADDRESS);
    p.click(".sw");
    assert!(touched());
    // Removing asks first, and takes what it stored.
    held::store("greet@x.example", "{\"local\":{\"a\":1}}");
    let data = crate::places::test_dir().join("extension-data/greet@x.example.json");
    assert!(data.exists());
    let mut p = Open::at(ADDRESS);
    p.click(".e [data-do=remove]");
    p.click(".box [data-do=no]");
    assert!(data.exists() && touched());
    let mut p = Open::at(ADDRESS);
    p.click(".e [data-do=remove]");
    p.click(".box [data-do=yes]");
    assert_eq!((p.text(".e"), data.exists(), touched()), (String::new(), false, false));
    // A page that is still open with its scripts writes nothing down again.
    held::store("greet@x.example", "{}");
    assert!(!data.exists());
}

#[test]
fn the_keyboard_does_all_of_it() {
    let mut p = fresh();
    let zip = file("k.zip", &package("Keys", "1", "keys@x.example"));
    CHOSEN.with(|c| *c.borrow_mut() = Some(zip));
    p.key("Tab");
    assert_eq!(p.focus(), "file");
    p.key("Enter");
    p.until("question");
    // The keyboard stays in the question, round and round.
    p.key("Tab");
    assert_eq!(p.focus(), "yes");
    p.key("Tab");
    assert_eq!(p.focus(), "no");
    p.key("Tab");
    p.key("Enter");
    assert_eq!(p.text(".e h2"), "Keys 1");
    p.key("Tab");
    p.key("Tab");
    assert_eq!(p.focus(), "switch");
    p.key(" ");
    assert_eq!((held::all()[0].on, p.focus()), (false, "switch".to_string()));
    p.key("Tab");
    p.key("Enter");
    p.key("Tab");
    p.key("Enter");
    assert!(held::all().is_empty(), "{}", p.text("#said"));
    assert_eq!(p.focus(), "file", "the keyboard is somewhere still");
}

#[test]
fn packages_are_dropped_on_the_page_and_folders_are_taken() {
    let mut p = fresh();
    file("folder/manifest.json", manifest("Folded", "2", "fold@x.example").as_bytes());
    let script = file("folder/a.js", b"document.title = 'touched'");
    let crx = [&b"Cr24\x03\0\0\0\x04\0\0\0abcd"[..], &package("Packed", "3", "pack@x.example")].concat();
    let both = vec![script.parent().unwrap().to_path_buf(), file("p.crx", &crx)];
    assert!(p.page.drop_files(&mut p.net, &mut p.fonts, (300.0, 600.0), both));
    for name in ["Folded", "Packed"] {
        p.until("question");
        assert!(p.text(".box h2").contains(name), "each has its turn: {}", p.text(".box h2"));
        p.click(".box [data-do=yes]");
    }
    assert_eq!(p.text(".e h2"), "Folded 2|Packed 3");
    assert!(crate::places::test_dir().join("extensions/fold@x.example/a.js").is_file() && touched());
    // An update says whose place it takes, and keeps what that stored. (A thread has one page: the first one is gone.)
    let mut p = Open::at(ADDRESS);
    held::store("pack@x.example", "{\"local\":{}}");
    p.choose(&file("new.zip", &package("Packed", "4", "PACK@x.example")), "#file");
    p.until("question");
    assert!(p.text(".warn").contains("the place of Packed 3"), "{}", p.text(".box"));
    p.click(".box [data-do=yes]");
    assert_eq!(p.text(".e h2"), "Folded 2|Packed 4");
    assert!(crate::places::test_dir().join("extension-data/pack@x.example.json").exists());
}

#[test]
fn what_cannot_be_used_is_said_plainly() {
    let mut p = fresh();
    let long = vec![b'x'; 3000];
    let mut cut = package("Cut", "1", "cut@x.example");
    cut.truncate(cut.len() / 2);
    for (name, bytes, says) in [
        ("noise.zip", &long[..], "damaged"),
        ("cut.xpi", &cut[..], "damaged"),
        ("short.crx", b"Cr24\x03\0\0\0\xff\xff\0\0", "damaged"),
        ("readme.zip", &zip_of(&[("readme.txt", "x")]), "no manifest.json"),
        ("old.zip", &zip_of(&[("manifest.json", r#"{"manifest_version": 1, "name": "Old"}"#)]), "another version"),
        ("climb.zip", &zip_of(&[("manifest.json", r#"{"manifest_version": 3, "name": "Climb"}"#), ("../../cookies.json", "x")]), "outside its own folder"),
    ] {
        p.ask("$('said').textContent=''");
        p.choose(&file(name, bytes), "#file");
        p.until("$('said').textContent");
        let said = p.text("#said.bad");
        assert!(said.contains(name) && said.contains(says), "{name}: {said}");
    }
    let empty = crate::places::test_dir().join("from/empty");
    std::fs::create_dir_all(&empty).unwrap();
    p.ask("$('said').textContent=''");
    p.choose(&empty, "#folder");
    p.until("$('said').textContent");
    assert!(p.text("#said.bad").contains("no manifest.json"));
    assert!(held::all().is_empty() && !crate::places::test_dir().join("extensions").exists());
    // An archive that says it is larger than it may be is not unpacked.
    let mut huge = package("Huge", "1", "huge@x.example");
    let at = huge.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    huge[at + 24..at + 28].copy_from_slice(&0x7fff_ffffu32.to_le_bytes());
    assert!(Package::read(&file("huge.zip", &huge)).is_err_and(|e| e.contains("too large")));
}

#[test]
fn an_id_is_never_a_place_outside_the_folder() {
    crate::places::reset();
    for id in ["..", ".", "...", "../../x", "nul", "COM1.x@y", "x.", ""] {
        let e = Package::read(&file("i.zip", &package("Id", "1", id))).unwrap().ext;
        assert!(!e.id.is_empty() && !e.id.contains(['/', '\\']) && !e.id.starts_with('.') && !e.id.ends_with('.') && !e.id.eq_ignore_ascii_case("nul") && !e.id.starts_with("COM1"), "{id}: {}", e.id);
        held::install(&crate::places::test_dir().join("from/i.zip")).unwrap();
        assert!(crate::places::test_dir().join("extensions").join(&e.id).is_file());
    }
    for id in ["../from", "..", "", "..\\from"] {
        assert!(held::remove(id).is_err());
    }
    assert_eq!(held::remove("C:from"), Ok(false));
    assert!(crate::places::test_dir().join("from/i.zip").exists());
}

#[test]
fn what_another_window_or_a_command_did_is_seen() {
    crate::places::reset();
    // A profile from before there was a file of marks: what is in the folder is on.
    let dir = crate::places::test_dir().join("extensions");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("old@x.example"), package("Old", "1", "old@x.example")).unwrap();
    std::fs::write(dir.join("bad@x.example"), b"no package").unwrap();
    held::load_installed();
    assert!(touched());
    let mut p = Open::at(ADDRESS);
    assert!(p.text(".e").contains("was not written down") && p.text(".e").contains("could not be loaded"), "{}", p.text(".e"));
    // As `--remove-extension` would in a process of its own: the file changes, and nothing tells this one.
    std::fs::remove_file(dir.join("old@x.example")).unwrap();
    std::fs::write(crate::places::test_dir().join("extensions.json"), r#"{"changes": 7, "extensions": {}}"#).unwrap();
    assert!(!touched());
    // What could not be loaded can be removed all the same.
    let mut p = Open::at(ADDRESS);
    assert_eq!(p.ask("document.querySelectorAll('.e').length"), "1");
    p.click(".e [data-do=remove]");
    p.click(".box [data-do=yes]");
    assert!(!dir.join("bad@x.example").exists() && p.text(".e").is_empty());
}

#[test]
fn no_other_page_has_any_of_it() {
    fresh();
    held::install(&file("g.zip", &package("Guarded", "1", "guard@x.example"))).unwrap();
    let safe = || held::all().len() == 1 && held::all()[0].on;
    let asks = ["{\"ask\":\"list\"}", "{\"ask\":\"switch\",\"id\":\"guard@x.example\",\"on\":false}", "{\"ask\":\"remove\",\"id\":\"guard@x.example\"}", "{\"ask\":\"path\",\"path\":\"x\"}", "{\"ask\":\"choose\"}"];
    // A web page has nothing to ask with, whatever it does to its address, and a press of the user's on it changes nothing.
    for address in ["https://evil.example/", "http://127.0.0.1/", "data:text/html,x", "chrome-extension://guard@x.example/a.html"] {
        let mut w = Open::with(address, "<!DOCTYPE html><button onclick=\"try{history.pushState(0,'','about:extensions')}catch(e){};window.got=typeof __swish\">x</button>");
        w.click("button");
        assert_eq!(w.ask("window.got"), "undefined", "{address}");
        assert_ne!(w.ask("location.href"), ADDRESS);
        // Nor would it be answered if it had.
        for a in asks {
            assert_eq!(ask(&Url::parse(address).unwrap(), a), "{}");
            assert_eq!(ask(&Url::parse(ADDRESS).unwrap(), a), "{}", "the thread's page was not built as this one");
        }
    }
    // The browser's other pages can ask, but not for this.
    for address in ["about:blank", "about:history", "about:bookmarks", "about:nothing", "about:extensions?x", "about:extensions#x"] {
        let mut w = Open::with(address, "<!DOCTYPE html><button onclick=\"try{history.pushState(0,'','about:extensions')}catch(e){}\">x</button>");
        w.click("button");
        for a in asks {
            let got = w.ask(&format!("__swish({a:?})"));
            assert!(!got.contains("Guarded"), "{address}: {got}");
            assert_eq!(ask(&Url::parse(ADDRESS).unwrap(), a), "{}", "{address}");
        }
    }
    assert!(safe());
    // What the page holds before its script runs tells nothing, and fetching it gives not even that.
    assert!(!page().contains("Guarded"));
    let mut net = Net { page: Some(Url::parse("https://evil.example/").unwrap()), ..Net::default() };
    assert!(net.request(&Url::parse(ADDRESS).unwrap(), "GET", &[], None).is_ok_and(|r| r.bytes.is_empty()));
    // On the page itself a script gets nothing done that the user did not press for.
    let mut p = Open::at(ADDRESS);
    crate::apart::spend();
    for a in &asks[1..] {
        assert_eq!(p.ask(&format!("__swish({a:?})")), "{}");
    }
    assert!(safe() && p.ask(&format!("__swish({:?})", asks[0])).contains("Guarded"));
}

#[test]
fn in_a_frame_it_answers_nothing() {
    crate::places::reset();
    // A thread of its own, as a frame of another origin has: what is set here stays set.
    std::thread::spawn(|| {
        held::install(&file("g.zip", &package("Guarded", "1", "guard@x.example"))).unwrap();
        crate::apart::set_above(vec![Url::parse("https://evil.example/").unwrap()], crate::apart::Away::Usual);
        let mut p = Open::at(ADDRESS);
        assert_eq!((p.ask("typeof __swish"), p.text(".e")), ("undefined".to_string(), String::new()));
        assert_eq!(ask(&Url::parse(ADDRESS).unwrap(), "{\"ask\":\"list\"}"), "{}");
    })
    .join()
    .unwrap();
}

#[test]
fn links_of_the_web_do_not_lead_here() {
    let u = |s: &str| Url::parse(s).unwrap();
    for from in ["https://evil.example/", "data:text/html,x", "file:///c:/x.html", "chrome-extension://a/b.html"] {
        for to in ["about:extensions", "about:extensions?x", "ABOUT:extensions#x"] {
            assert!(kept_from(Some(&u(from)), &u(to)), "{from} {to}");
        }
        assert!(!kept_from(Some(&u(from)), &u("about:blank")));
    }
    assert!(kept_from(None, &u(ADDRESS)));
    assert!(!kept_from(Some(&u("about:help")), &u(ADDRESS)), "the browser's own pages link to it");
}

#[test]
fn what_a_package_says_of_itself_stays_text() {
    let mut p = fresh();
    let evil = "<img src=x onerror=boom()>\\\"'><script>boom()</script>";
    let m = format!(r#"{{"manifest_version": 3, "name": "{evil}", "version": "{evil}", "description": "{evil}", "permissions": ["{evil}"],
        "content_scripts": [{{"matches": ["about:extensions", "about://*/*", "*://*/*", "https://{evil}/*", "<all_urls>"], "js": ["a.js"]}}]}}"#);
    let zip = zip_of(&[("manifest.json", &m), ("a.js", "document.title = 'touched'")]);
    p.choose(&file("evil.zip", &zip), "#file");
    p.until("question");
    assert_eq!(p.ask("$('over').querySelectorAll('img,script').length"), "0");
    p.click(".box [data-do=yes]");
    assert!(p.text(".e h2").starts_with("<img src=x onerror=boom()>"));
    assert_eq!(p.ask("$('list').querySelectorAll('img,script').length"), "0");
    // Whatever its patterns say, it has nothing to do with this page, and markup of its would not run here.
    let mut p = Open::at(ADDRESS);
    assert_eq!(p.ask("document.title"), "Extensions");
    p.ask("$('said').innerHTML='<img src=\"data:,x\" onerror=\"document.title=1\"><button onclick=\"document.title=2\">x</button>',0");
    p.click("#said button");
    assert_eq!(p.ask("document.title"), "Extensions", "the page's policy lets no script run but its own");
}
