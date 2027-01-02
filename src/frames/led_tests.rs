//! Which cookies a site is sent of its own when a page is gone to: that depends on who led there (`Net::sender`).
//! What is asserted here is what Chrome 159 does with pages like these, two sites being 127.0.0.1 and localhost.

use crate::apart::tests::{html, serve};
use crate::tabhost::{Cmd, Note, Remote};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use url::Url;

/// A window that does what a page asks of it, and what the servers have heard.
struct Window {
    tabs: Vec<(Remote, u64)>,
    heard: Arc<Mutex<Vec<String>>>,
    /// One site and the other.
    a: Url,
    b: Url,
}

fn tab() -> (Remote, u64) {
    let tab = crate::tabhost::spawn(|| {});
    tab.send(Cmd::View { scroll: 0.0, vw: 800.0, vh: 600.0, scale: 1.0 });
    (tab, 0)
}

/// What an address says in its query, with no escapes.
fn unescaped(query: &str) -> String {
    let given = format!("q={}", query.replace('&', "%26").replace('+', "%2B"));
    url::form_urlencoded::parse(given.as_bytes()).next().map_or(String::new(), |q| q.1.into_owned())
}

impl Window {
    fn new() -> Window {
        let heard: Arc<Mutex<Vec<String>>> = Arc::default();
        let log = heard.clone();
        let a = serve(move |head, path| {
            let line = |name: &str| head.lines().find_map(|l| l.split_once(": ").filter(|h| h.0.eq_ignore_ascii_case(name))).map_or("", |h| h.1);
            let (what, with) = path.split_once('?').unwrap_or((path, ""));
            let mut names: Vec<&str> = line("cookie").split("; ").filter_map(|c| c.split('=').next()).filter(|c| ["lax", "strict", "late"].contains(c)).collect();
            names.sort();
            log.lock().unwrap().push(format!("{} {what} {}", head.split(' ').next().unwrap(), names.join(" ")).trim().to_string());
            let port = line("host").rsplit(':').next().unwrap();
            let (a, b) = (format!("http://127.0.0.1:{port}/led"), format!("http://localhost:{port}/led"));
            let script = |s: &str| html("Cache-Control: no-store\r\n", &format!("<!DOCTYPE html><body><script>{}</script>", s.replace("$A", &a).replace("$B", &b)));
            match what {
                "/led/set" => html("Set-Cookie: strict=1; SameSite=Strict\r\nSet-Cookie: lax=1; SameSite=Lax\r\n", "x"),
                "/led/unset" => html("Set-Cookie: late=; Max-Age=0\r\n", "x"),
                "/led/late" => html("Set-Cookie: late=1; SameSite=Strict\r\nCache-Control: no-store\r\n", "x"),
                "/led/on" => format!("HTTP/1.1 302 Found\r\nLocation: {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", with.replace("$A", &a).replace("$B", &b)),
                "/led/do" => script(&unescaped(with)),
                _ => script(""),
            }
        });
        let b = Url::parse(&a.as_str().replace("127.0.0.1", "localhost")).unwrap();
        let mut w = Window { tabs: vec![tab()], heard, a, b };
        w.types("$A/set");
        w.until("/led/set");
        w.kept("strict", true);
        w
    }

    /// Wait until a cookie is there, or is gone. That its page was asked for is not enough: whoever goes
    /// on before the answer is there stops it.
    fn kept(&self, name: &str, there: bool) {
        let start = Instant::now();
        while crate::cookies::for_script(&self.a.join("/led/").unwrap()).split("; ").any(|c| c.split('=').next() == Some(name)) != there {
            assert!(start.elapsed() < Duration::from_secs(180), "the cookie {name} did not change");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn load(&mut self, i: usize, url: Url, push: bool) {
        let (tab, id) = &mut self.tabs[i];
        *id += 1;
        tab.send(Cmd::Load { id: *id, url, push, start_page: None, live: true });
    }

    /// The user goes to an address.
    fn types(&mut self, at: &str) {
        let url = self.at(at);
        self.heard.lock().unwrap().clear();
        self.load(0, url, true);
    }

    fn at(&self, at: &str) -> Url {
        Url::parse(&at.replace("$A/", self.a.join("/led/").unwrap().as_str()).replace("$B/", self.b.join("/led/").unwrap().as_str())).unwrap()
    }

    /// A page of one site or the other runs a script.
    fn runs(&mut self, on: &str, script: &str) {
        let url = format!("{on}/do?{}", url::form_urlencoded::byte_serialize(script.as_bytes()).collect::<String>().replace('+', "%20"));
        self.types(&url);
    }

    /// What was asked for at that path with which cookies, once it has been.
    fn until(&mut self, path: &str) -> String {
        let start = Instant::now();
        loop {
            for i in 0..self.tabs.len() {
                for note in self.tabs[i].0.rx.try_iter().collect::<Vec<_>>() {
                    match note {
                        Note::Navigate(url) => self.load(i, url, true),
                        Note::OpenTab(url) => {
                            self.tabs.push(tab());
                            self.load(self.tabs.len() - 1, url, true);
                        }
                        _ => {}
                    }
                }
            }
            if let Some(found) = self.heard.lock().unwrap().iter().find(|h| h.split(' ').nth(1) == Some(path)) {
                return found.clone();
            }
            assert!(start.elapsed() < Duration::from_secs(180), "{path} was not asked for, but {:?}", self.heard.lock().unwrap());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn script(&mut self, on: &str, script: &str) -> String {
        self.runs(on, script);
        self.until("/led/x")
    }
}

const CLICK: &str = "const a=document.createElement('a');a.href='$A/x';document.body.append(a);a.click()";

#[test]
fn a_page_come_to_from_another_site_gets_no_strict_cookies() {
    let _alone = crate::cookies::alone();
    let mut w = Window::new();
    w.types("$A/x");
    assert_eq!(w.until("/led/x"), "GET /led/x lax strict", "an address typed");
    assert_eq!(w.script("$A", CLICK), "GET /led/x lax strict", "a link of the site itself");
    assert_eq!(w.script("$B", CLICK), "GET /led/x lax", "a link of another");
    // The user reloads it: it still was the other site that led there. That of the site itself does not.
    let at = w.at("$A/x");
    for (again, push, want) in [(true, false, "GET /led/x lax"), (false, false, "GET /led/x lax"), (false, true, "GET /led/x lax strict"), (true, false, "GET /led/x lax strict")] {
        w.heard.lock().unwrap().clear();
        if again {
            w.tabs[0].0.send(Cmd::Again);
        }
        w.load(0, at.clone(), push);
        assert_eq!(w.until("/led/x"), want, "{again} {push}");
    }
    assert_eq!(w.script("$B", "location='$A/x'"), "GET /led/x lax");
}

#[test]
fn forms_and_redirects_of_other_sites_have_their_own_rules() {
    let _alone = crate::cookies::alone();
    let mut w = Window::new();
    let form = |how: &str, to: &str| format!("const f=document.createElement('form');f.method='{how}';f.action='{to}';document.body.append(f);f.submit()");
    assert_eq!(w.script("$B", &form("get", "$A/x")), "GET /led/x lax");
    assert_eq!(w.script("$B", &form("post", "$A/x")), "POST /led/x");
    assert_eq!(w.script("$A", &form("post", "$A/x")), "POST /led/x lax strict");
    // What the page come to so sets is its own, whoever led there.
    w.runs("$B", &form("post", "$A/late"));
    assert_eq!(w.until("/led/late"), "POST /led/late");
    w.kept("late", true);
    w.types("$A/x");
    assert_eq!(w.until("/led/x"), "GET /led/x late lax strict");
    w.types("$A/unset");
    w.until("/led/unset");
    w.kept("late", false);
    // Who began counts, and not by way of whom it went.
    w.types("$B/on?$A/x");
    assert_eq!(w.until("/led/x"), "GET /led/x lax strict");
    assert_eq!(w.script("$A", "location='$B/on?$A/x'"), "GET /led/x lax strict");
    w.runs("$B", "location='$A/on?$A/x'");
    assert_eq!((w.until("/led/on"), w.until("/led/x")), ("GET /led/on lax".to_string(), "GET /led/x lax".to_string()));
}

#[test]
fn frames_get_the_cookies_that_all_around_them_and_who_led_there_allow() {
    let _alone = crate::cookies::alone();
    let mut w = Window::new();
    let frame = |src: &str| format!("const f=document.createElement('iframe');f.src=`{src}`;document.body.append(f)");
    let doing = |on: &str, script: &str| format!("{on}/do?${{encodeURIComponent({})}}", serde_json::to_string(script).unwrap());
    assert_eq!(w.script("$A", &frame("$A/x")), "GET /led/x lax strict");
    assert_eq!(w.script("$B", &frame("$A/x")), "GET /led/x");
    assert_eq!(w.script("$A", &frame(&doing("$B", &frame("$A/x")))), "GET /led/x", "one of the site in one of another in one of the site");
    assert_eq!(w.script("$A", &frame("$B/on?$A/x")), "GET /led/x lax strict");
    // One of another site goes to the site of the page around it by itself, and sends that page somewhere.
    assert_eq!(w.script("$A", &frame(&doing("$B", "location='$A/x'"))), "GET /led/x");
    assert_eq!(w.script("$A", &frame(&doing("$A", "location='$A/x'"))), "GET /led/x lax strict");
    // So does one that is of no site.
    let boxed = "const f=document.createElement('iframe');f.sandbox='allow-scripts allow-top-navigation';f.srcdoc=`<script>$S</`+`script>`;document.body.append(f)";
    assert_eq!(w.script("$A", &boxed.replace("$S", "location='$A/x'")), "GET /led/x");
    assert_eq!(w.script("$A", &boxed.replace("$S", "top.location='$A/x'")), "GET /led/x lax");
    assert_eq!(w.script("$A", "const f=document.createElement('iframe');f.sandbox='allow-scripts';f.src='$A/x';document.body.append(f)"), "GET /led/x lax strict");
}

#[test]
fn a_tab_opened_from_another_site_knows_who_led_there() {
    let _alone = crate::cookies::alone();
    let mut w = Window::new();
    // (Each has an address of its own: it may be asked for more than once before the first is heard of.)
    for (on, path, want) in [("$B", "/led/x", "GET /led/x lax"), ("$A", "/led/y", "GET /led/y lax strict")] {
        w.types(&format!("{on}/do?document.body.innerHTML='<a%20style=%22display:block;height:300px%22%20href={path}>x</a>'").replace("href=/led", "href=$A"));
        let to = w.a.join(path).unwrap();
        // With the middle button, as soon as the link is there.
        let start = Instant::now();
        while w.tabs.len() == 1 && start.elapsed() < Duration::from_secs(180) {
            w.tabs[0].0.send(Cmd::OpenAside(50.0, 50.0));
            std::thread::sleep(Duration::from_millis(100));
            if w.tabs[0].0.rx.try_iter().any(|n| matches!(n, Note::OpenTab(url) if url == to)) {
                w.tabs.push(tab());
                w.load(1, to.clone(), true);
            }
        }
        assert_eq!(w.until(path), want);
        w.tabs = vec![tab()];
    }
}
