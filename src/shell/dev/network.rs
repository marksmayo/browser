//! The network pane: the requests of the page with when each was under way, chosen among by words
//! and by kind; and of one of them its headers, what was sent, what came and where the time went.

use super::*;
use crate::devtools::{body_of, curl, size_text, time_text};

/// The kinds the list can be cut down to, and the button that has the log kept.
const KINDS: [&str; 8] = ["All", "Pages", "CSS", "JS", "Images", "Fonts", "Data", "Other"];

/// What is shown of the request in hand.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum NetTab {
    Headers,
    Sent,
    Response,
    Timing,
}

const TABS: [(NetTab, &str); 4] = [(NetTab::Headers, "Headers"), (NetTab::Sent, "Sent"), (NetTab::Response, "Response"), (NetTab::Timing, "Timing")];

/// The kind of a request, as a place in `KINDS`.
fn kind_of(r: &Request) -> usize {
    match r.kind() {
        "document" => 1,
        "stylesheet" => 2,
        "script" => 3,
        "image" => 4,
        "font" => 5,
        "json" | "xml" | "text" => 6,
        _ => 7,
    }
}

/// A line of what is known of a request.
#[derive(Clone, PartialEq, Debug)]
pub(super) enum Line {
    Head(String),
    Pair(String, String),
    Text(String),
    Note(String),
    /// Where the time went: what for, from when to when, of how much in all.
    Bar(&'static str, f64, f64, f64),
}

/// JSON with each thing on a line of its own, indented; the rest of it as it was.
fn pretty(json: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(json).ok()?;
    let mut out = String::new();
    let (mut depth, mut quoted, mut escaped) = (0usize, false, false);
    let mut it = json.chars().filter(|c| *c != '\r').peekable();
    let fresh = |out: &mut String, depth: usize| {
        out.push('\n');
        out.push_str(&"  ".repeat(depth.min(40)));
    };
    while let Some(c) = it.next() {
        if quoted {
            out.push(c);
            quoted = escaped || c != '"';
            escaped = c == '\\' && !escaped;
            continue;
        }
        match c {
            '"' => {
                quoted = true;
                out.push(c);
            }
            '{' | '[' => {
                out.push(c);
                while it.peek().is_some_and(|c| c.is_whitespace()) {
                    it.next();
                }
                if it.peek().is_some_and(|n| matches!(n, '}' | ']')) {
                    out.extend(it.next());
                } else {
                    depth += 1;
                    fresh(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                fresh(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(c);
                fresh(&mut out, depth);
            }
            ':' => out.push_str(": "),
            c if c.is_whitespace() => {}
            c => out.push(c),
        }
    }
    Some(out)
}

/// A body as text, if it is one.
fn as_text(bytes: &[u8], content_type: &str) -> Option<String> {
    let said = ["text/", "json", "javascript", "xml", "urlencoded"].iter().any(|t| content_type.contains(t));
    if !said && (bytes.contains(&0) || std::str::from_utf8(bytes).is_err()) {
        return None;
    }
    let text = crate::net::decode_text(bytes, content_type);
    Some(pretty(&text).filter(|_| content_type.contains("json") || text.trim_start().starts_with(['{', '['])).unwrap_or(text))
}

fn body_lines(bytes: &[u8], content_type: &str, cols: usize, out: &mut Vec<Line>) {
    if let Some(text) = as_text(bytes, content_type) {
        let mut lines = Vec::new();
        wrap(&text, cols, 20000, &mut lines);
        return out.extend(lines.into_iter().map(Line::Text));
    }
    out.push(Line::Note(format!("{} that are not text:", size_text(bytes.len()))));
    let across = if cols >= 76 { 16 } else { 8 };
    for (i, row) in bytes.chunks(across).take(256).enumerate() {
        let hex: Vec<String> = row.iter().map(|b| format!("{b:02x}")).collect();
        let shown: String = row.iter().map(|b| if (0x20..0x7f).contains(b) { *b as char } else { '.' }).collect();
        out.push(Line::Text(format!("{:06x}  {:<w$}  {shown}", i * across, hex.join(" "), w = across * 3 - 1)));
    }
    if bytes.len() > across * 256 {
        out.push(Line::Note("\u{2026}".into()));
    }
}

fn pairs(list: &[(String, String)], none: &str, cols: usize, out: &mut Vec<Line>) {
    if list.is_empty() {
        out.push(Line::Note(none.into()));
    }
    for (k, v) in list {
        let mut lines = Vec::new();
        wrap(v, cols.saturating_sub(k.chars().count() + 2), 40, &mut lines);
        for (i, l) in lines.into_iter().enumerate() {
            out.push(Line::Pair(if i == 0 { k.clone() } else { String::new() }, l));
        }
    }
}

/// What is known of a request, as lines `cols` characters wide.
pub(super) fn request_lines(r: &Request, tab: NetTab, cols: usize) -> Vec<Line> {
    let mut out = Vec::new();
    let owned = |list: &[(&str, String)]| list.iter().map(|(k, v)| (k.to_string(), v.clone())).collect::<Vec<_>>();
    match tab {
        NetTab::Headers => {
            out.push(Line::Head("General".into()));
            let mut general = vec![("address", r.url.clone()), ("method", r.method.clone()), ("status", format!("{}{}", r.status_text(), if r.cached { " (from the cache)" } else if r.still_good { " (the server said that what the cache had is still good)" } else { "" }))];
            general.extend(r.error.iter().map(|e| ("error", e.clone())));
            general.push(("type", if r.content_type.is_empty() { "-".into() } else { r.content_type.clone() }));
            general.push(("size", size_text(r.size)));
            general.extend(r.page.iter().map(|p| ("asked by", p.clone())));
            pairs(&owned(&general), "", cols, &mut out);
            out.push(Line::Head("Response headers".into()));
            pairs(&r.got, "(none)", cols, &mut out);
            out.push(Line::Head("Request headers".into()));
            let sent: Vec<(String, String)> = r.sent.iter().map(|(k, v)| (k.to_ascii_lowercase(), v.clone())).collect();
            pairs(&sent, if r.cached { "(not sent: the cache had the answer)" } else { "(none)" }, cols, &mut out);
        }
        NetTab::Sent => {
            let query: Vec<(String, String)> = Url::parse(&r.url).map(|u| u.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect()).unwrap_or_default();
            if !query.is_empty() {
                out.push(Line::Head("In the address".into()));
                pairs(&query, "", cols, &mut out);
            }
            out.push(Line::Head("Body".into()));
            let kind = r.sent.iter().find(|h| h.0.eq_ignore_ascii_case("content-type")).map_or("", |h| h.1.as_str());
            match &r.body {
                None => out.push(Line::Note("(none)".into())),
                Some(b) if kind.starts_with("application/x-www-form-urlencoded") => {
                    let form: Vec<(String, String)> = url::form_urlencoded::parse(b).map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
                    pairs(&form, "(empty)", cols, &mut out);
                }
                Some(b) => body_lines(b, kind, cols, &mut out),
            }
        }
        NetTab::Response => match body_of(r.seq) {
            Some(b) if b.is_empty() => out.push(Line::Note("Nothing came with it.".into())),
            Some(b) => body_lines(&b, &r.content_type, cols, &mut out),
            None if r.error.is_some() => out.push(Line::Note("There was no answer.".into())),
            None => out.push(Line::Note("What came is no longer held: it was too large, or too much came after it.".into())),
        },
        NetTab::Timing => {
            out.push(Line::Bar("Waiting", 0.0, r.wait, r.ms));
            out.push(Line::Bar("Receiving", r.wait, r.ms, r.ms));
            out.push(Line::Bar("In all", 0.0, r.ms, r.ms));
            out.push(Line::Note(String::new()));
            for l in ["Waiting is the time to connect, if there was no connection yet, to send the", "request and for the server to begin its answer."] {
                out.push(Line::Note(l.into()));
            }
        }
    }
    out
}

impl Panel {
    /// The requests that are shown, as places in the list of all.
    pub(super) fn net_shown(&self) -> Vec<usize> {
        let q = self.net_filter.to_lowercase();
        let shown = |r: &Request| (self.net_kind == 0 || kind_of(r) == self.net_kind) && (q.is_empty() || r.url.to_lowercase().contains(&q) || r.method.to_lowercase() == q || r.status_text() == q);
        self.requests.iter().enumerate().filter(|(_, r)| shown(r)).map(|(i, _)| i).collect()
    }

    /// Take a request in: they stand in the order they were made.
    pub(super) fn net_hear(&mut self, r: Arc<Request>) {
        let at = self.requests.iter().rposition(|o| o.at <= r.at).map_or(0, |i| i + 1);
        self.request = self.request.map(|i| if i >= at { i + 1 } else { i });
        self.requests.insert(at, r);
    }

    /// How many requests fit in the list: over them are the bar and the names of the columns, under them the sum.
    fn net_rows(&self, g: &Geom) -> usize {
        g.rows.saturating_sub(3).max(1)
    }

    /// Up or down in the list of those shown.
    pub(super) fn net_step(&mut self, g: &Geom, down: bool) {
        let shown = self.net_shown();
        let at = self.request.and_then(|r| shown.iter().position(|&i| i == r));
        let next = match at {
            _ if shown.is_empty() => return self.request = None,
            None => 0,
            Some(i) if down => (i + 1).min(shown.len() - 1),
            Some(i) => i.saturating_sub(1),
        };
        self.request = Some(shown[next]);
        self.net_top = self.net_top.min(next).max((next + 1).saturating_sub(self.net_rows(g)));
        self.head_top = 0;
    }
}

/// What lies in the bar over the list: the filter, the kinds and whether the log is kept; each with where it begins and ends.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum NetSwitch {
    Filter,
    Kind(usize),
    Preserve,
}

pub(super) fn net_switches(fonts: &mut Fonts, ui: usize, g: &Geom) -> Vec<(NetSwitch, f32, f32)> {
    let s = g.s;
    let mut out = vec![(NetSwitch::Filter, 12.0 * s, 190.0 * s)];
    let mut x = 200.0 * s;
    for (i, name) in KINDS.iter().enumerate() {
        let w = fonts.measure(ui, 11.5 * s, name) + 14.0 * s;
        out.push((NetSwitch::Kind(i), x, x + w));
        x += w + 2.0 * s;
    }
    x += 10.0 * s;
    let w = fonts.measure(ui, 11.5 * s, "Preserve log") + 16.0 * s;
    out.push((NetSwitch::Preserve, x, x + w));
    out
}

/// Over a request in hand: what is shown of it, by place in `TABS`, and at 4 what copies it.
pub(super) fn net_tabs(fonts: &mut Fonts, ui: usize, g: &Geom) -> Vec<(usize, f32, f32)> {
    let s = g.s;
    let mut x = g.head() + 6.0 * s;
    let mut out = Vec::new();
    for (i, name) in TABS.iter().map(|t| t.1).chain(["Copy as cURL"]).enumerate() {
        let w = fonts.measure(ui, 11.5 * s, name) + 14.0 * s;
        if i == 4 {
            x = (g.w - 30.0 * s - w).max(x);
        }
        out.push((i, x, x + w));
        x += w;
    }
    out
}

impl App {
    /// A press on the network pane.
    pub(super) fn network_press(&mut self, g: Geom, x: f32, y: f32) {
        let bar = net_switches(&mut self.fonts, self.ui_font, &g);
        let tabs = net_tabs(&mut self.fonts, self.ui_font, &g);
        let Some(p) = self.tabs[self.active].dev.as_mut() else { return };
        let row = g.row_at(y, g.body).unwrap_or(0);
        let beside = p.request.is_some() && x >= g.head();
        match row {
            0 => match bar.into_iter().find(|b| x >= b.1 && x < b.2).map(|b| b.0) {
                Some(NetSwitch::Filter) => p.edit = Some(Edit { what: What::NetFilter, caret: p.net_filter.chars().count(), text: p.net_filter.clone() }),
                Some(NetSwitch::Kind(k)) => (p.net_kind, p.net_top) = (k, 0),
                Some(NetSwitch::Preserve) => p.preserve = !p.preserve,
                None => {}
            },
            // The cross at the corner of what is known of the request.
            1 if beside && x >= g.w - 28.0 * g.s => p.request = None,
            1 if beside => match tabs.into_iter().find(|t| x >= t.1 && x < t.2) {
                Some((4, ..)) => {
                    if let Some(r) = p.request.and_then(|i| p.requests.get(i)) {
                        let text = curl(r);
                        p.copy(text);
                    }
                }
                Some((i, ..)) => (p.net_tab, p.head_top) = (TABS[i].0, 0),
                None => {}
            },
            _ if beside || row < 2 || row >= g.rows.saturating_sub(1) => {}
            _ => {
                let at = p.net_shown().get(p.net_top + row - 2).copied();
                p.request = if p.request == at { None } else { at };
                p.head_top = 0;
            }
        }
    }
}

pub(super) fn draw_network(pen: &mut Pen, g: &Geom, p: &mut Panel) {
    let s = g.s;
    let pale = Color { r: 250, g: 249, b: 246, a: 255 };
    p.request = p.request.filter(|&i| i < p.requests.len());
    // The bar.
    let top = g.body + g.line;
    pen.c.fill_rect(0.0, g.body, g.w, top, PAPER);
    for (what, x0, x1) in net_switches(pen.fonts, pen.ui, g) {
        match what {
            NetSwitch::Filter => {
                let e = p.edit.as_ref().filter(|e| e.what == What::NetFilter);
                let (text, caret) = e.map_or((p.net_filter.as_str(), None), |e| (e.text.as_str(), Some(e.caret)));
                pen.field(x0, g.body + 1.0, x1, g.line - 3.0, text, caret, "Filter");
            }
            NetSwitch::Kind(k) => {
                let on = k == p.net_kind;
                if on {
                    rrect(pen.c, x0, g.body + 2.0 * s, x1, top - 2.0 * s, 3.0 * s, EMBER_TINT);
                }
                pen.label(x0 + 7.0 * s, g.body, KINDS[k], if on { TEXT } else { MUTED }, false);
            }
            NetSwitch::Preserve => pen.tick(x0, g.body, "Preserve log", p.preserve),
        }
    }
    // The list. The name takes the room the others leave.
    let x1 = if p.request.is_some() { g.head() } else { g.w };
    let mut widths: Vec<(&str, f32)> = if p.request.is_some() { vec![("Status", 58.0)] } else { vec![("Method", 64.0), ("Status", 62.0), ("Type", 90.0), ("Size", 78.0), ("Time", 70.0)] };
    let bars = p.request.is_none() && g.w > 640.0 * s;
    if bars {
        widths.push(("When", (g.w / s * 0.24).min(320.0)));
    }
    let mut cols = vec![("Name", 12.0 * s)];
    let mut x = x1 - widths.iter().map(|w| w.1).sum::<f32>() * s - 8.0 * s;
    let name_end = x;
    for (name, w) in &widths {
        cols.push((*name, x));
        x += w * s;
    }
    columns(pen, top, g.line, x1, &cols);
    let all = p.net_shown();
    let rows = p.net_rows(g);
    p.net_top = p.net_top.min(all.len().saturating_sub(rows));
    let (list, foot) = (top + g.line, g.bottom - g.line);
    let old = pen.c.set_clip(0.0, list, x1, foot);
    // The times the bars are drawn between: of all requests, shown or not, so that they stay where they are.
    let from = p.requests.iter().map(|r| r.at).reduce(f64::min).unwrap_or(0.0);
    let span = (p.requests.iter().map(|r| r.at + r.ms).fold(from, f64::max) - from).max(1.0);
    for (k, &i) in all.iter().enumerate().skip(p.net_top).take(rows + 1) {
        let r = &p.requests[i];
        let y = list + (k - p.net_top) as f32 * g.line;
        if Some(i) == p.request {
            pen.c.fill_rect(0.0, y, x1, y + g.line, EMBER_TINT);
        } else if k % 2 == 1 {
            pen.c.fill_rect(0.0, y, x1, y + g.line, pale);
        }
        let bad = r.error.is_some() || r.status >= 400;
        let clip = pen.c.set_clip(0.0, y, name_end - 8.0 * s, y + g.line);
        pen.code(12.0 * s, y, &r.name(), if bad { RED } else { TEXT });
        pen.c.restore_clip(clip);
        let cells: Vec<String> = if p.request.is_some() {
            vec![r.status_text()]
        } else {
            vec![r.method.clone(), r.status_text(), r.kind().to_string(), if r.cached { "(cache)".into() } else { size_text(r.size) }, time_text(r.ms)]
        };
        for (cell, (_, x)) in cells.iter().zip(&cols[1..]) {
            pen.code(*x, y, cell, if bad { RED } else { MUTED });
        }
        if bars {
            // Pale while it waited, dark while it came.
            let (bx, w) = (cols[6].1, x1 - cols[6].1 - 14.0 * s);
            let at = |t: f64| bx + ((t - from) / span) as f32 * w;
            let (a, b, c) = (at(r.at), at(r.at + r.wait), at(r.at + r.ms));
            let (y0, y1) = (y + g.line * 0.3, y + g.line * 0.7);
            pen.c.fill_rect(a, y0, b.max(a + 1.0), y1, if bad { Color { r: 235, g: 170, b: 170, a: 255 } } else { Color { r: 170, g: 200, b: 235, a: 255 } });
            pen.c.fill_rect(b, y0, c.max(b + 1.5 * s), y1, if bad { RED } else { BLUE });
        }
    }
    pen.c.restore_clip(old);
    pen.thumb(x1, list, foot, p.net_top, rows, all.len());
    if p.requests.is_empty() {
        pen.label(12.0 * s, list + 4.0 * s, "Requests are written down from now on. Load the page again (F5) to see all of its requests.", MUTED, false);
    } else if all.is_empty() {
        pen.label(12.0 * s, list + 4.0 * s, "No request passes the filter.", MUTED, false);
    }
    // The foot: how many, and how much.
    pen.c.fill_rect(0.0, foot, x1, g.bottom, PAPER);
    pen.c.fill_rect(0.0, foot, x1, foot + 1.0, RULE);
    let mine = || all.iter().map(|&i| &p.requests[i]);
    let (bytes, failed) = (mine().map(|r| r.size).sum::<usize>(), mine().filter(|r| r.error.is_some() || r.status >= 400).count());
    let count = if all.len() == p.requests.len() { all.len().to_string() } else { format!("{} of {}", all.len(), p.requests.len()) };
    let sum = format!("{count} requests   {} in all   {}{}", size_text(bytes), time_text(if p.requests.is_empty() { 0.0 } else { span }), if failed > 0 { format!("   {failed} failed") } else { String::new() });
    pen.label(12.0 * s, foot, &sum, MUTED, false);

    // One request, looked into.
    let Some(r) = p.request.map(|i| p.requests[i].clone()) else { return };
    pen.c.fill_rect(x1, top, x1 + 1.0, g.bottom, RULE);
    pen.c.fill_rect(x1 + 1.0, top, g.w, list, PAPER);
    pen.c.fill_rect(x1 + 1.0, list - 1.0, g.w, list, RULE);
    for (i, a, b) in net_tabs(pen.fonts, pen.ui, g) {
        let on = TABS.get(i).is_some_and(|t| t.0 == p.net_tab);
        pen.label(a + 7.0 * s, top, TABS.get(i).map_or("Copy as cURL", |t| t.1), if on { TEXT } else if i == 4 { BLUE } else { MUTED }, on);
        if on {
            pen.c.fill_rect(a + 5.0 * s, list - 2.0 * s, b - 5.0 * s, list - 0.5 * s, EMBER);
        }
    }
    cross(pen.c, g.w - 16.0 * s, top + g.line / 2.0, 3.2 * s, 1.4 * s, MUTED);
    let x0 = x1 + 12.0 * s;
    let cols = (((g.w - x0 - 16.0 * s) / pen.cw) as usize).max(24);
    // What came with it may be long: it is cut into lines once.
    if p.net_lines.as_ref().is_none_or(|l| l.0 != (r.seq, p.net_tab, cols)) {
        p.net_lines = Some(((r.seq, p.net_tab, cols), request_lines(&r, p.net_tab, cols)));
    }
    let lines = &p.net_lines.as_ref().unwrap().1;
    let rows = g.rows.saturating_sub(2).max(1);
    p.head_top = p.head_top.min(lines.len().saturating_sub(rows));
    let old = pen.c.set_clip(x1 + 1.0, list, g.w, g.bottom);
    // A picture is shown as one.
    if p.net_tab == NetTab::Response && r.kind() == "image" {
        if p.net_picture.as_ref().is_none_or(|n| n.0 != r.seq) {
            p.net_picture = Some((r.seq, body_of(r.seq).and_then(|b| crate::page::decode_image(&b))));
        }
        if let Some((_, Some(img))) = &p.net_picture {
            let (room_w, room_h) = (g.w - x0 - 16.0 * s, g.bottom - list - g.line - 12.0 * s);
            let (w, h) = (img.w as f32 / img.density, img.h as f32 / img.density);
            let k = (room_w / w).min(room_h / h).min(s);
            pen.label(x0, list, &format!("{w} \u{d7} {h}, {}", size_text(r.size)), MUTED, false);
            if k > 0.0 {
                let y = list + g.line + 2.0 * s;
                pen.c.fill_rect(x0, y, x0 + w * k, y + h * k, PAPER);
                pen.c.image(img, x0, y, w * k, h * k);
            }
            return pen.c.restore_clip(old);
        }
    }
    for (i, l) in lines.iter().skip(p.head_top).take(rows + 1).enumerate() {
        let y = list + i as f32 * g.line;
        match l {
            Line::Head(t) => {
                pen.c.fill_rect(x1 + 1.0, y, g.w, y + g.line, PAPER);
                pen.label(x0, y, t, TEXT, true);
            }
            Line::Pair(k, v) => {
                let mut x = x0;
                if k.is_empty() {
                    x += 2.0 * pen.cw;
                } else {
                    x += pen.code(x, y, k, BROWN);
                    x += pen.code(x, y, ": ", MUTED);
                }
                pen.code(x, y, v, TEXT);
            }
            Line::Text(t) => drop(pen.code(x0, y, t, TEXT)),
            Line::Note(t) => drop(pen.label(x0, y, t, MUTED, false)),
            Line::Bar(name, a, b, of) => {
                pen.label(x0, y, name, MUTED, false);
                let (bx, end) = (x0 + 76.0 * s, g.w - 90.0 * s);
                let at = |t: f64| bx + (t / of.max(0.001)) as f32 * (end - bx).max(1.0);
                let ink = if *name == "Waiting" { Color { r: 170, g: 200, b: 235, a: 255 } } else if *name == "Receiving" { BLUE } else { FAINT };
                pen.c.fill_rect(at(*a), y + g.line * 0.3, at(*b).max(at(*a) + 1.0), y + g.line * 0.7, ink);
                pen.code(end + 10.0 * s, y, &time_text(b - a), TEXT);
            }
        }
    }
    pen.c.restore_clip(old);
    pen.thumb(g.w, list, g.bottom, p.head_top, rows, lines.len());
}

#[cfg(test)]
mod tests {
    use super::super::tests::*;
    use super::*;

    fn request(url: &str, kind: &str) -> Request {
        Request { seq: u64::MAX, page: None, url: url.into(), method: "GET".into(), status: 200, content_type: kind.into(), size: 0, ms: 10.0, at: 0.0, wait: 4.0, sent: Vec::new(), got: Vec::new(), body: None, error: None, cached: false, still_good: false }
    }

    #[test]
    fn json_is_set_out_and_what_is_no_text_shows_as_bytes() {
        assert_eq!(pretty("{\"a\":[1,{\"b\" : \"x,{\\\"\"}],\"c\":{ },\"d\":[]}").unwrap(), "{\n  \"a\": [\n    1,\n    {\n      \"b\": \"x,{\\\"\"\n    }\n  ],\n  \"c\": {},\n  \"d\": []\n}");
        assert_eq!(pretty("{\"a\":"), None);
        let mut out = Vec::new();
        body_lines(b"\0PNG\xff", "image/png", 60, &mut out);
        assert_eq!(out[1], Line::Text("000000  00 50 4e 47 ff           .PNG.".into()));
    }

    #[test]
    fn a_request_is_told_as_a_command_for_curl() {
        let mut r = request("https://a.example/x?q='1'", "");
        r.sent = vec![("Accept".into(), "*/*".into()), ("Accept-Encoding".into(), "br".into())];
        assert_eq!(curl(&r), "curl 'https://a.example/x?q='\\''1'\\''' \\\n  -H 'Accept: */*' \\\n  --compressed");
        r.sent.clear();
        (r.method, r.body) = ("PUT".into(), Some(b"it's"[..].into()));
        assert_eq!(curl(&r), "curl 'https://a.example/x?q='\\''1'\\''' -X 'PUT' \\\n  --data-raw 'it'\\''s' \\\n  --compressed");
        (r.method, r.body) = ("POST".into(), Some([b'a', 0, 255][..].into()));
        assert!(curl(&r).contains("?q='\\''1'\\''' \\\n  --data-raw $'a\\x00\\xff'"), "{}", curl(&r));
    }

    #[test]
    fn requests_are_chosen_among_and_looked_into() {
        crate::devtools::watch_all();
        let mut app = living_at(served("<!DOCTYPE html><title>Net</title><script>fetch('/api?q=a%20b', { method: 'POST', body: '{\"n\":[1,2]}', headers: { 'Content-Type': 'application/json' } }).then((r) => r.text()).then((t) => console.log(t))</script>"));
        named(&mut app, NamedKey::F12);
        let g = show(&mut app, Pane::Network);
        for _ in 0..200 {
            if panel(&app).requests.len() == 2 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            app.dev_wait();
        }
        let p = panel(&app);
        assert_eq!(p.requests.iter().map(|r| (r.method.as_str(), kind_of(r))).collect::<Vec<_>>(), [("GET", 1), ("POST", 6)]);
        assert!(p.requests[1].at >= p.requests[0].at && p.requests.iter().all(|r| r.wait > 0.0 && r.wait <= r.ms), "{:?}", p.requests);
        app.render(900, 700);
        // By kind, and by words of the address.
        let switch = |app: &mut App, which: NetSwitch| {
            let at = net_switches(&mut app.fonts, app.ui_font, &g).into_iter().find(|b| b.0 == which).unwrap();
            press(app, at.1 + 6.0, g.body + 0.5 * g.line);
        };
        switch(&mut app, NetSwitch::Kind(6));
        assert_eq!(panel(&app).net_shown(), [1]);
        switch(&mut app, NetSwitch::Kind(0));
        switch(&mut app, NetSwitch::Filter);
        typed(&mut app, "API");
        assert_eq!(panel(&app).net_shown(), [1]);
        app.render(900, 700);
        named(&mut app, NamedKey::Enter);
        // The first row is now the second request.
        press(&mut app, 40.0, g.body + 2.5 * g.line);
        assert_eq!(panel(&app).request, Some(1));
        let r = panel(&app).requests[1].clone();
        let lines = |tab| request_lines(&r, tab, 60);
        assert!(lines(NetTab::Headers).contains(&Line::Pair("set-cookie".into(), "seen=1; Path=/other".into())), "{:?}", lines(NetTab::Headers));
        assert_eq!(lines(NetTab::Sent), [Line::Head("In the address".into()), Line::Pair("q".into(), "a b".into()), Line::Head("Body".into())].into_iter().chain(["{", "  \"n\": [", "    1,", "    2", "  ]", "}"].map(|t| Line::Text(t.into()))).collect::<Vec<_>>());
        assert_eq!(lines(NetTab::Response), lines(NetTab::Sent)[3..]);
        assert!(matches!(lines(NetTab::Timing)[0], Line::Bar("Waiting", 0.0, w, all) if w <= all));
        for i in 0..4 {
            let at = net_tabs(&mut app.fonts, app.ui_font, &g)[i];
            press(&mut app, at.1 + 8.0, g.body + 1.5 * g.line);
            assert_eq!(panel(&app).net_tab, TABS[i].0);
            app.render(900, 700);
        }
        let at = net_tabs(&mut app.fonts, app.ui_font, &g)[4];
        press(&mut app, at.1 + 8.0, g.body + 1.5 * g.line);
        let said = panel(&app).copied.clone().unwrap();
        assert!(said.starts_with("curl 'http://127.0.0.1:") && said.contains("--data-raw '{\"n\":[1,2]}'"), "{said}");
        // The button in the bar empties the list.
        let [_, _, clear] = g.buttons();
        press(&mut app, clear.0, clear.1);
        assert!(panel(&app).requests.is_empty());
        app.render(900, 700);
    }

    #[test]
    fn requests_stand_in_the_order_they_were_made() {
        let mut app = window("<!DOCTYPE html><p>text</p>");
        named(&mut app, NamedKey::F12);
        app.dev_wait();
        let p = app.tabs[0].dev.as_mut().unwrap();
        p.requests.clear();
        for (url, at) in [("http://a.example/1", 5.0), ("http://a.example/2", 9.0)] {
            p.net_hear(Arc::new(Request { at, ..request(url, "") }));
        }
        p.request = Some(1);
        // One that took longer, but was made before them.
        p.net_hear(Arc::new(Request { at: 1.0, ..request("http://a.example/0", "") }));
        assert_eq!(p.requests.iter().map(|r| r.at).collect::<Vec<_>>(), [1.0, 5.0, 9.0]);
        assert_eq!(p.request, Some(2), "the one in hand is still the same");
    }
}
