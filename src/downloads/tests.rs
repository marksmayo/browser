//! Tests of downloads, against small servers of their own.
use super::*;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Mutex;
use std::time::{Duration, Instant};

fn res(url: &str, ty: &str, headers: &[(&str, &str)], bytes: &[u8]) -> Resource {
    Resource { bytes: bytes.to_vec(), content_type: ty.into(), url: Url::parse(url).unwrap(), status: 200, headers: headers.iter().map(|h| (h.0.to_string(), h.1.to_string())).collect() }
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("swish-downloads-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn what_cannot_be_shown_is_kept() {
    let wanted = |ty: &str, headers: &[(&str, &str)]| wanted(&res("https://example.test/a", ty, headers, b""));
    // Pages, text, pictures and data are shown.
    for ty in ["text/html; charset=utf-8", "text/plain", "application/xhtml+xml", "image/png", "image/svg+xml", "application/json", "text/javascript", "application/xml", ""] {
        assert!(!wanted(ty, &[]), "{ty}");
    }
    // Archives, programs, documents and film are kept.
    for ty in ["application/zip", "application/octet-stream", "video/mp4", "audio/mpeg", "application/x-msdownload", "font/woff2"] {
        assert!(wanted(ty, &[]), "{ty}");
    }
    // A PDF is shown by the viewer built in, unless its server says it is to be kept.
    assert!(!wanted("application/pdf", &[]));
    assert!(wanted("application/pdf", &[("content-disposition", "attachment; filename=a.pdf")]));
    // And whatever the server says is an attachment, even a page; "inline" says the opposite.
    assert!(wanted("text/html", &[("content-disposition", "attachment; filename=a.html")]));
    assert!(wanted("text/html", &[("Content-Disposition", " ATTACHMENT")]));
    assert!(!wanted("text/html", &[("content-disposition", "inline; filename=a.html")]));
    // Not what failed, nor what lies on the disk already.
    assert!(!super::wanted(&Resource { status: 404, ..res("https://example.test/a.zip", "application/zip", &[], b"") }));
    assert!(!super::wanted(&res("file:///C:/a.zip", "application/octet-stream", &[], b"")));
}

#[test]
fn files_are_named_by_their_servers_or_their_addresses() {
    let name = |url: &str, ty: &str, cd: &str| name_for(&Url::parse(url).unwrap(), &if cd.is_empty() { vec![] } else { vec![("content-disposition".to_string(), cd.to_string())] }, ty);
    assert_eq!(name("https://example.test/files/report%20final.pdf?x=1", "application/pdf", ""), "report final.pdf");
    assert_eq!(name("https://example.test/get", "application/zip", "attachment; filename=\"my file.zip\""), "my file.zip");
    assert_eq!(name("https://example.test/get", "application/zip", "attachment; filename=plain.zip; size=3"), "plain.zip");
    assert_eq!(name("https://example.test/get", "text/plain", "attachment; filename=\"a\\\"b.txt\""), "a_b.txt");
    // The form with an encoding wins over the plain one.
    assert_eq!(name("https://example.test/get", "", "attachment; filename=\"na_ve.txt\"; filename*=UTF-8''na%C3%AFve.txt"), "naïve.txt");
    // No name: the end of the address, with an ending for its type; or the host.
    assert_eq!(name("https://example.test/download/", "application/zip", ""), "download.zip");
    assert_eq!(name("https://example.test/", "application/pdf", "attachment"), "example.test");
    assert_eq!(name("https://example.test/data", "application/x-unknown", ""), "data");
    // A name never leaves the folder or takes a name the system keeps.
    assert_eq!(name("https://example.test/x", "", "attachment; filename=\"..\\..\\evil.exe\""), "evil.exe");
    assert_eq!(name("https://example.test/x", "", "attachment; filename=\"/etc/passwd\""), "passwd");
    assert_eq!(name("https://example.test/x", "", "attachment; filename=\"con.txt\""), "_con.txt");
    assert_eq!(name("https://example.test/x", "", "attachment; filename=\".bashrc\""), "bashrc");
    assert_eq!(name("https://example.test/x", "", "attachment; filename=\"a<b>:c?.txt. \""), "a_b__c_.txt");
    assert_eq!(name("https://example.test/x", "", &format!("attachment; filename=\"{}.tar\"", "n".repeat(300))).chars().count(), 150);
}

#[test]
fn a_file_never_lands_on_another() {
    let dir = temp("unique");
    keep_in(&dir);
    let from = Url::parse("https://user:secret@example.test/a.txt").unwrap();
    let first = save("a.txt", b"one", &from).unwrap();
    let second = save("a.txt", b"two!", &from).unwrap();
    let third = save("a.txt", b"", &from).unwrap();
    assert_eq!((first.name.as_str(), second.name.as_str(), third.name.as_str()), ("a.txt", "a (1).txt", "a (2).txt"));
    assert_eq!((std::fs::read(&first.path).unwrap(), std::fs::read(&second.path).unwrap()), (b"one".to_vec(), b"two!".to_vec()));
    assert_eq!(save("noext", b"x", &from).unwrap().name, "noext");
    assert_eq!(save("noext", b"x", &from).unwrap().name, "noext (1)");
    // The list has them all, without the password of the address.
    let all = book().read();
    assert_eq!((all.len(), all[1].size, all[0].from.as_str()), (5, Some(4), "https://example.test/a.txt"));
    assert_eq!(std::fs::read(put(&first.path, b"over", &from).unwrap().path).unwrap(), b"over");
    assert_eq!(forget_since(0), 6);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn what_was_cut_short_is_not_kept() {
    let dir = temp("short");
    keep_in(&dir);
    let cut = res("https://example.test/big.bin", "application/octet-stream", &[("content-length", "10")], b"12345");
    assert!(keep(&cut).unwrap_err().contains("5 bytes of its 10 bytes"));
    assert!(!dir.join("big.bin").exists());
    // What was packed for the journey is longer than its length said.
    let packed = res("https://example.test/big.bin", "application/octet-stream", &[("content-length", "3"), ("content-encoding", "gzip")], b"12345");
    assert_eq!(keep(&packed).unwrap().name, "big.bin");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn links_marked_download_keep_what_they_point_at() {
    let dir = temp("links");
    keep_in(&dir);
    let mut net = crate::net::Net::default();
    let made = Url::parse("data:text/csv,a%2Cb%0A1%2C2").unwrap();
    linked(&mut net, &made, "table");
    linked(&mut net, &made, "../up/named.txt");
    until("both", || files(&dir) == ["named.txt", "table.csv"] && under_way() == 0);
    assert_eq!(std::fs::read_to_string(dir.join("table.csv")).unwrap(), "a,b\n1,2");
    // (The page says how large such a thing is, and its address is not for ever long.)
    assert!(book().read().iter().all(|e| e.size == Some(7) && e.state == State::Done && e.url.is_none()));
    let page = Url::parse("https://example.test/page").unwrap();
    let may = |u: &str| allowed(&page, &Url::parse(u).unwrap());
    assert!(may("https://example.test/file.zip") && may("blob:https://example.test/1") && may("data:text/plain,x"));
    assert!(!may("https://other.test/file.zip") && !may("http://example.test/file.zip"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn sizes_are_told_as_people_say_them() {
    assert_eq!((size(0), size(1023), size(1024), size(1536), size(5 * 1024 * 1024), size(3 * 1024 * 1024 * 1024)), ("0 bytes".into(), "1023 bytes".into(), "1.0 KB".into(), "1.5 KB".into(), "5.0 MB".into(), "3.0 GB".into()));
}

#[test]
fn the_list_is_empty_until_something_is_kept() {
    keep_in(&temp("empty"));
    assert!(book().read().is_empty());
    let k = Kept { name: "a<b".into(), path: PathBuf::new(), from: "https://example.test/".into(), size: 5, coming: false };
    assert!(kept_page(&k).contains("Kept in Downloads") && kept_page(&k).contains("a&lt;b") && kept_page(&k).contains("5 bytes of"));
    assert!(kept_page(&Kept { coming: true, ..k }).contains("On its way") && failed_page(&Url::parse("https://a.test/").unwrap(), "why").contains("why"));
    assert!(picture_page(&Url::parse("https://example.test/p/cat.png").unwrap()).contains("<title>cat.png</title>"));
}

// ───────────────────────────── servers ─────────────────────────────

/// A server that answers each request as `f` says, given the head of it and how many came before.
struct Served {
    at: Url,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Served {
    fn url(&self, path: &str) -> Url {
        self.at.join(path).unwrap()
    }
    fn heads(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

fn serve(f: impl Fn(&str, usize, &mut TcpStream) + Send + Sync + 'static) -> Served {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = Url::parse(&format!("http://127.0.0.1:{}/", listener.local_addr().unwrap().port())).unwrap();
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let (log, f) = (asked.clone(), Arc::new(f));
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let (log, f) = (log.clone(), f.clone());
            std::thread::spawn(move || {
                let (mut head, mut b) = (Vec::new(), [0u8; 1]);
                while !head.ends_with(b"\r\n\r\n") {
                    match s.read(&mut b) {
                        Ok(1) => head.push(b[0]),
                        _ => return,
                    }
                }
                let head = String::from_utf8_lossy(&head).to_ascii_lowercase();
                let n = {
                    let mut log = log.lock().unwrap();
                    log.push(head.clone());
                    log.len() - 1
                };
                f(&head, n, &mut s);
            });
        }
    });
    Served { at, asked }
}

fn say(s: &mut TcpStream, head: &str, body: &[u8]) {
    let _ = s.write_all(format!("HTTP/1.1 {head}\r\nConnection: close\r\n\r\n").as_bytes());
    let _ = s.write_all(body);
}

/// Bytes that are different everywhere.
fn stuff(n: usize) -> Vec<u8> {
    (0..n as u32).flat_map(|i| (i.wrapping_mul(2654435761)).to_le_bytes()).take(n).collect()
}

fn files(dir: &Path) -> Vec<String> {
    let mut all: Vec<String> = std::fs::read_dir(dir).map(|d| d.flatten().map(|f| f.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    all.sort();
    all
}

fn until(what: &str, f: impl Fn() -> bool) {
    let begun = Instant::now();
    while !f() {
        assert!(begun.elapsed() < Duration::from_secs(20), "never came: {what}; {:?}", book().read());
        std::thread::sleep(Duration::from_millis(3));
    }
}

/// Go to an address as a page with no window does, and wait for the file.
fn go(url: &Url) -> Result<Kept, String> {
    let mut net = Net::default();
    net.into = instead(url, &net, None);
    let r = net.fetch(url)?;
    landed(&r, true).expect("a file")
}

/// Go there as one with a window does, and have the file that is on its way.
fn set_off(url: &Url) -> Arc<Job> {
    let mut net = Net::default();
    net.into = instead(url, &net, None);
    let r = net.fetch(url).unwrap();
    assert!(landed(&r, false).unwrap().unwrap().coming && r.bytes.is_empty());
    let id = &r.headers.iter().find(|h| h.0 == COMING).unwrap().1;
    book().job(id).expect("a file on its way")
}

const ZIP: &str = "Content-Type: application/zip";

#[test]
fn a_large_file_is_written_as_it_comes() {
    let dir = temp("large");
    keep_in(&dir);
    let open = Arc::new(AtomicBool::new(false));
    let (gate, whole) = (open.clone(), stuff(3_000_000));
    let sent = whole.clone();
    let s = serve(move |_, _, s| {
        say(s, &format!("200 OK\r\n{ZIP}\r\nContent-Length: {}", sent.len()), &sent[..1_000_000]);
        while !gate.load(SeqCst) {
            std::thread::sleep(Duration::from_millis(2));
        }
        let _ = s.write_all(&sent[1_000_000..]);
    });
    let told: Arc<Mutex<Vec<String>>> = Arc::default();
    let t = told.clone();
    listen(move |x| t.lock().unwrap().push(x));
    let job = set_off(&s.url("big.zip"));
    until("the first part", || job.now().0.got == 1_000_000);
    // It is on the disk, under a name for the meantime, and on the list.
    let e = job.now().0;
    assert_eq!((e.size, e.state, e.name.as_str()), (Some(3_000_000), State::Going, "big.zip"));
    assert!(files(&dir).len() == 1 && files(&dir)[0].starts_with("big.zip.") && files(&dir)[0].ends_with(".part"), "{:?}", files(&dir));
    assert_eq!(std::fs::metadata(e.temp.as_ref().unwrap()).unwrap().len(), 1_000_000);
    assert!(run::busy(e.temp.as_ref().unwrap()));
    assert_eq!((under_way(), book().read()[0].state), (1, State::Going));
    // What is on its way is not taken off the list with the rest.
    assert_eq!(forget_since(0), 0);
    open.store(true, SeqCst);
    let e = job.wait();
    assert_eq!((e.state, files(&dir), under_way()), (State::Done, vec!["big.zip".to_string()], 0));
    assert!(std::fs::read(&e.path).unwrap() == whole);
    assert_eq!(*told.lock().unwrap(), ["big.zip is coming to Downloads (Ctrl+J)", "big.zip is kept in Downloads (Ctrl+J)"]);
    #[cfg(windows)]
    {
        let mark = std::fs::read_to_string(format!("{}:Zone.Identifier", e.path.display())).unwrap();
        assert!(mark.contains("ZoneId=3") && mark.contains(&format!("HostUrl={}big.zip", s.at)), "{mark}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_rest_is_asked_for_only_where_it_is_the_same_file() {
    let dir = temp("rest");
    keep_in(&dir);
    let (old, new) = (stuff(50_000), vec![7u8; 60_000]);
    let (a, b) = (old.clone(), new.clone());
    let s = serve(move |head, n, s| {
        let path = head.split(' ').nth(1).unwrap();
        let ranged = head.contains("range: bytes=20000-");
        let first = |s: &mut TcpStream, more: &str| say(s, &format!("200 OK\r\n{ZIP}\r\n{more}\r\nContent-Length: 50000"), &a[..20_000]);
        let rest = |s: &mut TcpStream, more: &str| say(s, &format!("206 Partial Content\r\n{ZIP}\r\n{more}\r\nContent-Length: 30000"), &a[20_000..]);
        let whole = |s: &mut TcpStream, tag: &str| say(s, &format!("200 OK\r\n{ZIP}\r\nETag: {tag}\r\nContent-Length: 60000"), &b);
        let day = |d: u32| format!("Date: Sat, 02 Jan 2027 10:00:0{d} GMT\r\nLast-Modified: Sat, 02 Jan 2027 10:00:00 GMT");
        match (path, n, ranged) {
            ("/same.zip", 0, _) => first(s, "ETag: \"one\""),
            ("/same.zip", _, true) => rest(s, "ETag: \"one\"\r\nContent-Range: bytes 20000-49999/50000"),
            ("/dated.zip", 0, _) => first(s, &day(9)),
            ("/dated.zip", _, true) => rest(s, &format!("{}\r\nContent-Range: bytes 20000-49999/50000", day(9))),
            // It was changed in the meantime, and the server says so by sending all of it.
            ("/changed.zip", 0, _) => first(s, "ETag: \"one\""),
            ("/changed.zip", _, _) => whole(s, "\"two\""),
            // The server minds only the range, and sends a piece of another file, or from elsewhere.
            ("/mixed.zip" | "/wrong.zip" | "/longer.zip" | "/unsaid.zip" | "/gone.zip", 0, _) => first(s, "ETag: \"one\""),
            ("/mixed.zip", _, true) => rest(s, "ETag: \"two\"\r\nContent-Range: bytes 20000-49999/50000"),
            ("/wrong.zip", _, true) => rest(s, "ETag: \"one\"\r\nContent-Range: bytes 10000-39999/50000"),
            ("/longer.zip", _, true) => rest(s, "ETag: \"one\"\r\nContent-Range: bytes 20000-49999/60000"),
            ("/unsaid.zip", _, true) => rest(s, "Content-Range: bytes 20000-49999/50000"),
            ("/gone.zip", _, _) => say(s, "404 Not Found\r\nContent-Length: 0", b""),
            _ => whole(s, "\"two\""),
        }
    });
    // (Each file has a server to itself as far as the count goes.)
    let fetch = |name: &str| {
        s.asked.lock().unwrap().clear();
        go(&s.url(name)).map(|k| std::fs::read(k.path).unwrap())
    };
    for name in ["same.zip", "dated.zip"] {
        assert!(fetch(name).unwrap() == old, "{name}");
        assert_eq!(s.heads().len(), 2);
    }
    assert!(s.heads()[1].contains("if-range: sat, 02 jan 2027 10:00:00 gmt") && s.heads()[1].contains("accept-encoding: identity"), "{:?}", s.heads());
    assert!(fetch("changed.zip").unwrap() == new);
    assert!(s.heads().len() == 2 && s.heads()[1].contains("if-range: \"one\""), "{:?}", s.heads());
    for name in ["mixed.zip", "wrong.zip", "longer.zip", "unsaid.zip"] {
        assert!(fetch(name).unwrap() == new, "{name}");
        assert!(s.heads().len() == 3 && !s.heads()[2].contains("range:"), "{name}");
    }
    // What is no longer there is not asked for again and again, and what came stays for now.
    assert_eq!(fetch("gone.zip").unwrap_err(), "the server answered 404");
    assert_eq!(s.heads().len(), 2);
    assert!(files(&dir).iter().any(|f| f.starts_with("gone.zip.") && f.ends_with(".part")));
    assert_eq!(forget_since(0), 8);
    assert!(!files(&dir).iter().any(|f| f.ends_with(".part")));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_state_of_a_file_has_to_have_a_good_name() {
    let tag = |h: &[(&str, &str)]| run::tag_of(&res("https://a.test/x", "", &[h, &[("content-length", "5")]].concat(), b""));
    // Without its length it may have been packed for the journey.
    assert_eq!(run::tag_of(&res("https://a.test/x", "", &[("etag", "\"a\"")], b"")), "");
    let (then, later) = ("Sat, 02 Jan 2027 10:00:00 GMT", "Sat, 02 Jan 2027 10:00:05 GMT");
    assert_eq!(tag(&[("etag", "\"a\""), ("last-modified", then), ("date", later)]), "\"a\"");
    assert_eq!(tag(&[("etag", "W/\"a\""), ("last-modified", then), ("date", later)]), "");
    assert_eq!(tag(&[("last-modified", then), ("date", later)]), then);
    // It may have changed again within that second.
    assert_eq!(tag(&[("last-modified", then), ("date", then)]), "");
    assert_eq!((tag(&[("last-modified", then)]), tag(&[])), (String::new(), String::new()));
}

#[test]
fn what_is_cut_off_is_told_and_fetched_again_when_asked() {
    let dir = temp("cut");
    keep_in(&dir);
    let whole = stuff(40_000);
    let b = whole.clone();
    let s = serve(move |head, n, s| match (head.split(' ').nth(1).unwrap(), n) {
        // Nothing says what state of the file this is; the length is a lie, or there was no end.
        ("/a.zip", 0) => say(s, &format!("200 OK\r\n{ZIP}\r\nContent-Length: 90000"), &b),
        ("/c.zip", _) => say(s, &format!("200 OK\r\n{ZIP}\r\nTransfer-Encoding: chunked"), b"5\r\nhello\r\n"),
        // With no length the end is where the connection closes.
        _ => say(s, &format!("200 OK\r\n{ZIP}"), &b),
    });
    assert_eq!(go(&s.url("a.zip")).unwrap_err(), "the connection was lost");
    assert_eq!(s.heads().len(), 1);
    let e = book().read()[0].clone();
    assert_eq!((e.state, e.got, e.size), (State::Cut, 40_000, Some(90_000)));
    let e = run::again(&book(), e).unwrap().wait();
    assert_eq!((e.state, e.size, s.heads().len()), (State::Done, Some(40_000), 2));
    assert!(std::fs::read(&e.path).unwrap() == whole);
    assert!(go(&s.url("c.zip")).is_err());
    assert_eq!(files(&dir).iter().filter(|f| !f.ends_with(".part")).count(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_file_is_paused_gone_on_with_and_cancelled() {
    let dir = temp("pause");
    keep_in(&dir);
    let whole = stuff(4_000_000);
    let b = whole.clone();
    let s = serve(move |head, _, s| {
        let _ = s.write_all(format!("HTTP/1.1 200 OK\r\n{ZIP}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", b.len()).as_bytes());
        for c in b.chunks(20_000) {
            if s.write_all(c).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(if head.contains("/never") { 50 } else { 1 }));
        }
    });
    let job = set_off(&s.url("a.zip"));
    until("the beginning", || job.now().0.got > 0);
    job.pause();
    std::thread::sleep(Duration::from_millis(50));
    let had = job.now().0;
    assert_eq!((had.state, book().read()[0].state), (State::Paused, State::Paused));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(job.now().0.got, had.got);
    job.go();
    assert_eq!(job.now().0.state, State::Going);
    // The same connection served all of it.
    assert!(std::fs::read(job.wait().path).unwrap() == whole && s.heads().len() == 1);
    let job = set_off(&s.url("never.zip"));
    until("the beginning", || job.now().0.got > 0);
    job.pause();
    job.cancel();
    // (That is that.)
    job.go();
    let e = job.wait();
    assert_eq!((e.state, e.temp, files(&dir)), (State::Cancelled, None, vec!["a.zip".to_string()]));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_full_disk_is_told_and_gone_on_from() {
    let dir = temp("full");
    keep_in(&dir);
    let whole = stuff(300_000);
    let b = whole.clone();
    let s = serve(move |head, _, s| match head.split("range: bytes=").nth(1).and_then(|r| r.split('-').next()?.parse::<usize>().ok()) {
        Some(from) => say(s, &format!("206 Partial Content\r\nETag: \"x\"\r\nContent-Range: bytes {from}-299999/300000\r\nContent-Length: {}", 300_000 - from), &b[from..]),
        None => say(s, &format!("200 OK\r\n{ZIP}\r\nETag: \"x\"\r\nContent-Length: 300000"), &b),
    });
    *book().room.lock().unwrap() = Some(150_000);
    assert_eq!(go(&s.url("a.zip")).unwrap_err(), "there is no room left on the disk");
    let e = book().read()[0].clone();
    assert!(e.got <= 150_000 && e.state == State::Cut && e.got == std::fs::metadata(e.temp.as_ref().unwrap()).unwrap().len());
    *book().room.lock().unwrap() = None;
    let e = run::again(&book(), e).unwrap().wait();
    assert!(e.state == State::Done && std::fs::read(&e.path).unwrap() == whole);
    assert_eq!(files(&dir), ["a.zip"]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn what_is_under_way_when_the_window_closes_is_left_or_thrown_away() {
    let dir = temp("leave");
    keep_in(&dir);
    let s = serve(|_, _, s| {
        say(s, &format!("200 OK\r\n{ZIP}\r\nContent-Length: 1000"), &[1; 400]);
        std::thread::sleep(Duration::from_secs(5));
    });
    let job = set_off(&s.url("a.zip"));
    until("the beginning", || job.now().0.got == 400);
    leave();
    let e = book().read()[0].clone();
    assert_eq!((under_way(), e.state, e.why.as_str(), e.got), (0, State::Cut, CLOSED, 400));
    assert_eq!(files(&dir).len(), 1);
    e.scrap();
    // A private window leaves nothing of it, and wrote nothing down but for itself.
    book().secret.store(true, SeqCst);
    let job = set_off(&s.url("b.zip"));
    until("the beginning", || job.now().0.got == 400);
    leave();
    assert!(files(&dir).is_empty() && book().read()[1].state == State::Cancelled);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_user_is_asked_where_if_they_like() {
    let dir = temp("asked");
    keep_in(&dir);
    std::fs::create_dir_all(dir.join("mine")).unwrap();
    let s = serve(|_, _, s| say(s, &format!("200 OK\r\n{ZIP}\r\nContent-Length: 3"), b"new"));
    listen(|_| ());
    let b = book();
    b.set_how(list::How { ask: true, folder: None });
    // In place of what is there: the system has asked about that.
    let to = dir.join("mine").join("other.zip");
    std::fs::write(&to, "old and longer").unwrap();
    *b.answer.lock().unwrap() = Some(Some(to.clone()));
    let e = set_off(&s.url("a.zip")).wait();
    assert_eq!((e.name.as_str(), &e.path, std::fs::read(&to).unwrap()), ("other.zip", &to, b"new".to_vec()));
    // They would rather not.
    *b.answer.lock().unwrap() = Some(None);
    assert_eq!(set_off(&s.url("b.zip")).wait().state, State::Cancelled);
    // There is no way to ask; and a folder of their own.
    *b.answer.lock().unwrap() = None;
    b.set_how(list::How { ask: true, folder: Some(dir.join("mine")) });
    assert_eq!(set_off(&s.url("c.zip")).wait().path, dir.join("mine").join("c.zip"));
    assert_eq!((files(&dir), files(&dir.join("mine"))), (vec!["mine".to_string()], vec!["c.zip".to_string(), "other.zip".into()]));
    // Where it cannot be put it is not lost.
    *b.answer.lock().unwrap() = Some(Some(dir.join("nowhere").join("x").join("d.zip")));
    std::fs::write(dir.join("nowhere"), "").unwrap();
    let e = set_off(&s.url("d.zip")).wait();
    assert!(e.state == State::Cut && e.temp.is_some_and(|t| std::fs::read(t).unwrap() == b"new"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn what_was_packed_for_the_journey_is_unpacked() {
    let dir = temp("packed");
    keep_in(&dir);
    let whole = stuff(30_000);
    let b = whole.clone();
    let s = serve(move |head, _, s| {
        let (mut gz, mut z, mut raw) = (flate2::write::GzEncoder::new(Vec::new(), Default::default()), flate2::write::ZlibEncoder::new(Vec::new(), Default::default()), flate2::write::DeflateEncoder::new(Vec::new(), Default::default()));
        gz.write_all(&b).unwrap();
        z.write_all(&b).unwrap();
        raw.write_all(&b).unwrap();
        let (how, body) = match head.split(' ').nth(1).unwrap() {
            "/z.bin" => ("deflate", z.finish().unwrap()),
            "/raw.bin" => ("deflate", raw.finish().unwrap()),
            "/zstd.bin" => ("zstd", ruzstd::encoding::compress_to_vec(&b[..], ruzstd::encoding::CompressionLevel::Fastest)),
            "/torn.bin" => ("zstd", ruzstd::encoding::compress_to_vec(&b[..], ruzstd::encoding::CompressionLevel::Fastest)[..20_000].to_vec()),
            "/short.bin" => ("gzip", gz.finish().unwrap()[..20_000].to_vec()),
            _ => ("gzip", gz.finish().unwrap()),
        };
        say(s, &format!("200 OK\r\n{ZIP}\r\nETag: \"p\"\r\nContent-Encoding: {how}\r\nContent-Length: {}", body.len()), &body);
    });
    for name in ["g.bin", "z.bin", "raw.bin", "zstd.bin"] {
        assert!(std::fs::read(go(&s.url(name)).unwrap().path).unwrap() == whole, "{name}");
    }
    // One that ends too soon is not whole, though nothing says how long it was to be.
    assert!(go(&s.url("short.bin")).is_err());
    assert!(go(&s.url("torn.bin")).is_err());
    // Where it is in the packed file nobody knows: there is no going on.
    assert!(book().read().iter().all(|e| e.tag.is_empty()));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_page_fetches_one_file_unasked() {
    let b = book();
    let (page, other) = (Url::parse("https://a.test/x").unwrap(), Url::parse("https://b.test/").unwrap());
    assert_eq!((b.over(&page, false), b.over(&page, false), b.over(&page, false)), (0, 1, 2));
    assert_eq!((b.over(&other, false), b.over(&page, true), b.over(&page, false)), (0, 0, 1));
    b.afresh(&page);
    assert_eq!((b.over(&page, false), b.over(&page, false)), (0, 1));
    b.free(&page);
    assert_eq!((b.over(&page, false), b.over(&page, false)), (0, 0));
    // A frame has to be let.
    let u = page.clone();
    assert!(in_frame(&u, &page, None, false).is_some() && in_frame(&u, &page, Some("allow-scripts Allow-Downloads"), false).is_some() && in_frame(&u, &page, Some("allow-scripts"), false).is_none());
    // So has one of another origin, and a tab that one opened.
    let net = Net::default();
    crate::sandbox::give(crate::sandbox::Flags::DOWNLOADS, None);
    assert!(instead(&u, &net, None).is_none());
    crate::sandbox::give(Default::default(), None);
    assert!(instead(&u, &net, None).is_some());
}

#[test]
fn names_do_not_deceive() {
    for (given, safe) in [
        ("photo\u{202e}gpj.exe", "photo_gpj.exe"),
        ("a\u{200b}b\u{feff}.txt", "a_b_.txt"),
        ("bill.pdf                                        .exe", "bill.pdf .exe"),
        ("a\tb\n.txt", "a_b_.txt"),
        ("x.lnk", "x.lnk.download"),
        ("x.{20D04FE0-3AEA-1069-A2D8-08002B30309D}", "x.{20D04FE0-3AEA-1069-A2D8-08002B30309D}.download"),
        ("COM1", "_COM1"),
        ("lpt\u{b2}.txt", "_lpt\u{b2}.txt"),
        ("nul .txt", "_nul .txt"),
        ("conin$", "_conin$"),
        ("company.txt", "company.txt"),
        ("..\\..\\a.exe:b", "a.exe_b"),
        (" . . ", ""),
    ] {
        assert_eq!(names::safe(given), safe, "{given:?}");
    }
    let long = names::safe(&format!("{}.tar", "\u{65e5}".repeat(150)));
    assert!(long.len() <= 200 && long.ends_with("\u{65e5}.tar"));
    for name in ["a.pdf", "A.PNG", "b.tar.gz", "c.docx"] {
        assert!(names::harmless(name), "{name}");
    }
    for name in ["a.exe", "a.pdf.exe", "a.docm", "a.html", "a.svg", "a", "a.", "a.js", "a.command", "a. txt", "a.iso"] {
        assert!(!names::harmless(name), "{name}");
    }
}

#[test]
fn the_list_is_read_as_it_was_written() {
    let b = book();
    let old = r#"[{"name":"a.txt","path":"/x/a.txt","from":"https://a.test/a.txt","at":5,"size":7}]"#;
    let e = &list::entries(old)[0];
    assert_eq!((e.state, e.size, e.got, e.url.is_none()), (State::Done, Some(7), 7, true));
    assert_eq!(list::entries(old)[0].id, e.id);
    let from = Url::parse("https://me:secret@a.test/b").unwrap();
    let e = Entry { state: State::Paused, got: 3, why: "w".into(), temp: Some("t".into()), url: Some(from.clone()), page: Some(from.clone()), tag: "\"x\"".into(), ..entry("b".into(), &from) };
    b.note(&e);
    let bare = Some(list::plain(&from));
    assert_eq!(b.read()[0], Entry { url: bare.clone(), page: bare, ..e });
    // The oldest go when there are too many, but not one that is on its way.
    for i in 0..510 {
        b.note(&entry(i.to_string(), &from));
    }
    let all = b.read();
    assert_eq!((all.len(), all[0].name.as_str(), all[1].name.as_str()), (500, "b", "11"));
}

// ───────────────────────────── the page ─────────────────────────────

struct Open {
    page: crate::page::Page,
    net: Net,
    fonts: crate::font::Fonts,
}

impl Open {
    fn at(address: &str) -> Open {
        let (mut net, mut fonts) = (Net::default(), crate::font::Fonts::new());
        let page = crate::page::Page::load_live(&Url::parse(address).unwrap(), &mut net, &mut fonts, 1000.0, 800.0);
        Open { page, net, fonts }
    }

    fn ask(&mut self, code: &str) -> String {
        self.page.ask(code, &mut self.net, &mut self.fonts)
    }

    fn click(&mut self, selector: &str) {
        self.page.layout(&mut self.net, &mut self.fonts, 1000.0, 800.0);
        let at = self.ask(&format!("(function(){{var r=document.querySelector({selector:?}).getBoundingClientRect();return (r.left+r.width/2)+','+(r.top+r.height/2)}})()"));
        let (x, y) = at.split_once(',').unwrap_or_else(|| panic!("nothing is shown for {selector}: {at}"));
        let (x, y): (f32, f32) = (x.parse().unwrap(), y.parse().unwrap());
        self.page.pointer_down(&mut self.net, &mut self.fonts, x, y, 1);
        self.page.pointer_up(&mut self.net, &mut self.fonts, x, y, 1);
    }

    /// Let time pass until the page shows something, as its timers would in a window.
    fn until(&mut self, code: &str) {
        for _ in 0..1000 {
            if self.ask(&format!("String(!!({code}))")) == "true" {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
            self.page.pump(&mut self.net, &mut self.fonts, 0.0, 1000.0, 800.0);
        }
        panic!("never came: {code}; the page says {}", self.ask("document.body.textContent"));
    }

    fn says(&mut self, word: &str) {
        self.until(&format!("(document.querySelector('.e .says')||{{textContent:''}}).textContent.includes({word:?})"));
    }
}

#[test]
fn the_page_shows_files_coming_and_sees_to_them() {
    let dir = temp("page");
    keep_in(&dir);
    let whole = stuff(1_000_000);
    let s = serve(move |_, n, s| {
        say(s, &format!("200 OK\r\nContent-Type: application/x-msdownload\r\nContent-Length: {}", whole.len()), &whole[..500_000]);
        if n == 0 {
            std::thread::sleep(Duration::from_secs(20));
        }
        let _ = s.write_all(&whole[500_000..]);
    });
    let mut p = Open::at("about:downloads");
    p.until("document.querySelector('#none').textContent.includes('Nothing has been fetched')");
    let job = set_off(&s.url("%3Cb%3Esetup.exe"));
    p.says("488.3 KB of 976.6 KB");
    assert_eq!(p.ask("document.querySelector('.t b').textContent + document.querySelector('[role=progressbar]').getAttribute('aria-valuenow')"), "_b_setup.exe50");
    p.click("[data-do=pause]");
    p.says("paused");
    p.click("[data-do=go]");
    p.until("document.querySelector('[data-do=pause]')");
    p.click("[data-do=cancel]");
    p.says("cancelled");
    assert!(job.wait().state == State::Cancelled && files(&dir).is_empty());
    p.click("[data-do=again]");
    p.until("document.querySelector('[data-do=open]')");
    assert_eq!(files(&dir), ["_b_setup.exe"]);
    // A program is opened only after a question; no is what is in hand.
    p.click("[data-do=open]");
    p.until("document.querySelector('.box')");
    assert_eq!(p.ask("document.activeElement.dataset.do"), "no");
    p.click("[data-do=no]");
    assert_eq!(p.ask("String(document.querySelector('.box'))"), "null");
    p.click("[data-do=open]");
    p.click("[data-do=yes]");
    p.until("document.querySelector('#said').textContent.includes('is being opened')");
    p.click("[data-do=show]");
    // A script of the page does nothing by itself, and its yes needs a question.
    let id = book().read()[0].id.clone();
    crate::apart::unacted();
    assert_eq!(p.ask(&format!("__swish('{{\"ask\":\"forget\",\"id\":\"{id}\"}}')")), "{}");
    assert_eq!(book().read().len(), 1);
    // How files are kept.
    p.click("#asks");
    assert!(book().how().ask);
    page::CHOSEN.with(|c| *c.borrow_mut() = Some(Some(dir.join("else"))));
    p.click("#folder");
    p.until("document.querySelector('#said').textContent.includes('from now on')");
    assert_eq!(folder(), Some(dir.join("else")));
    p.click("#folder");
    p.until("document.querySelector('#said').textContent.includes('nothing on this system')");
    p.click("[data-do=forget]");
    assert!(book().read().is_empty() && files(&dir).len() == 1);
    save("x.txt", b"x", &s.at).unwrap();
    p.until("document.querySelector('.t a')");
    p.click("#clear");
    assert!(book().read().is_empty());
    // Nobody else is answered.
    let mut other = Open::at("data:text/html,<script></script>x");
    crate::apart::acted();
    assert_eq!(other.ask("String(globalThis.__swish ? __swish('{\"ask\":\"list\"}') : '{}')"), "{}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn what_a_page_wants_unasked_waits_for_the_user() {
    let dir = temp("held");
    keep_in(&dir);
    let s = serve(|head, _, s| match head.split(' ').nth(1).unwrap() {
        "/page" => say(s, "200 OK\r\nContent-Type: text/html", b"<!DOCTYPE html><title>p</title>"),
        "/bad.zip" => say(s, "500 No\r\nContent-Length: 0", b""),
        _ => say(s, &format!("200 OK\r\n{ZIP}\r\nContent-Length: 2"), b"ok"),
    });
    let told: Arc<Mutex<Vec<String>>> = Arc::default();
    let t = told.clone();
    listen(move |x| t.lock().unwrap().push(x));
    crate::apart::unacted();
    let mut net = Net { page: Some(s.url("page")), ..Net::default() };
    linked(&mut net, &s.url("one.zip"), "first");
    linked(&mut net, &s.url("two.zip"), "");
    linked(&mut net, &Url::parse("data:text/csv,a%2Cb").unwrap(), "table");
    until("the first", || book().read().iter().filter(|e| e.state == State::Done).count() == 1);
    let state = || book().read().iter().map(|e| (e.name.clone(), e.state)).collect::<Vec<_>>();
    assert!(state().contains(&("two.zip".into(), State::Held)) && state().contains(&("table.csv".into(), State::Held)), "{:?}", state());
    assert!(told.lock().unwrap().iter().any(|t| t.starts_with("127.0.0.1 wanted to fetch more files")));
    assert_eq!(files(&dir), ["first.zip"]);
    // Letting one come lets them all.
    let mut p = Open::at("about:downloads");
    p.click("[data-do=fetch]");
    until("the others", || files(&dir) == ["first.zip", "table.csv", "two.zip"] && under_way() == 0);
    assert_eq!(std::fs::read(dir.join("table.csv")).unwrap(), b"a,b");
    // What a server turns down is on the list, to be tried again.
    linked(&mut net, &s.url("bad.zip"), "");
    until("the refusal", || state().contains(&("bad.zip".into(), State::Cut)));
    assert!(book().read().last().unwrap().why.contains("the server answered 500"));
    linked(&mut net, &Url::parse("blob:https://example.test/none").unwrap(), "x");
    assert!(told.lock().unwrap().last().unwrap().starts_with("Not kept: "));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_page_led_on_to_file_after_file_gets_one() {
    let dir = temp("led");
    keep_in(&dir);
    let s = serve(|_, _, s| say(s, &format!("200 OK\r\n{ZIP}\r\nContent-Length: 2"), b"ok"));
    crate::apart::unacted();
    let page = s.url("page");
    let led = |name: &str| {
        let (url, mut net) = (s.url(name), Net::default());
        sent(&url);
        net.into = instead(&url, &net, Some(&page));
        let r = net.fetch(&url).unwrap();
        landed(&r, true).unwrap().unwrap()
    };
    assert!(!led("a.zip").coming);
    assert!(led("b.zip").coming && files(&dir) == ["a.zip"]);
    // The user goes there by themselves.
    assert!(go(&s.url("c.zip")).is_ok());
    let _ = std::fs::remove_dir_all(dir);
}
