use super::*;

fn fresh() -> PathBuf {
    crate::places::reset();
    crate::places::test_dir()
}

fn put(dir: &Path, name: &str, text: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(name), text).unwrap();
}

/// As another window, or the next start, finds things.
fn again() {
    with(|h| *h = Held::default());
}

const PEM: &str = "-----BEGIN CERTIFICATE-----\nAQID\n-----END CERTIFICATE-----\n";

#[test]
fn every_setting_is_whole() {
    fresh();
    for (i, s) in ALL.iter().enumerate() {
        assert!(!ALL[..i].iter().any(|o| o.id == s.id), "{} is there twice", s.id);
        assert!(GROUPS.contains(&s.group) && !s.name.is_empty() && !s.about.is_empty(), "{}", s.id);
        assert!(s.holds(s.usual), "{} cannot be what it is at first", s.id);
        assert_eq!(get(s.id), s.usual);
        if let Some((other, word)) = s.with {
            assert!(setting(other).unwrap().holds(word), "{}", s.id);
        }
        if let Some((_, word)) = s.mark {
            assert!(s.holds(word));
        }
    }
    let sizes: Vec<String> = crate::menu::ZOOMS.iter().map(|z| format!("{:.0}", z * 100.0)).collect();
    assert_eq!(SIZES.iter().map(|s| s.0).collect::<Vec<_>>(), sizes);
    let Kind::Choice(engines) = &setting("search").unwrap().kind else { panic!() };
    assert!(engines.iter().all(|e| e.0 == "own" || ENGINES.iter().any(|k| k.0 == e.0)) && engines.len() == ENGINES.len() + 1);
    assert!(ENGINES.iter().all(|e| as_search(e.1).as_deref() == Ok(e.1)));
}

#[test]
fn what_is_set_is_kept_from_one_run_to_the_next() {
    let dir = fresh();
    let before = stamp();
    assert_eq!(set("trackers", "off").as_deref(), Ok("off"));
    assert!(stamp() != before && !on("trackers"));
    set("zoom", "125").unwrap();
    set("start-page", "example.org/a b").unwrap();
    again();
    assert_eq!((get("trackers").as_str(), zoom(), get("start-page").as_str()), ("off", 1.25, "https://example.org/a%20b"));
    // Another window changes the file: it is seen, and nothing that it wrote is lost with the next change here.
    put(&dir, FILE, r#"{"trackers": "off", "zoom": "200", "of-a-later-swish": [1]}"#);
    with(|h| h.looked = None);
    assert_eq!(zoom(), 2.0);
    set("bar", "on").unwrap();
    let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
    assert!(text.contains("of-a-later-swish") && text.contains("\"200\"") && text.contains("\"bar\": \"on\""), "{text}");
    // All back, but for what is not known here.
    reset().unwrap();
    assert!(ALL.iter().all(|s| get(s.id) == s.usual));
    assert!(std::fs::read_to_string(dir.join(FILE)).unwrap().contains("of-a-later-swish"));
    // Nothing is left of the file that was written on the way.
    assert!(!std::fs::read_dir(&dir).unwrap().flatten().any(|f| f.file_name().to_string_lossy().contains("tmp-")));
}

#[test]
fn the_files_of_before_are_read() {
    let dir = fresh();
    put(&dir, "continue", "yes\n");
    put(&dir, "bookmarks-bar", "shown\n");
    assert!(get("start") == "continue" && on("bar"));
    // What is set now goes before them, and what is not stays as they say.
    set("start", "new").unwrap();
    again();
    assert!(get("start") == "new" && on("bar") && !dir.join("continue").exists());
    reset().unwrap();
    again();
    assert!(!on("bar") && !dir.join("bookmarks-bar").exists());
}

#[test]
fn a_damaged_file_is_as_none_and_is_set_aside() {
    for bad in ["", "{\"trackers\": \"of", "[1, 2]", "nonsense", "\u{0}\u{0}"] {
        let dir = fresh();
        put(&dir, FILE, bad);
        assert!(ALL.iter().all(|s| get(s.id) == s.usual), "{bad}");
        set("zoom", "150").unwrap();
        assert_eq!(std::fs::read_to_string(dir.join(DAMAGED)).unwrap(), bad);
        again();
        assert_eq!(zoom(), 1.5);
    }
    // Bytes that are no text, and a file far too long.
    let dir = fresh();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(FILE), b"\xff\xfe{}").unwrap();
    assert!(on("trackers") && set("trackers", "off").is_ok() && std::fs::read(dir.join(DAMAGED)).unwrap() == b"\xff\xfe{}");
    let dir = fresh();
    put(&dir, FILE, &format!("{{\"trackers\": \"off\", \"x\": \"{}\"}}", "x".repeat(MOST_FILE as usize)));
    assert!(on("trackers"));
    // One word that will not do is as not there, and does no harm to the others.
    let dir = fresh();
    put(&dir, FILE, r#"{"zoom": "1000000", "trackers": true, "search": "nobody", "start-page": "javascript:alert(1)", "proxy": "socks5://a", "scripts": "off", "certificates": "gone.pem"}"#);
    assert_eq!((zoom(), on("trackers"), get("search").as_str(), get("start-page").as_str(), get("proxy").as_str(), on("scripts")), (1.0, true, "duckduckgo", "", "", false));
}

#[test]
fn a_write_that_fails_loses_nothing() {
    let dir = fresh();
    set("zoom", "150").unwrap();
    // Nothing can be put in the place of a folder that has something in it.
    let dir2 = fresh();
    put(&dir2.join(FILE), "x", "x");
    assert!(set("zoom", "200").unwrap_err().contains("could not be kept"));
    assert!(reset().is_err() && zoom() == 1.0 && dir2.join(FILE).join("x").exists());
    assert_ne!(dir, dir2);
}

#[test]
fn what_is_typed_is_looked_at() {
    fresh();
    for (id, text, is) in [
        ("start-page", " example.org ", "https://example.org/"),
        ("start-page", "http://localhost:8000/x", "http://localhost:8000/x"),
        ("start-page", "", ""),
        ("search-address", "find.example/?q=%s", "https://find.example/?q=%s"),
        ("search-address", "http://find.example/%s/all", "http://find.example/%s/all"),
        ("proxy", "proxy.example:3128", "http://proxy.example:3128"),
        ("proxy", "http://me:secret@proxy.example:3128/", "http://me:secret@proxy.example:3128"),
    ] {
        assert_eq!(set(id, text).as_deref(), Ok(is), "{id} {text}");
    }
    let long = format!("https://a.example/{}", "x".repeat(MOST_TEXT));
    for (id, text) in [
        ("start-page", "javascript:alert(1)"),
        ("start-page", "javascript://x/%0aalert(1)"),
        ("start-page", "data:text/html,x"),
        ("start-page", "about:settings"),
        ("start-page", "about://settings"),
        ("start-page", "https://"),
        ("start-page", "https://a.example/\nb"),
        ("start-page", &long),
        ("search-address", "https://find.example/"),
        ("search-address", "https://%s.example/"),
        ("search-address", "https://%s@find.example/"),
        ("search-address", "https://find.example/?a=%s&b=%s"),
        ("search-address", "javascript://find.example/%s"),
        ("proxy", "socks5://proxy.example:1080"),
        ("proxy", "https://proxy.example"),
        ("proxy", "http://proxy.example/path"),
        ("proxy", "http://proxy.example?x"),
        ("proxy", "http://"),
        ("certificates", "ca.pem"),
        ("zoom", "101"),
        ("zoom", ""),
        ("trackers", "maybe"),
        ("nothing", "on"),
    ] {
        let was = get(id);
        assert!(set(id, text).is_err(), "{id} {text}");
        assert_eq!(get(id), was);
    }
    assert_eq!(get("nothing"), "");
}

#[test]
fn files_are_named_by_their_whole_path() {
    let dir = fresh();
    put(&dir, "ca.pem", PEM);
    put(&dir, "no.pem", "nothing");
    let path = |n: &str| dir.join(n).display().to_string();
    assert!(set("certificates", &path("no.pem")).is_err() && set("certificates", &path("gone.pem")).is_err() && certificates().is_none());
    assert_eq!(set("certificates", &format!("\"{}\"", path("ca.pem"))), Ok(path("ca.pem")));
    // It stays set while the disk it is on is away.
    std::fs::remove_file(dir.join("ca.pem")).unwrap();
    again();
    assert_eq!(certificates(), Some(path("ca.pem")));
    assert!(crate::net::roots().len() > 50);
    set("start", "page").unwrap();
    assert!(start_page().is_none(), "no page was named yet");
    set("start-page", &path("a page.html")).unwrap();
    assert_eq!(start_page().unwrap().to_file_path().unwrap(), dir.join("a page.html"));
    set("start", "new").unwrap();
    assert!(start_page().is_none());
}

#[test]
fn a_private_window_writes_no_address_down() {
    let dir = fresh();
    crate::places::set_private(true);
    set("start-page", "https://secret.example/").unwrap();
    set("search-address", "https://secret.example/?q=%s").unwrap();
    set("proxy", "http://secret.example:1").unwrap();
    assert!(!dir.join(FILE).exists());
    assert_eq!(get("start-page"), "https://secret.example/");
    // What says nothing of where the user goes is kept.
    set("trackers", "off").unwrap();
    assert!(!std::fs::read_to_string(dir.join(FILE)).unwrap().contains("secret"));
    crate::places::set_private(false);
    again();
    assert!(get("start-page").is_empty() && proxy().is_none() && !on("trackers"));
}

#[test]
fn words_are_looked_for_where_the_user_says() {
    fresh();
    assert_eq!(search(" a b&c ").as_str(), "https://html.duckduckgo.com/html/?q=a+b%26c");
    set("search", "wikipedia").unwrap();
    assert_eq!(search("a b").as_str(), "https://en.wikipedia.org/wiki/Special:Search?search=a+b");
    // Without an address of the user's the usual one is taken.
    set("search", "own").unwrap();
    assert_eq!(search("a").host_str(), Some("html.duckduckgo.com"));
    set("search-address", "https://find.example/for/%s?x=%2B").unwrap();
    assert_eq!(search("a+b c/d").as_str(), "https://find.example/for/a%2Bb%20c%2Fd?x=%2B");
}

#[test]
fn the_browser_does_as_it_is_set() {
    fresh();
    let u = |s: &str| Url::parse(s).unwrap();
    let (page, ad) = (u("https://news.example/"), u("https://ad.doubleclick.net/x"));
    assert!(crate::trackers::refused(Some(&page), &ad));
    set("trackers", "off").unwrap();
    assert!(!crate::trackers::refused(Some(&page), &ad));
    // Without scripts only the browser's own pages run any.
    let (mut net, mut fonts) = (crate::net::Net::default(), crate::font::Fonts::new());
    let html = "<!DOCTYPE html><title>still</title><script>document.title = 'ran'</script>";
    let mut title = |at: &str| crate::page::Page::from_html(&u(at), html, &mut net, &mut fonts, 800.0, 600.0).title;
    assert_eq!(title("https://news.example/"), "ran");
    assert!(crate::service::key(&page, None).is_some());
    set("scripts", "off").unwrap();
    assert_eq!((title("https://news.example/").as_str(), title("data:text/html,x").as_str(), title("about:help").as_str()), ("still", "still", "ran"));
    assert!(crate::service::key(&page, None).is_none());
}

#[test]
fn a_proxy_that_is_set_is_used_at_once() {
    use std::io::{Read, Write};
    fresh();
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = server.local_addr().unwrap();
    let asked = std::thread::spawn(move || {
        let (mut s, _) = server.accept().unwrap();
        let (mut got, mut part) = (Vec::new(), [0u8; 4096]);
        while !got.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = s.read(&mut part).unwrap();
            assert!(n > 0);
            got.extend(&part[..n]);
        }
        s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\nthrough").unwrap();
        String::from_utf8_lossy(&got).into_owned()
    });
    set("proxy", &at.to_string()).unwrap();
    assert_eq!(crate::net::proxy(), Some(format!("http://{at}")));
    let got = crate::net::Net::default().request(&Url::parse("http://nowhere.invalid/x").unwrap(), "GET", &[], None).unwrap();
    assert_eq!(&got.bytes[..], b"through");
    assert!(asked.join().unwrap().contains("nowhere.invalid"));
}
