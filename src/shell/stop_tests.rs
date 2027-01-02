// Tests of stopping what a tab is loading, against servers that take their time or never answer.
// They are part of `shell::tests` (see the end of shell.rs).

use std::io::{Read as _, Write as _};
use std::sync::{Arc, Mutex};

/// A server whose addresses say how it answers: `/never…` says nothing, `/half…` gives the
/// beginning of a page and no more, `/file…` a file to keep in two halves, `/ws` is a WebSocket;
/// the others are pages it was given, and an empty answer if it was given none, `/late…` after a while.
struct Slow {
    at: Url,
    seen: Arc<Mutex<Seen>>,
}

#[derive(Default)]
struct Seen {
    asked: Vec<String>,
    /// Those that were answered in part or not at all, until the browser has let go of them.
    held: Vec<String>,
    /// The second half of everything may go.
    go: bool,
    /// `/half` is whole from now on.
    whole: bool,
}

const HEARD: &str = "<!DOCTYPE html><script>const log = [], say = t => { log.push(t); document.title = log.join(' ') }, on = (x, name, ...all) => all.forEach(t => x.addEventListener(t, () => say(name + '.' + t)));\
    on(window, 'window', 'load', 'pageshow'); on(document, 'document', 'DOMContentLoaded'); document.addEventListener('readystatechange', () => say(document.readyState))</script>";

fn slow(pages: &[(&str, &str)]) -> Slow {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = Url::parse(&format!("http://127.0.0.1:{}/", listener.local_addr().unwrap().port())).unwrap();
    let pages: Arc<Vec<(String, String)>> = Arc::new(pages.iter().map(|(p, t)| (p.to_string(), t.to_string())).collect());
    let seen = Arc::new(Mutex::new(Seen::default()));
    let all = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (seen, pages) = (all.clone(), pages.clone());
            std::thread::spawn(move || serve_slowly(stream, &seen, &pages));
        }
    });
    Slow { at, seen }
}

fn serve_slowly(mut stream: std::net::TcpStream, seen: &Mutex<Seen>, pages: &[(String, String)]) {
    let (mut head, mut b) = (Vec::new(), [0u8; 1]);
    while !head.ends_with(b"\r\n\r\n") {
        match stream.read(&mut b) {
            Ok(1) => head.push(b[0]),
            _ => return,
        }
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    let path = head.split(' ').nth(1).unwrap_or("/").to_string();
    let whole = {
        let mut s = seen.lock().unwrap();
        s.asked.push(path.clone());
        s.whole
    };
    let give = |stream: &mut std::net::TcpStream, ty: &str, more: &str, body: &str| {
        let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: {ty}\r\nCache-Control: no-store\r\n{more}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    };
    let held = path.starts_with("/never") || path.starts_with("/ws") || path.starts_with("/half") && !whole;
    if path.starts_with("/file") {
        let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/zip\r\nContent-Disposition: attachment; filename={}.zip\r\nContent-Length: 10\r\nConnection: close\r\n\r\nfirst", &path[1..]);
        while !seen.lock().unwrap().go {
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = stream.write_all(b" last");
    } else if path.starts_with("/ws") {
        let key = head.lines().find_map(|l| l.to_ascii_lowercase().starts_with("sec-websocket-key").then(|| l.split(": ").nth(1).unwrap_or("").to_string())).unwrap_or_default();
        let digest = ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes());
        let _ = write!(stream, "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n", crate::socket::base64(digest.as_ref()));
    } else if path.starts_with("/half") {
        let first = "<!DOCTYPE html><title>Half</title><body style='margin:0;background:#0000ff'><button style='display:block;width:200px;height:40px' onclick=\"document.title='pressed'\">b</button><p id=first>first</p>";
        if whole {
            give(&mut stream, "text/html", "", &format!("{first}<title>Whole</title><script>document.title = 'whole'</script>"));
        } else {
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 100000\r\nConnection: close\r\n\r\n{first}");
        }
    } else if let Some((_, text)) = pages.iter().find(|p| p.0 == path) {
        give(&mut stream, "text/html", "", text);
    } else if !held {
        if path.starts_with("/late") {
            std::thread::sleep(Duration::from_millis(500));
        }
        give(&mut stream, "text/plain", "Access-Control-Allow-Origin: *\r\n", "");
    }
    if held {
        seen.lock().unwrap().held.push(path.clone());
        // Until the browser closes it.
        while matches!(stream.read(&mut b), Ok(1)) {}
        let mut s = seen.lock().unwrap();
        let i = s.held.iter().position(|p| *p == path).unwrap();
        s.held.remove(i);
    }
}

impl Slow {
    fn url(&self, path: &str) -> Url {
        self.at.join(path).unwrap()
    }

    /// Wait until so many requests are held, while the window goes on.
    fn holds(&self, app: &mut App, n: usize) {
        until(app, "the requests", |_| self.seen.lock().unwrap().held.len() == n);
    }

    fn held(&self) -> Vec<String> {
        let mut all = self.seen.lock().unwrap().held.clone();
        all.sort();
        all
    }

    fn times(&self, path: &str) -> usize {
        self.seen.lock().unwrap().asked.iter().filter(|p| *p == path).count()
    }
}

/// Wait until the tab on show is loading nothing.
fn rests(app: &mut App) {
    until(app, "the end of the load", |a| a.tabs[a.active].loading.is_none());
}

fn press_the_button(app: &mut App) {
    point(app, 98.0, 86.0);
    click(app, MouseButton::Left);
}

const HOME: &str = "<title>home</title><body style='margin:0'><button style='display:block;width:200px;height:40px' onclick=\"document.title='still here'\">b</button><div style='height:3000px'></div>";

#[test]
fn a_load_stopped_before_its_answer_leaves_the_page_that_was_there() {
    let s = slow(&[("/home", HOME), ("/other", "<title>other</title>")]);
    let mut app = window(s.url("home"));
    app.scroll_by(500.0);
    // Three ways to stop it: the key, the button, and the menu.
    for way in 0..3 {
        app.load(s.url("never"), true);
        s.holds(&mut app, 1);
        assert!(app.address.ends_with("/never") && app.tabs[0].busy());
        let begun = Instant::now();
        match way {
            0 => drop(key(&mut app, "Escape")),
            1 => press_the_button(&mut app),
            _ => {
                let view = menu::BAR.iter().position(|m| m.rows.contains(&Some(Act::Stop))).unwrap();
                app.open_menu(view, true);
                app.run(Act::Stop);
                app.close_menu();
            }
        }
        rests(&mut app);
        assert!(begun.elapsed() < Duration::from_secs(5), "at once: {:?}", begun.elapsed());
        assert_eq!((app.address.as_str(), title(&app)), (s.url("home").as_str(), "home"));
        assert_eq!((app.tabs[0].history.len(), app.tabs[0].hist_pos, app.tabs[0].scroll), (1, 0, 500.0));
        s.holds(&mut app, 0);
    }
    // It is as usable as it was.
    app.scroll_by(-500.0);
    over(&mut app, 50.0, 20.0);
    click(&mut app, MouseButton::Left);
    until(&mut app, "the page to act", |a| title(a) == "still here");
    // The button reloads again, and other addresses are gone to as ever.
    std::thread::sleep(Duration::from_millis(310));
    press_the_button(&mut app);
    arrive(&mut app);
    assert_eq!((title(&app), s.times("/home")), ("home", 2));
    app.load(s.url("other"), true);
    arrive(&mut app);
    assert_eq!((title(&app), app.tabs[0].history.len()), ("other", 2));
}

#[test]
fn stopping_on_the_way_back_leaves_the_tab_at_its_place() {
    let s = slow(&[("/home", HOME)]);
    let mut app = window(s.url("home"));
    app.tabs[0].history.insert(0, s.url("never"));
    app.tabs[0].hist_pos = 1;
    app.go(-1);
    s.holds(&mut app, 1);
    key(&mut app, "Escape");
    rests(&mut app);
    assert_eq!((app.tabs[0].hist_pos, app.address.as_str(), title(&app)), (1, s.url("home").as_str(), "home"));
}

#[test]
fn what_has_come_of_a_page_is_shown_and_works() {
    let s = slow(&[("/home", HOME)]);
    let mut app = window(s.url("home"));
    // What the server has sent may not be here yet: then the page before it stays, and this is stopped later.
    for wait in 1..20 {
        app.load(s.url("half"), true);
        s.holds(&mut app, 1);
        std::thread::sleep(Duration::from_millis(50 * wait));
        press_the_button(&mut app);
        rests(&mut app);
        // (Its title is told of a moment after its address.)
        let begun = Instant::now();
        while app.address.ends_with("/half") && title(&app) != "Half" && begun.elapsed() < Duration::from_secs(3) {
            app.read_notes();
            std::thread::sleep(Duration::from_millis(1));
        }
        if title(&app) == "Half" {
            break;
        }
        s.holds(&mut app, 0);
        app = window(s.url("home"));
    }
    assert_eq!((app.address.as_str(), title(&app), app.tabs[0].hist_pos), (s.url("half").as_str(), "Half", 1));
    let y = app.chrome() + 300.0;
    assert_eq!(seen(&mut app, 600.0, y), Color { r: 0, g: 0, b: 255, a: 255 });
    s.holds(&mut app, 0);
    over(&mut app, 50.0, 20.0);
    click(&mut app, MouseButton::Left);
    until(&mut app, "the page to act", |a| title(a) == "pressed");
    // Asked for again, it comes whole.
    s.seen.lock().unwrap().whole = true;
    key(&mut app, "F5");
    arrive(&mut app);
    assert_eq!((title(&app), app.tabs[0].history.len()), ("whole", 2));
}

#[test]
fn what_a_page_waits_for_is_let_go_and_it_hears_what_chrome_tells_it() {
    // The page in the frame is of another origin, and is not waited for before this one is shown.
    let other = slow(&[]);
    // (A page is first shown with the pictures asked for until then, so this one's is asked for later.)
    let page = format!("{HEARD}<style>@font-face {{ font-family: f; src: url(/never-font) }} p {{ font-family: f }}</style><p>text\
        <script>const i = new Image; on(i, 'img', 'load', 'error', 'abort'); setTimeout(() => i.src = '/never-img', 200);\
        fetch('/never-fetch').catch(e => say('fetch:' + e.name)); const x = new XMLHttpRequest; on(x, 'xhr', 'abort', 'error', 'loadend'); x.open('GET', '/never-xhr'); x.send();\
        const es = new EventSource('/never-es'); es.onerror = () => say('es:' + es.readyState);\
        const ws = new WebSocket('ws://' + location.host + '/ws'); on(ws, 'ws', 'error', 'close');</script>\
        <iframe id=f src={}></iframe><script>on(f, 'frame', 'load', 'error')</script>", other.url("never-frame"));
    let s = slow(&[("/page", &page)]);
    let mut app = window(data("<title>-</title>"));
    app.load(s.url("page"), true);
    until(&mut app, "the page", |a| a.tabs[0].loading.is_none());
    s.holds(&mut app, 6);
    other.holds(&mut app, 1);
    assert!(app.tabs[0].busy(), "the page waits for more");
    assert!(!title(&app).contains("window.load"));
    press_the_button(&mut app);
    until(&mut app, "the news", |a| title(a).contains("img.error") && title(a).contains("xhr.loadend"));
    until(&mut app, "the connections", |_| s.held() == ["/ws"] && other.held().is_empty());
    // (When the picture is told of among them differs from Chrome to Chrome.)
    let said: Vec<&str> = title(&app).split(' ').filter(|t| *t != "img.error").collect();
    assert_eq!(said, ["interactive", "document.DOMContentLoaded", "complete", "es:2", "fetch:TypeError", "xhr.abort", "xhr.loadend"]);
    until(&mut app, "the button to reload", |a| !a.tabs[0].busy());
}

#[test]
fn a_page_in_a_frame_that_does_not_come_is_done_without() {
    let page = format!("{HEARD}<iframe id=f src=/never-frame></iframe><script>on(f, 'frame', 'load', 'error'); setTimeout(() => say('later'), 1)</script>");
    let s = slow(&[("/page", &page)]);
    let mut app = window(data("<title>-</title>"));
    app.load(s.url("page"), true);
    s.holds(&mut app, 1);
    key(&mut app, "Escape");
    until(&mut app, "the page", |a| title(a).ends_with("later"));
    s.holds(&mut app, 0);
    let said = title(&app);
    assert!(said.starts_with("interactive document.DOMContentLoaded") && said.contains("complete") && !said.contains(".load"), "{said}");
}

#[test]
fn a_script_stops_the_load_it_is_part_of() {
    let page = format!("{HEARD}<body><script>const i = new Image; on(i, 'img', 'load', 'error'); i.src = '/never-img'; document.body.append(i); fetch('/never-fetch').catch(e => say('fetch:' + e.name));\
        say('a'); window.stop(); say('b'); document.write('<b id=w>w</b>'); setTimeout(() => say('after:' + !!document.getElementById('after') + !!document.getElementById('w')), 30);\
        fetch('/ok').then(() => say('again'))</script><p id=after><script>say('later')</script>");
    let s = slow(&[("/page", &page), ("/gone", "<title>gone</title><script>location.href = '/never'; window.stop()</script>")]);
    let mut app = window(s.url("page"));
    until(&mut app, "the page's news", |a| ["img.error", "again", "after:"].iter().all(|t| title(a).contains(t)));
    assert!(title(&app).starts_with("a complete b "), "{}", title(&app));
    assert!(title(&app).contains("fetch:TypeError") && title(&app).contains("after:falsefalse"), "{}", title(&app));
    for never in ["later", "window.", "document."] {
        assert!(!title(&app).contains(never), "{}", title(&app));
    }
    assert!(!app.tabs[0].busy() && s.held().is_empty());
    // And it stays where it is, though it was going elsewhere.
    app.load(s.url("gone"), true);
    arrive(&mut app);
    assert!(app.tabs[0].loading.is_none() && app.address.ends_with("/gone") && s.times("/never") == 0);
}

#[test]
fn what_is_asked_for_after_a_stop_is_waited_for_though_the_rest_is_told_of_meanwhile() {
    let page = "<title>-</title><script>for (let i = 0; i < 6; i++) fetch('/never-' + i).catch(() => {});\
        setTimeout(() => { window.stop(); fetch('/late').then(() => document.title = 'came') }, 300)</script>";
    let s = slow(&[("/page", page)]);
    let mut app = window(s.url("page"));
    until(&mut app, "the answer", |a| title(a) == "came");
}

#[test]
fn a_page_waits_no_longer_for_a_script_or_a_sheet_that_does_not_come() {
    let script = format!("{HEARD}<p>one<script>say('early')</script><script src=/never.js></script><script>say('late')</script>");
    let sheet = format!("{HEARD}<p>one<script>say('early')</script><link rel=stylesheet href=/never.css><script>say('late')</script>");
    let s = slow(&[("/script", &script), ("/sheet", &sheet)]);
    let mut app = window(data("<title>-</title>"));
    for page in ["script", "sheet"] {
        app.load(s.url(page), true);
        s.holds(&mut app, 1);
        key(&mut app, "Escape");
        arrive(&mut app);
        until(&mut app, "the page", |a| title(a) == "early complete");
        s.holds(&mut app, 0);
    }
}

#[test]
fn going_elsewhere_or_closing_the_tab_lets_go_of_what_was_waited_for() {
    let s = slow(&[("/home", HOME), ("/waits", "<title>waits</title><script>fetch('/never-img')</script>")]);
    let mut app = window(s.url("home"));
    app.load(s.url("never"), true);
    s.holds(&mut app, 1);
    let begun = Instant::now();
    app.load(s.url("waits"), true);
    until(&mut app, "the page", |a| title(a) == "waits" && a.tabs[0].loading.is_none());
    assert!(begun.elapsed() < Duration::from_secs(5));
    until(&mut app, "the picture's request", |_| s.held() == ["/never-img"]);
    app.load(s.url("home"), true);
    arrive(&mut app);
    s.holds(&mut app, 0);
    assert_eq!((title(&app), app.tabs[0].history.len()), ("home", 3));
    // A tab at the back goes on by itself when another is stopped, until it is closed.
    app.load(s.url("waits"), true);
    arrive(&mut app);
    s.holds(&mut app, 1);
    app.new_tab();
    app.load(s.url("never"), true);
    s.holds(&mut app, 2);
    key(&mut app, "Escape");
    until(&mut app, "one request", |_| s.held() == ["/never-img"]);
    app.close_tab(0);
    s.holds(&mut app, 0);
}

#[test]
fn a_script_without_an_end_is_broken_off() {
    let s = slow(&[("/spin", "<title>spins</title><body style='margin:0'><button style='display:block;width:200px;height:40px' onclick=\"document.title='still here'\">b</button><script>for (;;) {}</script>"), ("/home", HOME)]);
    let mut app = window(s.url("home"));
    app.load(s.url("spin"), true);
    until(&mut app, "the script", |a| a.tabs[0].loading.as_ref().is_some_and(|l| l.stage != "Fetching") && s.times("/spin") == 1);
    let begun = Instant::now();
    key(&mut app, "Escape");
    rests(&mut app);
    assert!(begun.elapsed() < Duration::from_secs(10), "{:?}", begun.elapsed());
    until(&mut app, "the page", |a| title(a) == "spins");
    over(&mut app, 50.0, 20.0);
    click(&mut app, MouseButton::Left);
    until(&mut app, "the page to act", |a| title(a) == "still here");
    // Nor does one keep the tab from going elsewhere.
    app.load(s.url("spin"), true);
    until(&mut app, "the script", |_| s.times("/spin") == 2);
    let begun = Instant::now();
    app.load(s.url("home"), true);
    until(&mut app, "the other page", |a| title(a) == "home");
    assert!(begun.elapsed() < Duration::from_secs(10), "{:?}", begun.elapsed());
}

#[test]
fn a_file_to_keep_comes_to_its_end_though_the_load_is_stopped() {
    let s = slow(&[("/home", HOME)]);
    let mut app = window(s.url("home"));
    let name = format!("file{}", std::process::id());
    let kept = || std::fs::read_dir(crate::downloads::folder().unwrap()).map(|d| d.flatten().map(|f| f.path()).filter(|p| p.to_string_lossy().contains(&name) && !p.to_string_lossy().ends_with(".part")).collect::<Vec<_>>()).unwrap_or_default();
    app.load(s.url(&name), true);
    // Once the first half is there.
    until(&mut app, "the file on its way", |_| crate::downloads::under_way() == 1);
    key(&mut app, "Escape");
    rests(&mut app);
    assert_eq!((app.address.as_str(), title(&app)), (s.url("home").as_str(), "home"));
    s.seen.lock().unwrap().go = true;
    until(&mut app, "the file", |_| kept().len() == 1);
    until(&mut app, "its end", |_| std::fs::read(&kept()[0]).is_ok_and(|b| b == b"first last"));
    let _ = std::fs::remove_file(&kept()[0]);
}

#[test]
fn escape_is_for_what_is_open_before_it_stops_a_load() {
    let s = slow(&[("/home", HOME)]);
    let mut app = window(s.url("home"));
    app.load(s.url("never"), true);
    s.holds(&mut app, 1);
    app.open_menu(0, true);
    key(&mut app, "Escape");
    assert!(app.menu.is_none() && app.tabs[0].busy());
    key(&mut app, "Ctrl+f");
    key(&mut app, "Escape");
    assert!(app.tabs[0].find.is_none() && app.tabs[0].busy());
    key(&mut app, "Ctrl+l");
    typed(&mut app, "x");
    key(&mut app, "Escape");
    assert!(app.tabs[0].busy());
    key(&mut app, "Escape");
    if app.tabs[0].busy() {
        key(&mut app, "Escape");
    }
    assert!(!app.tabs[0].busy());
    rests(&mut app);
    s.holds(&mut app, 0);
}

#[test]
fn a_question_of_a_page_that_is_stopped_is_turned_down() {
    let s = slow(&[("/asks", "<title>asks</title><script>document.title = 'said ' + confirm('?')</script><script>document.title += ' and more'</script>")]);
    let mut app = window(data("<title>-</title>"));
    app.load(s.url("asks"), true);
    until(&mut app, "the question", |a| a.tabs[0].dialog.is_some());
    app.stop();
    assert!(app.tabs[0].dialog.is_none());
    until(&mut app, "the page", |a| title(a) == "said false");
    assert!(!app.tabs[0].busy());
}
