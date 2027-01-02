//! `--visit=FILE`: load a list of addresses one after another in one process, the way somebody
//! browsing would, and report on each as a line of JSON. `bench/sites.py` reads it.

use crate::font::Fonts;
use crate::layout::{FragKind, Kind, LBox};
use crate::net::Net;
use crate::page::Page;
use crate::paint::Canvas;
use std::io::Write;
use std::time::{Duration, Instant};
use url::Url;

/// Does anything show: a word, a picture, a control?
fn shows(b: &LBox) -> bool {
    matches!(b.kind, Kind::Replaced(_)) && b.w * b.h > 0.0
        || b.lines.iter().flat_map(|l| &l.frags).any(|f| match &f.kind {
            FragKind::Text { text, .. } => !text.trim().is_empty(),
            FragKind::Atomic(a) => shows(a),
            _ => false,
        })
        || b.children.iter().any(shows)
}

/// `--wait=SECONDS --eval=CODE`: show a page the way a window does, with time passing and every change
/// laid out and painted, until the expression has had the same answer, other than nothing, for four seconds.
pub fn watch(url: &Url, code: &str, limit: Duration, size: (u32, u32)) -> (String, Canvas) {
    let (vw, vh) = (size.0 as f32, size.1 as f32);
    let (mut net, mut fonts) = (Net::default(), Fonts::new());
    let start = Instant::now();
    let mut page = Page::load_live(url, &mut net, &mut fonts, vw, vh);
    let mut canvas = Canvas::new(size.0 as usize, size.1 as usize);
    let (mut answer, mut since, mut asked) = (String::new(), Instant::now(), Instant::now());
    let mut frame = Instant::now();
    let mut stale = true;
    while start.elapsed() < limit {
        let (dirty, next) = page.pump(&mut net, &mut fonts, 0.0, vw, vh);
        let moving = page.animate(&mut net, &mut fonts);
        stale |= dirty | std::mem::take(&mut page.repaint);
        // Sixty times a second at most, like a screen.
        let due = Duration::from_millis(16).saturating_sub(frame.elapsed());
        if stale && due.is_zero() {
            frame = Instant::now();
            page.layout(&mut net, &mut fonts, vw, vh);
            page.paint(&mut canvas, &mut fonts, 0.0, 0.0);
            stale = false;
        }
        if asked.elapsed() > Duration::from_secs(1) {
            asked = Instant::now();
            let now = page.ask(code, &mut net, &mut fonts);
            if now != answer {
                (answer, since) = (now, Instant::now());
            } else if !answer.trim().is_empty() && since.elapsed() > Duration::from_secs(4) {
                break;
            }
        }
        let rest = [next, moving, stale.then_some(due)].into_iter().flatten().min().unwrap_or(Duration::from_millis(50));
        std::thread::sleep(rest.min(Duration::from_millis(50)));
    }
    (answer, canvas)
}

pub fn run(list: &str, shots: Option<&str>, size: (u32, u32)) {
    let (vw, vh) = (size.0 as f32, size.1 as f32);
    let mut net = Net::default();
    let mut fonts = Fonts::new();
    for (i, line) in list.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).enumerate() {
        let start = Instant::now();
        let asked = crate::to_url(line);
        let mut url: Url = asked.clone();
        let (mut hops, mut page);
        hops = 0;
        loop {
            if matches!(url.scheme(), "http" | "https") {
                net.warm = crate::net::prefetch(&url, false, net.sender.clone(), crate::downloads::instead(&url, &net, None));
            }
            page = Page::load_live(&url, &mut net, &mut fonts, vw, vh);
            net.warm.clear();
            page.layout(&mut net, &mut fonts, vw, vh);
            // Some sites answer with a page that sends the visitor on by script; until then it is not there.
            while page.pending_nav.is_none() && !page.root.as_ref().is_some_and(shows) && start.elapsed() < Duration::from_secs(20) {
                match page.pump(&mut net, &mut fonts, 0.0, vw, vh) {
                    (_, Some(next)) => std::thread::sleep(next.clamp(Duration::from_millis(1), Duration::from_millis(50))),
                    (_, None) => break,
                }
                page.layout(&mut net, &mut fonts, vw, vh);
            }
            match page.pending_nav.take() {
                Some((next, _)) if hops < 5 && next != url => {
                    hops += 1;
                    net.sender = Some(crate::apart::blame(&next).unwrap_or_else(|| crate::apart::asker(&page.url)));
                    url = next;
                }
                _ => break,
            }
        }
        let mut canvas = Canvas::new(size.0 as usize, size.1 as usize);
        page.paint(&mut canvas, &mut fonts, 0.0, 0.0);
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        let error = match (&page.failed, page.status) {
            (Some(e), _) => Some(e.clone()),
            (None, s) if s >= 400 => Some(format!("HTTP {s}")),
            _ if !page.root.as_ref().is_some_and(shows) => Some("blank page".to_string()),
            _ => None,
        };
        if let Some(dir) = shots {
            let _ = crate::write_png(&format!("{dir}/{i:03}.png"), &canvas);
        }
        println!("{}", serde_json::json!({ "site": line, "ms": ms.round(), "error": error, "title": page.title, "url": page.url.as_str() }));
        let _ = std::io::stdout().flush();
    }
}
