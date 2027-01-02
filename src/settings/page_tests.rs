use super::*;
use crate::font::Fonts;
use crate::net::Net;
use crate::page::Page;
use crate::settings::{self, get, on, set};

const W: f32 = 1000.0;
const H: f32 = 4000.0;

/// A page that is open, and the hands of its user.
struct Open {
    page: Page,
    net: Net,
    fonts: Fonts,
    wide: f32,
}

impl Open {
    fn at(address: &str) -> Open {
        let (mut net, mut fonts) = (Net::default(), Fonts::new());
        let page = Page::load_live(&Url::parse(address).unwrap(), &mut net, &mut fonts, W, H);
        Open { page, net, fonts, wide: W }
    }

    fn with(address: &str, html: &str) -> Open {
        let (mut net, mut fonts) = (Net::default(), Fonts::new());
        let page = Page::build(&Url::parse(address).unwrap(), html, &mut net, &mut fonts, W, H, true);
        Open { page, net, fonts, wide: W }
    }

    fn ask(&mut self, code: &str) -> String {
        self.page.ask(code, &mut self.net, &mut self.fonts)
    }

    fn click(&mut self, selector: &str) {
        self.page.layout(&mut self.net, &mut self.fonts, self.wide, H);
        let at = self.ask(&format!("(function(){{var r=document.querySelector({selector:?}).getBoundingClientRect();return (r.left+r.width/2)+','+(r.top+r.height/2)}})()"));
        let (x, y) = at.split_once(',').unwrap_or_else(|| panic!("nothing is shown for {selector}: {at}"));
        let (x, y): (f32, f32) = (x.parse().unwrap(), y.parse().unwrap());
        self.page.pointer_down(&mut self.net, &mut self.fonts, x, y, 1);
        self.page.pointer_up(&mut self.net, &mut self.fonts, x, y, 1);
    }

    fn key(&mut self, name: &str) {
        let text = if name.chars().count() == 1 { name } else { "" };
        self.page.key(&mut self.net, &mut self.fonts, name, text, 0, true);
        self.page.key(&mut self.net, &mut self.fonts, name, text, 0, false);
    }

    fn write(&mut self, text: &str) {
        text.chars().for_each(|c| self.key(&c.to_string()));
    }

    fn text(&mut self, selector: &str) -> String {
        self.ask(&format!("document.querySelector({selector:?}).textContent"))
    }

    fn focus(&mut self) -> String {
        self.ask("document.activeElement.id||document.activeElement.tagName")
    }

    /// The settings that show.
    fn seen(&mut self) -> String {
        self.ask("Array.from(document.querySelectorAll('.s:not(.hide)')).map(function(s){return s.dataset.id||s.querySelector('b').textContent}).join(' ')")
    }
}

fn fresh() -> Open {
    crate::places::reset();
    Open::at(ADDRESS)
}

#[test]
fn a_switch_and_a_choice_are_changed_at_once() {
    let mut p = fresh();
    assert_eq!(p.ask("document.title"), "Settings");
    assert!(!p.seen().contains("start-page") && p.seen().contains("trackers"), "{}", p.seen());
    p.click("#c-trackers");
    assert!(!on("trackers") && p.text("#said").starts_with("Block trackers: off."), "{}", p.text("#said"));
    assert_eq!(p.ask("$('c-trackers').getAttribute('aria-checked')"), "false");
    p.click("#c-trackers");
    assert!(on("trackers"));
    // A choice that has more to it shows that.
    p.click("#q");
    p.ask("$('c-start').value='page';$('c-start').dispatchEvent(new Event('change',{bubbles:true}))");
    assert_eq!(get("start"), "page");
    assert!(p.seen().contains("start-page") && p.text("#said").contains("A page of your choice"));
    // What another window does is seen when the page is looked at again.
    set("trackers", "off").unwrap();
    p.ask("window.dispatchEvent(new Event('focus')),0");
    assert_eq!(p.ask("$('c-trackers').getAttribute('aria-checked')"), "false");
}

#[test]
fn what_is_typed_is_taken_or_turned_down() {
    let mut p = fresh();
    p.click("#c-proxy");
    p.write("socks5://a:1");
    p.key("Enter");
    assert!(get("proxy").is_empty() && p.text("#w-proxy").contains("HTTP proxy"), "{}", p.text("#w-proxy"));
    assert_eq!((p.focus(), p.ask("$('c-proxy').value"), p.ask("$('c-proxy').getAttribute('aria-invalid')")), ("c-proxy".into(), "socks5://a:1".into(), "true".into()));
    p.ask("$('c-proxy').value='',0");
    p.write("a.example:1");
    p.click("#k-proxy");
    assert_eq!((get("proxy"), p.ask("$('c-proxy').value"), p.text("#w-proxy")), ("http://a.example:1".into(), "http://a.example:1".into(), String::new()));
}

#[test]
fn a_setting_is_found_by_its_words() {
    let mut p = fresh();
    p.click("#q");
    p.write("dark theme");
    assert_eq!(p.seen(), "colours");
    p.key("Escape");
    p.write("homepage");
    assert_eq!(p.seen(), "start");
    p.key("Escape");
    p.write("xyzzy");
    assert!(p.seen().is_empty() && p.ask("$('none').classList.contains('hide')") == "false");
}

#[test]
fn the_keyboard_does_all_of_it() {
    let mut p = fresh();
    p.key("Tab");
    assert_eq!(p.focus(), "q");
    p.key("Tab");
    assert_eq!(p.focus(), "c-start");
    p.key("Tab");
    assert_eq!(p.focus(), "c-bar");
    p.key(" ");
    assert!(on("bar") && p.focus() == "c-bar");
    // Setting all back asks first, and the keyboard stays in the question.
    p.ask("$('reset').focus(),0");
    p.key("Enter");
    assert_eq!(p.focus(), "no");
    p.key("Tab");
    assert_eq!(p.focus(), "yes");
    p.key("Escape");
    assert!(on("bar") && p.focus() == "reset");
    p.key("Enter");
    p.key("Enter");
    assert!(on("bar"));
    p.key("Enter");
    p.key("Tab");
    p.key("Enter");
    assert!(!on("bar") && p.text("#said").contains("as it was"), "{}", p.text("#said"));
}

#[test]
fn no_other_page_has_any_of_it() {
    fresh();
    set("start-page", "https://guarded.example/").unwrap();
    let safe = || on("trackers") && get("start-page").contains("guarded");
    let asks = [r#"{"ask":"list"}"#, r#"{"ask":"set","id":"trackers","value":"off"}"#, r#"{"ask":"reset"}"#];
    // A web page has nothing to ask with, whatever it does to its address, and a press of the user's on it changes nothing.
    for address in ["https://evil.example/", "http://127.0.0.1/", "data:text/html,x", "blob:https://evil.example/1", "chrome-extension://guard@x.example/a.html"] {
        let mut w = Open::with(address, "<!DOCTYPE html><button onclick=\"try{history.pushState(0,'','about:settings')}catch(e){};window.got=typeof __swish\">x</button>");
        w.click("button");
        assert_eq!(w.ask("window.got"), "undefined", "{address}");
        assert_ne!(w.ask("location.href"), ADDRESS);
        for a in asks {
            assert_eq!(ask(&Url::parse(address).unwrap(), a), "{}");
            assert_eq!(ask(&Url::parse(ADDRESS).unwrap(), a), "{}", "the thread's page was not built as this one");
        }
    }
    // The browser's other pages can ask, but not for this.
    for address in ["about:blank", "about:history", "about:extensions", "about:nothing", "about:settings?x", "about:settings#x"] {
        let mut w = Open::with(address, "<!DOCTYPE html><button onclick=\"try{history.pushState(0,'','about:settings')}catch(e){}\">x</button>");
        w.click("button");
        for a in asks {
            let got = w.ask(&format!("__swish({a:?})"));
            assert!(!got.contains("guarded"), "{address}: {got}");
            assert_eq!(ask(&Url::parse(ADDRESS).unwrap(), a), "{}", "{address}");
        }
    }
    assert!(safe());
    // What the page holds before its script runs tells nothing, and fetching it gives not even that.
    assert!(!page().contains("guarded"));
    let mut net = Net { page: Some(Url::parse("https://evil.example/").unwrap()), ..Net::default() };
    assert!(net.request(&Url::parse(ADDRESS).unwrap(), "GET", &[], None).is_ok_and(|r| r.bytes.is_empty()));
    // On the page itself a script gets nothing done that the user did not press for.
    let mut p = Open::at(ADDRESS);
    crate::apart::spend();
    for a in &asks[1..] {
        assert_eq!(p.ask(&format!("__swish({a:?})")), "{}");
    }
    assert!(safe() && p.ask(&format!("__swish({:?})", asks[0])).contains("guarded"));
    // And what makes no sense is not answered.
    crate::apart::acted();
    for a in ["", "7", r#"{"ask":"more"}"#, r#"{"ask":"set","id":"nothing","value":"on"}"#] {
        assert_eq!(ask(&Url::parse(ADDRESS).unwrap(), a), "{}");
    }
}

#[test]
fn in_a_frame_it_answers_nothing() {
    // A thread of its own, as a frame of another origin has: what is set here stays set.
    std::thread::spawn(|| {
        crate::places::reset();
        crate::apart::set_above(vec![Url::parse("https://evil.example/").unwrap()]);
        let mut p = Open::at(ADDRESS);
        assert_eq!((p.ask("typeof __swish"), p.ask("$('list').children.length")), ("undefined".to_string(), "0".to_string()));
        crate::apart::acted();
        assert_eq!(ask(&Url::parse(ADDRESS).unwrap(), r#"{"ask":"reset"}"#), "{}");
        assert!(!settings::scripts(&Url::parse("about:blank").unwrap()) || on("scripts"));
    })
    .join()
    .unwrap();
}

#[test]
fn a_page_that_holds_it_in_a_frame_gets_nothing_out_of_it() {
    fresh();
    set("start-page", "https://guarded.example/").unwrap();
    let mut w = Open::with("https://evil.example/", "<!DOCTYPE html><iframe src='about:settings'></iframe>");
    w.page.layout(&mut w.net, &mut w.fonts, W, H);
    let inside = w.ask("(function(){try{var f=document.querySelector('iframe');return f.contentDocument?f.contentDocument.documentElement.outerHTML+typeof f.contentWindow.__swish:'none'}catch(e){return 'none'}})()");
    assert!(!inside.contains("guarded") && !inside.contains("Settings"), "{inside}");
}

#[test]
fn links_of_the_web_do_not_lead_here() {
    let u = |s: &str| Url::parse(s).unwrap();
    use crate::ext::page::kept_from;
    for from in ["https://evil.example/", "data:text/html,x", "blob:https://evil.example/1", "file:///c:/x.html", "chrome-extension://a/b.html", "about:blank", "about:srcdoc"] {
        for to in [ADDRESS, "about:settings?x", "ABOUT:settings#x"] {
            assert!(kept_from(Some(&u(from)), &u(to)), "{from} {to}");
        }
    }
    assert!(kept_from(None, &u(ADDRESS)) && !kept_from(Some(&u("about:help")), &u(ADDRESS)));
}

#[test]
fn words_that_were_set_stay_words() {
    fresh();
    let evil = "https://a.example/?q=%s&\"'><img src=x onerror=document.title=1>";
    set("search", "own").unwrap();
    set("search-address", evil).unwrap();
    let mut p = Open::at(ADDRESS);
    assert_eq!((p.ask("$('c-search-address').value"), p.ask("document.querySelectorAll('img').length"), p.ask("document.title")), (evil.into(), "0".into(), "Settings".into()));
    // Markup would not run here if it came in.
    p.ask("$('said').innerHTML='<button onclick=\"document.title=2\">x</button>',0");
    p.click("#said button");
    assert_eq!(p.ask("document.title"), "Settings");
    assert_eq!(veiled("http://me:secret@a.example:1/"), "http://me:***@a.example:1/");
    assert_eq!(veiled("C:/a.pem"), "C:/a.pem");
}

#[test]
fn a_private_window_says_what_it_does_not_keep() {
    crate::places::reset();
    crate::places::set_private(true);
    let mut p = Open::at(ADDRESS);
    assert_eq!(p.ask("$('private').classList.contains('hide')"), "false");
    crate::places::set_private(false);
}

#[test]
fn it_is_dark_if_pages_are_and_fits_where_there_is_little_room() {
    let mut p = fresh();
    let back = "getComputedStyle(document.body).backgroundColor+matchMedia('(prefers-color-scheme: dark)').matches";
    p.page.layout(&mut p.net, &mut p.fonts, W, H);
    assert_eq!(p.ask(back), "rgb(248, 247, 243)false");
    p.ask("window.heard=0;window.mq=matchMedia('(prefers-color-scheme: dark)');mq.addEventListener('change',function(){heard++}),0");
    set("colours", "dark").unwrap();
    p.page.relight(&mut p.net);
    p.page.pump(&mut p.net, &mut p.fonts, 0.0, W, H);
    p.page.layout(&mut p.net, &mut p.fonts, W, H);
    assert_eq!((p.ask(back), p.ask("heard")), ("rgb(22, 24, 31)true".into(), "1".into()));
    // A window of 900 at five times the size.
    p.wide = 180.0;
    p.page.layout(&mut p.net, &mut p.fonts, p.wide, H);
    p.page.pump(&mut p.net, &mut p.fonts, 0.0, p.wide, H);
    assert_eq!(p.ask("Array.from(document.querySelectorAll('button,select,input,.b')).filter(function(e){return e.getBoundingClientRect().right>180}).map(function(e){return e.id||e.textContent}).join()"), "");
}
