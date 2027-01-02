//! Form controls: their current values, value sanitization and constraint validation.
//!
//! A control's value starts as its `value` attribute and is then whatever a script (or the user)
//! last set; that live value is kept in `Dom::values`. Validation here backs both the
//! `validity` object scripts see and the `:valid` / `:invalid` / `:in-range` selectors.

use crate::dates::{self, days_in_month};
use crate::dom::{Dom, Element, NodeData, NodeId};

pub const VALUE_MISSING: u32 = 1;
pub const TYPE_MISMATCH: u32 = 2;
pub const PATTERN_MISMATCH: u32 = 4;
pub const TOO_LONG: u32 = 8;
pub const RANGE_UNDERFLOW: u32 = 16;
pub const RANGE_OVERFLOW: u32 = 32;
pub const STEP_MISMATCH: u32 = 64;
pub const BAD_INPUT: u32 = 128;
pub const CUSTOM_ERROR: u32 = 256;
pub const TOO_SHORT: u32 = 512;

/// The input type an element behaves as: its `type` attribute if known, else `text`.
pub fn input_type(e: &Element) -> String {
    const KNOWN: &[&str] = &[
        "hidden", "text", "search", "tel", "url", "email", "password", "date", "month", "week", "time", "datetime-local", "number",
        "range", "color", "checkbox", "radio", "file", "submit", "image", "reset", "button",
    ];
    let t = e.attr("type").unwrap_or("").trim().to_ascii_lowercase();
    if KNOWN.contains(&t.as_str()) { t } else { "text".to_string() }
}

fn digits(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(|b| b.is_ascii_digit())
}

/// The year a text names, if it is one that dates reach to.
fn year(y: &str) -> Option<u32> {
    y.parse().ok().filter(|v| y.len() >= 4 && y.bytes().all(|b| b.is_ascii_digit()) && (1..=dates::LAST_YEAR).contains(v))
}

fn valid_month(s: &str) -> bool {
    let Some((y, m)) = s.split_once('-') else { return false };
    let most = if year(y) == Some(dates::LAST_YEAR) { 9 } else { 12 };
    year(y).is_some() && digits(m, 2) && (1..=most).contains(&m.parse::<u32>().unwrap_or(0))
}

fn valid_date(s: &str) -> bool {
    let Some((ym, d)) = s.rsplit_once('-') else { return false };
    if !valid_month(ym) || !digits(d, 2) {
        return false;
    }
    let (y, m) = ym.split_once('-').unwrap();
    let most = if (y.parse(), m) == (Ok(dates::LAST_YEAR), "09") { 13 } else { days_in_month(y.parse().unwrap_or(1), m.parse().unwrap_or(1)) };
    (1..=most).contains(&d.parse::<u32>().unwrap_or(0))
}

fn valid_time(s: &str) -> bool {
    let (hm, frac) = match s.split_once('.') {
        Some((a, f)) => (a, Some(f)),
        None => (s, None),
    };
    if frac.is_some_and(|f| f.is_empty() || f.len() > 3 || !f.bytes().all(|b| b.is_ascii_digit())) {
        return false;
    }
    let parts: Vec<&str> = hm.split(':').collect();
    if !(2..=3).contains(&parts.len()) || (frac.is_some() && parts.len() != 3) || !parts.iter().all(|p| digits(p, 2)) {
        return false;
    }
    let n = |i: usize| parts[i].parse::<u32>().unwrap_or(99);
    n(0) < 24 && n(1) < 60 && (parts.len() < 3 || n(2) < 60)
}

fn valid_week(s: &str) -> bool {
    let Some((y, w)) = s.split_once("-W") else { return false };
    year(y).is_some_and(|y| digits(w, 2) && (1..=dates::weeks_in(y as i64)).contains(&w.parse::<u32>().unwrap_or(0)))
}

/// A valid floating-point number as HTML defines it (no leading `+`, no trailing dot, finite).
pub fn parse_number(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    let mut i = usize::from(b.first() == Some(&b'-'));
    let int_start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let mut seen = i > int_start;
    if b.get(i) == Some(&b'.') {
        let frac = i + 1;
        i = frac;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == frac {
            return None;
        }
        seen = true;
    }
    if !seen {
        return None;
    }
    if matches!(b.get(i), Some(b'e') | Some(b'E')) {
        i += 1;
        if matches!(b.get(i), Some(b'-') | Some(b'+')) {
            i += 1;
        }
        let exp = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == exp {
            return None;
        }
    }
    if i != b.len() {
        return None;
    }
    s.parse::<f64>().ok().filter(|v| v.is_finite())
}

pub fn format_number(v: f64) -> String {
    if v == v.trunc() && v.abs() < 1e15 { format!("{}", v as i64) } else { format!("{v}") }
}

/// Clean a value up the way its input type requires: a control never holds a value its type cannot represent.
/// An address with its domain as the network has it: `a@bücher.example` is `a@xn--bcher-kva.example`.
fn in_ascii(address: &str) -> String {
    match address.split_once('@') {
        Some((who, place)) if !place.is_ascii() => match url::Host::parse(place) {
            Ok(url::Host::Domain(d)) => format!("{who}@{d}"),
            _ => address.to_string(),
        },
        _ => address.to_string(),
    }
}

pub fn sanitize(e: &Element, value: &str) -> String {
    let no_breaks = |v: &str| v.replace(['\n', '\r'], "");
    match input_type(e).as_str() {
        "text" | "search" | "tel" | "password" => no_breaks(value),
        "url" => no_breaks(value).trim().to_string(),
        "email" => {
            let v = no_breaks(value);
            if e.attr("multiple").is_some() { v.split(',').map(|p| in_ascii(p.trim())).collect::<Vec<_>>().join(",") } else { in_ascii(v.trim()) }
        }
        "date" => if valid_date(value) { value.to_string() } else { String::new() },
        "month" => if valid_month(value) { value.to_string() } else { String::new() },
        "week" => if valid_week(value) { value.to_string() } else { String::new() },
        "time" => if valid_time(value) { value.to_string() } else { String::new() },
        "datetime-local" => {
            let v = value.replace(' ', "T");
            match v.split_once('T') {
                Some((d, t)) if valid_date(d) && valid_time(t) => {
                    let v = dates::text("datetime-local", dates::number("datetime-local", &v).unwrap_or(0.0));
                    if v.contains('.') { v.trim_end_matches('0').to_string() } else { v }
                }
                _ => String::new(),
            }
        }
        "number" => if parse_number(value).is_some() { value.to_string() } else { String::new() },
        "range" => {
            let attr = |n: &str, d: f64| e.attr(n).and_then(parse_number).unwrap_or(d);
            let (min, max) = (attr("min", 0.0), attr("max", 100.0));
            let default = if max < min { min } else { min + (max - min) / 2.0 };
            let mut v = parse_number(value).unwrap_or(default);
            if v < min {
                v = min;
            }
            if v > max && max >= min {
                v = max;
            }
            // Snap to the nearest step.
            if let Some(step) = dates::step(e) {
                // Fifteen digits, so that 0.1 three times is 0.3.
                let snapped = format!("{:.14e}", min + ((v - min) / step).round() * step).parse().unwrap_or(v);
                v = if snapped > max && max >= min { snapped - step } else { snapped };
            }
            format_number(v)
        }
        "color" => {
            // Any colour of CSS will do, but one that cannot be seen or is whatever the text has.
            let said = crate::css::tokenize(value.trim());
            match &said[..] {
                [one] => crate::css::parse_color(one).flatten().map(|c| if c.a == 0 { crate::css::Color::BLACK } else { c }),
                _ => None,
            }
            .map_or("#000000".to_string(), |c| format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b))
        }
        _ => value.to_string(),
    }
}

/// The current value of a control.
pub fn value(dom: &Dom, n: NodeId) -> String {
    let Some(e) = dom.element(n) else { return String::new() };
    match e.tag.as_str() {
        "textarea" => dom.values.get(&n).cloned().unwrap_or_else(|| dom.text_content(n)),
        "select" => {
            let chosen = chosen(dom, n);
            chosen.map(|o| option_value(dom, o)).unwrap_or_default()
        }
        // Only the name of the first file, as if it were kept in a place of this name.
        "input" if input_type(e) == "file" => dom.files.get(&n).and_then(|f| f.first()).map_or(String::new(), |f| format!("C:\\fakepath\\{}", f.name)),
        _ => {
            let kind = input_type(e);
            match dom.values.get(&n) {
                Some(v) => sanitize(e, v),
                None if matches!(kind.as_str(), "checkbox" | "radio") => e.attr("value").unwrap_or("on").to_string(),
                None => sanitize(e, e.attr("value").unwrap_or("")),
            }
        }
    }
}

/// How far along a slider stands, from 0 to 1.
pub fn along(dom: &Dom, n: NodeId) -> f32 {
    let (min, max) = ends(dom, n);
    let now = parse_number(&value(dom, n)).unwrap_or(min);
    if max > min { ((now - min) / (max - min)) as f32 } else { 0.0 }
}

/// The least and the greatest value of a slider.
pub fn ends(dom: &Dom, n: NodeId) -> (f64, f64) {
    let attr = |a: &str, d: f64| dom.element(n).and_then(|e| e.attr(a)).and_then(parse_number).unwrap_or(d);
    (attr("min", 0.0), attr("max", 100.0))
}

/// The `<datalist>` of an input, if it names one and is of a type that has use for it.
pub fn list(dom: &Dom, n: NodeId) -> Option<NodeId> {
    let e = dom.element(n).filter(|e| e.tag == "input" && !matches!(input_type(e).as_str(), "hidden" | "password" | "checkbox" | "radio" | "file" | "submit" | "image" | "reset" | "button"))?;
    let id = e.attr("list").filter(|id| !id.is_empty())?;
    dom.by_name(dom.top(n), id, false).filter(|&l| dom.tag(l) == "datalist")
}

/// What the list of an input suggests: values its type can hold, and what they are called if that is something else.
pub fn suggestions(dom: &Dom, n: NodeId) -> Vec<(String, String)> {
    let (Some(l), Some(e)) = (list(dom, n), dom.element(n)) else { return Vec::new() };
    let able = |&o: &NodeId| dom.element(o).is_some_and(|e| e.attr("disabled").is_none());
    options(dom, l).into_iter().filter(able).filter_map(|o| {
        let (v, name) = (option_value(dom, o), label(dom, o));
        let holds = !v.is_empty() && (input_type(e) == "color" || sanitize(e, &v) == v);
        holds.then(|| (v.clone(), if name == v { String::new() } else { name }))
    }).collect()
}

/// Where on a slider its list makes marks, each from 0 to 1.
pub fn marks(dom: &Dom, n: NodeId) -> Vec<f32> {
    let (min, max) = ends(dom, n);
    suggestions(dom, n).iter().filter_map(|s| parse_number(&s.0)).filter(|v| max > min && (min..=max).contains(v)).map(|v| ((v - min) / (max - min)) as f32).collect()
}

/// The options of a `<select>`.
pub fn options(dom: &Dom, select: NodeId) -> Vec<NodeId> {
    dom.descendants(select).into_iter().filter(|&o| dom.tag(o) == "option").collect()
}

/// What an option is called.
pub fn label(dom: &Dom, option: NodeId) -> String {
    let own = dom.element(option).and_then(|e| e.attr("label")).filter(|l| !l.is_empty());
    own.map(str::to_string).unwrap_or_else(|| dom.text_content(option).split_whitespace().collect::<Vec<_>>().join(" "))
}

/// How many rows a `<select>` shows, if it shows its options in the page rather than one at a time.
pub fn rows(dom: &Dom, select: NodeId) -> Option<usize> {
    let e = dom.element(select)?;
    let size = e.attr("size").and_then(|s| s.trim().parse().ok()).filter(|&n: &usize| n > 0);
    Some(size.unwrap_or(if e.attr("multiple").is_some() { 4 } else { 1 })).filter(|&n| n > 1)
}

/// The first selected option of a `<select>`.
pub fn chosen(dom: &Dom, select: NodeId) -> Option<NodeId> {
    let options = options(dom, select);
    let on = |&o: &NodeId| dom.element(o).is_some_and(|e| e.checked.unwrap_or(e.attr("selected").is_some()));
    if dom.element(select)?.attr("multiple").is_some() {
        return options.iter().copied().find(on);
    }
    // Of several marked options in a list that takes one, the last counts.
    let last = options.iter().copied().rev().find(on);
    if last.is_some() || rows(dom, select).is_some() {
        return last;
    }
    options.iter().copied().find(|&o| dom.element(o).is_some_and(|e| e.attr("disabled").is_none())).or(options.first().copied())
}

/// Is this option selected?
pub fn selected(dom: &Dom, option: NodeId) -> bool {
    let Some(e) = dom.element(option) else { return false };
    match dom.closest(option, "select") {
        Some(s) if dom.element(s).is_some_and(|s| s.attr("multiple").is_none()) => chosen(dom, s) == Some(option),
        _ => e.checked.unwrap_or(e.attr("selected").is_some()),
    }
}

/// Select or deselect an option; a list that takes one drops the others.
pub fn select(dom: &mut Dom, option: NodeId, on: bool) {
    if let Some(s) = dom.closest(option, "select").filter(|&s| on && dom.element(s).is_some_and(|s| s.attr("multiple").is_none())) {
        for o in options(dom, s) {
            if let NodeData::Element(e) = &mut dom.nodes[o].data {
                e.checked = Some(false);
            }
        }
    }
    if let NodeData::Element(e) = &mut dom.nodes[option].data {
        e.checked = Some(on);
    }
}

/// Is this a control the user types text into? Into a date it is typed by its parts (see `fields`).
pub fn is_text_field(e: &Element) -> bool {
    match e.tag.as_str() {
        "textarea" => true,
        "input" => matches!(input_type(e).as_str(), "text" | "search" | "tel" | "url" | "email" | "password" | "number"),
        _ => false,
    }
}

/// What is in a text field as typed, before it is held to what its type allows.
pub fn raw(dom: &Dom, n: NodeId) -> String {
    match (dom.values.get(&n), dom.element(n)) {
        (Some(v), _) => v.clone(),
        (None, Some(e)) if e.tag == "input" && input_type(e) != "number" => e.attr("value").unwrap_or("").to_string(),
        _ => value(dom, n),
    }
}

/// The form a control belongs to: the one its `form` attribute names, else the one it is inside.
pub fn owner(dom: &Dom, n: NodeId) -> Option<NodeId> {
    if let Some(id) = dom.element(n).and_then(|e| e.attr("form")) {
        return dom.descendants(dom.tree_root(n)).into_iter().find(|&f| dom.element(f).is_some_and(|e| e.tag == "form" && e.id.as_deref() == Some(id)));
    }
    dom.nodes[n].parent.and_then(|p| dom.closest(p, "form"))
}

/// The controls that belong to a form.
pub fn controls(dom: &Dom, form: NodeId) -> Vec<NodeId> {
    let control = |&n: &NodeId| matches!(dom.tag(n), "input" | "button" | "select" | "textarea") || dom.internals.contains_key(&n);
    dom.descendants(dom.tree_root(form)).into_iter().filter(control).filter(|&n| owner(dom, n) == Some(form)).collect()
}

/// Is a control switched off, by itself or by a fieldset around it?
pub fn disabled(dom: &Dom, n: NodeId) -> bool {
    let Some(e) = dom.element(n) else { return false };
    if !matches!(e.tag.as_str(), "input" | "button" | "select" | "textarea") {
        return false;
    }
    e.attr("disabled").is_some() || fenced(dom, n)
}

/// Is this inside a disabled fieldset? What is in the fieldset's first legend is not switched off with it.
fn fenced(dom: &Dom, n: NodeId) -> bool {
    let (mut from, mut p) = (n, dom.nodes[n].parent);
    while let Some(a) = p {
        if dom.element(a).is_some_and(|e| e.tag == "fieldset" && e.attr("disabled").is_some()) {
            let legend = dom.nodes[a].children.iter().copied().find(|&c| dom.tag(c) == "legend");
            if legend != Some(from) {
                return true;
            }
        }
        (from, p) = (a, dom.nodes[a].parent);
    }
    false
}

/// The radio buttons of which one is chosen: those of the same name in the same form, this one among them.
pub fn radio_group(dom: &Dom, n: NodeId) -> Vec<NodeId> {
    let Some(name) = dom.element(n).and_then(|e| e.attr("name")).filter(|v| !v.is_empty()) else { return vec![n] };
    let form = owner(dom, n);
    let radio = |&r: &NodeId| dom.element(r).is_some_and(|e| e.tag == "input" && e.attr("name") == Some(name) && input_type(e) == "radio") && owner(dom, r) == form;
    let root = dom.tree_root(n);
    [root].into_iter().chain(dom.descendants(root)).filter(radio).collect()
}

/// Tick a box or a radio button, or not. Of radio buttons one is ticked at a time.
pub fn check(dom: &mut Dom, n: NodeId, on: bool) {
    let others = if on && dom.element(n).is_some_and(|e| e.tag == "input" && input_type(e) == "radio") { radio_group(dom, n) } else { Vec::new() };
    for o in others.into_iter().filter(|&o| o != n).collect::<Vec<_>>() {
        if let NodeData::Element(e) = &mut dom.nodes[o].data {
            e.checked = Some(false);
        }
    }
    if let NodeData::Element(e) = &mut dom.nodes[n].data {
        e.checked = Some(on);
    }
}

/// A radio button came into a group, by where it was put or by what it is now called: ticked, it puts out the others.
/// (Not in a tree of no document and no form, as in Chrome.)
pub fn joined(dom: &mut Dom, n: NodeId) {
    let ticked = dom.element(n).is_some_and(|e| e.tag == "input" && e.checked.unwrap_or(e.attr("checked").is_some()) && input_type(e) == "radio");
    if ticked && (owner(dom, n).is_some() || dom.top(n) == Dom::ROOT) {
        check(dom, n, true);
    }
}

/// An input became one of another type (HTML, 4.10.5): what it held goes into its attribute, is
/// held to what the new type allows, or is gone. `was` is the type and the value it had.
pub fn turned(dom: &mut Dom, n: NodeId, was: (String, String)) {
    let Some(now) = dom.element(n).map(input_type).filter(|t| *t != was.0) else { return };
    let plain = |t: &str| matches!(t, "hidden" | "submit" | "image" | "reset" | "button" | "checkbox" | "radio");
    if was.0 == "file" || now == "file" || plain(&was.0) {
        dom.untyped(n);
        dom.values.remove(&n);
    } else if plain(&now) {
        dom.untyped(n);
        dom.values.remove(&n);
        if let (NodeData::Element(e), false) = (&mut dom.nodes[n].data, was.1.is_empty()) {
            e.attrs.retain(|(k, _)| k != "value");
            e.attrs.push(("value".into(), was.1));
            e.refresh();
        }
    } else if dom.values.contains_key(&n) {
        dom.parts.remove(&n);
        let held = value(dom, n);
        dom.values.insert(n, held);
    }
    joined(dom, n);
}

/// What goes under a name: text, or a file, of which there may be none.
enum Sent {
    Text(String),
    File(Option<std::rc::Rc<crate::files::Picked>>),
}

/// The names and values a form sends. Of a file it is the name, where its contents have no place.
pub fn entries(dom: &Dom, form: NodeId, submitter: Option<NodeId>) -> Vec<(String, String)> {
    let plain = |s| match s {
        Sent::Text(t) => t,
        Sent::File(f) => f.map_or(String::new(), |f| f.name.clone()),
    };
    gather(dom, form, submitter).into_iter().map(|(k, v)| (k, plain(v))).collect()
}

fn gather(dom: &Dom, form: NodeId, submitter: Option<NodeId>) -> Vec<(String, Sent)> {
    let mut out = Vec::new();
    for n in controls(dom, form) {
        let Some(e) = dom.element(n) else { continue };
        // A custom element sends what it has said it sends.
        if let Some(own) = dom.internals.get(&n) {
            if e.attr("disabled").is_none() {
                out.extend(own.iter().cloned().map(|(k, v)| (k, Sent::Text(v))));
            }
            continue;
        }
        let kind = if e.tag == "input" { input_type(e) } else { e.tag.clone() };
        let name = e.attr("name").unwrap_or("").to_string();
        if disabled(dom, n) || dom.nodes[n].parent.is_some_and(|p| dom.closest(p, "datalist").is_some()) {
            continue;
        }
        match kind.as_str() {
            "image" if submitter == Some(n) => {
                let dot = if name.is_empty() { String::new() } else { format!("{name}.") };
                out.push((format!("{dot}x"), Sent::Text("0".into())));
                out.push((format!("{dot}y"), Sent::Text("0".into())));
            }
            "submit" | "button" | "reset" | "image" if submitter != Some(n) => {}
            _ if name.is_empty() => {}
            "submit" | "button" => out.push((name, Sent::Text(e.attr("value").unwrap_or("").to_string()))),
            "checkbox" | "radio" if !e.checked.unwrap_or(e.attr("checked").is_some()) => {}
            "file" => match dom.files.get(&n).filter(|f| !f.is_empty()) {
                Some(files) => out.extend(files.iter().map(|f| (name.clone(), Sent::File(Some(f.clone()))))),
                None => out.push((name, Sent::File(None))),
            },
            "select" => {
                for o in options(dom, n) {
                    if selected(dom, o) && dom.element(o).is_some_and(|e| e.attr("disabled").is_none()) {
                        out.push((name.clone(), Sent::Text(option_value(dom, o))));
                    }
                }
            }
            _ => out.push((name, Sent::Text(value(dom, n).replace("\r\n", "\n").replace('\n', "\r\n")))),
        }
    }
    out
}

/// What stands between the parts of a form that is sent in parts: nothing that is in them.
fn boundary() -> String {
    let mut bytes = [0u8; 16];
    let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes);
    let letters = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789AB";
    "----WebKitFormBoundary".chars().chain(bytes.iter().map(|b| letters[*b as usize % 64] as char)).collect()
}

/// What following a link or sending a form asks for: an address and, for POST, a content type and body.
pub type Request = (url::Url, Option<(String, Vec<u8>)>);

/// What a form is to send in place of what its controls hold, where a script had a say in it: names
/// and values, and for `multipart/form-data` the whole of it, with its type.
pub struct Given {
    pub pairs: Vec<(String, String)>,
    pub whole: Option<(String, Vec<u8>)>,
}

/// The request that submitting a form makes. `None` if the form does not go anywhere.
pub fn submission(dom: &Dom, form: NodeId, submitter: Option<NodeId>, base: &url::Url) -> Option<Request> {
    submission_of(dom, form, submitter, base, None)
}

pub fn submission_of(dom: &Dom, form: NodeId, submitter: Option<NodeId>, base: &url::Url, given: Option<Given>) -> Option<Request> {
    let own = |over: &str, name: &str| {
        submitter.and_then(|s| dom.element(s)).and_then(|e| e.attr(over)).or_else(|| dom.element(form)?.attr(name)).unwrap_or("").trim().to_string()
    };
    let method = own("formmethod", "method").to_ascii_lowercase();
    if method == "dialog" {
        return None;
    }
    let mut url = base.join(&own("formaction", "action")).ok()?;
    let (list, whole) = given.map_or_else(|| (entries(dom, form, submitter), None), |g| (g.pairs, g.whole));
    if !matches!(url.scheme(), "http" | "https" | "file" | "data") {
        return None;
    }
    if method != "post" {
        url.set_query(None);
        url.query_pairs_mut().extend_pairs(&list);
        return Some((url, None));
    }
    Some((url, Some(match own("formenctype", "enctype").to_ascii_lowercase().as_str() {
        "multipart/form-data" if whole.is_some() => whole?,
        "multipart/form-data" => {
            let mark = boundary();
            let safe = |s: &str| s.replace('"', "%22").replace('\r', "%0D").replace('\n', "%0A");
            let mut body = Vec::new();
            for (k, v) in gather(dom, form, submitter) {
                body.extend(format!("--{mark}\r\nContent-Disposition: form-data; name=\"{}\"", safe(&k)).into_bytes());
                match v {
                    Sent::Text(v) => body.extend(format!("\r\n\r\n{v}").into_bytes()),
                    Sent::File(f) => {
                        let (name, kind) = f.as_ref().map_or(("", ""), |f| (&f.name, &f.kind));
                        body.extend(format!("; filename=\"{}\"\r\nContent-Type: {}\r\n\r\n", safe(name), if kind.is_empty() { "application/octet-stream" } else { kind }).into_bytes());
                        // Without a file that is no longer as it was the form would say something else than it shows.
                        body.extend(f.map_or(Some(Vec::new()), |f| f.read(0, f.size))?);
                    }
                }
                body.extend(b"\r\n");
            }
            body.extend(format!("--{mark}--\r\n").into_bytes());
            (format!("multipart/form-data; boundary={mark}"), body)
        }
        "text/plain" => ("text/plain".into(), list.iter().map(|(k, v)| format!("{k}={v}\r\n")).collect::<String>().into_bytes()),
        _ => ("application/x-www-form-urlencoded".into(), url::form_urlencoded::Serializer::new(String::new()).extend_pairs(&list).finish().into_bytes()),
    })))
}

/// Put a form's controls back as the document has them.
pub fn reset(dom: &mut Dom, form: NodeId) {
    for n in controls(dom, form) {
        dom.untyped(n);
        dom.values.remove(&n);
        let options = if dom.tag(n) == "select" { options(dom, n) } else { Vec::new() };
        for k in options.into_iter().chain([n]) {
            if let NodeData::Element(e) = &mut dom.nodes[k].data {
                e.checked = None;
            }
        }
    }
}

fn option_value(dom: &Dom, o: NodeId) -> String {
    match dom.element(o).and_then(|e| e.attr("value")) {
        Some(v) => v.to_string(),
        None => dom.text_content(o).split_whitespace().collect::<Vec<_>>().join(" "),
    }
}

pub fn valid_email(s: &str) -> bool {
    let Some((local, domain)) = s.split_once('@') else { return false };
    let atext = |c: char| c.is_ascii_alphanumeric() || ".!#$%&'*+/=?^_`{|}~-".contains(c);
    !local.is_empty()
        && local.chars().all(atext)
        && !domain.is_empty()
        && domain.split('.').all(|l| !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
}

/// Whether the control takes part in constraint validation at all.
pub fn will_validate(dom: &Dom, n: NodeId) -> bool {
    let Some(e) = dom.element(n) else { return false };
    if e.ns.is_some() || e.attr("disabled").is_some() {
        return false;
    }
    // A control inside a disabled fieldset or a datalist is barred too.
    if fenced(dom, n) || dom.nodes[n].parent.is_some_and(|p| dom.closest(p, "datalist").is_some()) {
        return false;
    }
    match e.tag.as_str() {
        "input" => !matches!(input_type(e).as_str(), "hidden" | "button" | "reset" | "image") && e.attr("readonly").is_none(),
        "textarea" => e.attr("readonly").is_none(),
        "select" => true,
        "button" => !e.attr("type").is_some_and(|t| t.eq_ignore_ascii_case("button") || t.eq_ignore_ascii_case("reset")),
        _ => false,
    }
}

/// Was something typed that is no value: letters into a number, or half a date?
fn unread(dom: &Dom, n: NodeId, kind: &str, v: &str) -> bool {
    match kind {
        "number" => v.is_empty() && !raw(dom, n).is_empty(),
        _ => dates::is_date(kind) && v.is_empty() && dom.parts.get(&n).is_some_and(dates::Parts::any),
    }
}

/// How the value falls outside `min` / `max`, if it does: the range flags.
fn range_flags(e: &Element, kind: &str, v: &str) -> u32 {
    let mut flags = 0;
    if v.is_empty() {
        return 0;
    }
    match kind {
        "number" | "range" => {
            let Some(x) = parse_number(v) else { return 0 };
            if e.attr("min").and_then(parse_number).is_some_and(|m| x < m) {
                flags |= RANGE_UNDERFLOW;
            }
            if e.attr("max").and_then(parse_number).is_some_and(|m| x > m) {
                flags |= RANGE_OVERFLOW;
            }
        }
        "date" | "month" | "week" | "time" | "datetime-local" => {
            let (Some(x), min, max) = (dates::number(kind, v), dates::limit(e, "min"), dates::limit(e, "max")) else { return 0 };
            let (under, over) = (min.is_some_and(|m| x < m), max.is_some_and(|m| x > m));
            // From a time in the evening to one in the morning is the night: only what is between is wrong.
            if kind == "time" && min.zip(max).is_some_and(|(a, b)| a > b) {
                return if under && over { RANGE_UNDERFLOW | RANGE_OVERFLOW } else { 0 };
            }
            flags |= if under { RANGE_UNDERFLOW } else { 0 } | if over { RANGE_OVERFLOW } else { 0 };
        }
        _ => {}
    }
    flags
}

/// Whether the control has a range limit (`min` or `max`) that applies to its type.
pub fn has_range(e: &Element) -> bool {
    e.tag == "input"
        && matches!(input_type(e).as_str(), "number" | "range" | "date" | "month" | "week" | "time" | "datetime-local")
        && (e.attr("min").is_some() || e.attr("max").is_some())
}

/// The validity flags of a control (0 means valid), or `None` if it is not validated.
pub fn validity(dom: &Dom, n: NodeId) -> Option<u32> {
    if will_validate(dom, n) { flaws(dom, n) } else { None }
}

/// The same whether it is validated or not: a script can ask it of a control that is switched off.
pub fn flaws(dom: &Dom, n: NodeId) -> Option<u32> {
    let e = dom.element(n).filter(|e| e.ns.is_none() && matches!(e.tag.as_str(), "input" | "textarea" | "select" | "button"))?;
    let mut flags = 0;
    if dom.custom_errors.get(&n).is_some_and(|m| !m.is_empty()) {
        flags |= CUSTOM_ERROR;
    }
    if e.tag == "button" {
        return Some(flags);
    }
    let kind = if e.tag == "input" { input_type(e) } else { e.tag.clone() };
    let v = value(dom, n);
    let on = |e: &Element| e.checked.unwrap_or(e.attr("checked").is_some());
    if kind == "radio" {
        // One ticked button fills in its whole group, and one required button asks it of them all.
        let group: Vec<&Element> = radio_group(dom, n).into_iter().filter_map(|r| dom.element(r)).collect();
        if group.iter().any(|r| r.attr("required").is_some()) && !group.iter().any(|r| on(r)) {
            flags |= VALUE_MISSING;
        }
    } else if e.attr("required").is_some() {
        let missing = match kind.as_str() {
            "checkbox" => !on(e),
            "range" | "color" | "submit" | "hidden" | "button" | "reset" | "image" => false,
            "file" | "select" => v.is_empty(),
            // Nothing is missing where nothing can be filled in.
            _ => v.is_empty() && e.attr("readonly").is_none() && !disabled(dom, n),
        };
        if missing {
            flags |= VALUE_MISSING;
        }
    }
    if unread(dom, n, &kind, &v) {
        flags |= BAD_INPUT;
    }
    // How long a text is counts once the user had a hand in it.
    if dom.typed.contains(&n) && !v.is_empty() && matches!(kind.as_str(), "text" | "search" | "url" | "tel" | "email" | "password" | "textarea") {
        let limit = |name: &str| e.attr(name).and_then(|m| m.trim().parse::<usize>().ok());
        let long = v.encode_utf16().count();
        flags |= if limit("maxlength").is_some_and(|m| long > m) { TOO_LONG } else { 0 } | if limit("minlength").is_some_and(|m| long < m) { TOO_SHORT } else { 0 };
    }
    if e.tag != "input" || v.is_empty() {
        return Some(flags);
    }
    match kind.as_str() {
        "email" => {
            let ok = if e.attr("multiple").is_some() { v.split(',').all(valid_email) } else { valid_email(&v) };
            if !ok {
                flags |= TYPE_MISMATCH;
            }
        }
        "url" => {
            if url::Url::parse(&v).is_err() {
                flags |= TYPE_MISMATCH;
            }
        }
        _ => {}
    }
    if matches!(kind.as_str(), "text" | "search" | "url" | "tel" | "email" | "password") {
        if let Some(p) = e.attr("pattern") {
            // The pattern must match the whole value; a pattern that does not compile is ignored.
            let units = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
            let known = brio::regex::check(&units(p), "v").and_then(|_| brio::regex::compile(&units(&format!("^(?:{p})$")), "v"));
            if known.is_ok_and(|re| matches!(re.exec(brio::value::Chars::Two(&units(&v)), 0, false), Ok(None))) {
                flags |= PATTERN_MISMATCH;
            }
        }
    }
    flags |= range_flags(e, &kind, &v);
    if dates::step(e).is_some() && dates::number(&kind, &v).is_some_and(|x| !dates::on_step(e, x)) {
        flags |= STEP_MISMATCH;
    }
    Some(flags)
}

/// Whether the element can be edited by the user (`:read-write`).
pub fn read_write(e: &Element) -> bool {
    let editable = match e.tag.as_str() {
        "input" => !matches!(input_type(e).as_str(), "hidden" | "checkbox" | "radio" | "file" | "submit" | "image" | "reset" | "button" | "range" | "color"),
        "textarea" => true,
        _ => return e.attr("contenteditable").is_some_and(|v| ["", "true", "plaintext-only"].iter().any(|k| v.eq_ignore_ascii_case(k))),
    };
    editable && e.attr("readonly").is_none() && e.attr("disabled").is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(dom: &Dom, id: &str) -> NodeId {
        dom.descendants(Dom::ROOT).into_iter().find(|&n| dom.element(n).is_some_and(|e| e.id.as_deref() == Some(id))).unwrap_or_else(|| panic!("no #{id}"))
    }

    /// The value an `<input>` written this way has.
    fn held(attrs: &str) -> String {
        let dom = crate::html::parse(&format!("<input id=i {attrs}>"));
        value(&dom, id(&dom, "i"))
    }

    /// The value it has once this was typed or set.
    fn given(attrs: &str, v: &str) -> String {
        let mut dom = crate::html::parse(&format!("<input id=i {attrs}>"));
        let i = id(&dom, "i");
        dom.values.insert(i, v.to_string());
        value(&dom, i)
    }

    /// The validity flags of the control with id "i".
    fn flags(html: &str) -> Option<u32> {
        let dom = crate::html::parse(html);
        validity(&dom, id(&dom, "i"))
    }

    #[test]
    fn numbers_are_read_as_html_writes_them() {
        for (s, v) in [("0", 0.0), ("1", 1.0), ("-1.5", -1.5), (".5", 0.5), ("-.5", -0.5), ("1e3", 1000.0), ("1E-2", 0.01), ("2.5e+1", 25.0), ("007", 7.0), ("-0", 0.0)] {
            assert_eq!(parse_number(s), Some(v), "{s}");
        }
        for s in ["", "+1", "1.", "-", ".", "1e", "1e+", "e5", " 1", "1 ", "0x10", "Infinity", "NaN", "1e999", "1,5", "1.2.3", "--1", "1e1.5"] {
            assert_eq!(parse_number(s), None, "{s}");
        }
    }

    #[test]
    fn an_input_is_of_the_type_it_names_or_text() {
        let kind = |attrs: &str| {
            let dom = crate::html::parse(&format!("<input id=i {attrs}>"));
            input_type(dom.element(id(&dom, "i")).unwrap())
        };
        assert_eq!(kind(""), "text");
        assert_eq!(kind("type=EMAIL"), "email");
        assert_eq!(kind("type=' Number '"), "number");
        assert_eq!(kind("type=datetime"), "text");
        assert_eq!(kind("type=nonsense"), "text");
        assert_eq!(kind("type=datetime-local"), "datetime-local");
    }

    #[test]
    fn text_values_lose_what_their_type_cannot_hold() {
        assert_eq!(given("", "a\r\nb\nc"), "abc");
        assert_eq!(given("type=password", " a\nb "), " ab ");
        assert_eq!(given("type=url", "  http://a.test/\n "), "http://a.test/");
        assert_eq!(given("type=email", " a@b.test \n"), "a@b.test");
        assert_eq!(given("type=email multiple", " a@b.test , c@d.test "), "a@b.test,c@d.test");
        assert_eq!(held("type=hidden value=' a\nb '"), " a\nb ");
        assert_eq!(held("value='from\nthe attribute'"), "fromthe attribute");
        // A checkbox or radio button without a value sends "on".
        assert_eq!(held("type=checkbox"), "on");
        assert_eq!(held("type=radio value=yes"), "yes");
        assert_eq!(given("type=color", "#FFAA00"), "#ffaa00");
        // Any colour of CSS, but none that is not plain to see.
        for (v, is) in [("red", "#ff0000"), ("#fa0", "#ffaa00"), ("rgb(1, 2, 3)", "#010203"), ("#11223380", "#112233"), ("transparent", "#000000"), ("currentcolor", "#000000"), ("red blue", "#000000"), ("reddish", "#000000")] {
            assert_eq!(given("type=color", v), is, "{v}");
        }
        assert_eq!(held("type=color"), "#000000");
    }

    #[test]
    fn dates_and_times_must_be_real_ones() {
        assert_eq!(given("type=date", "2024-02-29"), "2024-02-29");
        for bad in ["2023-02-29", "1900-02-29", "2024-13-01", "2024-00-10", "2024-04-31", "2024-4-01", "24-01-01", "0000-01-01", "2024-01-01T00:00", "tomorrow", ""] {
            assert_eq!(given("type=date", bad), "", "{bad}");
        }
        assert_eq!(given("type=date", "2000-02-29"), "2000-02-29");
        // As far as dates go.
        assert_eq!((given("type=date", "275760-09-13"), given("type=date", "275760-09-14"), given("type=month", "275760-10"), given("type=date", "275761-01-01")), ("275760-09-13".into(), String::new(), String::new(), String::new()));
        assert_eq!((given("type=week", "2021-W53"), given("type=datetime-local", "2024-01-01 10:00:00.100")), (String::new(), "2024-01-01T10:00:00.1".into()));
        assert_eq!((given("type=datetime-local", "2024-01-01T10:00:00.000"), given("type=datetime-local", "2024-01-01T10:20:30")), ("2024-01-01T10:00".into(), "2024-01-01T10:20:30".into()));
        assert_eq!(given("type=date", "12024-12-31"), "12024-12-31");
        assert_eq!(given("type=month", "2024-12"), "2024-12");
        assert_eq!(given("type=month", "2024-13"), "");
        assert_eq!(given("type=month", "2024-1"), "");
        assert_eq!(given("type=week", "2024-W01"), "2024-W01");
        assert_eq!(given("type=week", "2020-W53"), "2020-W53");
        for bad in ["2024-W00", "2024-W54", "2024-w01", "2024-W1", "2024-01"] {
            assert_eq!(given("type=week", bad), "", "{bad}");
        }
        for good in ["00:00", "23:59", "12:30:45", "12:30:45.1", "12:30:45.123"] {
            assert_eq!(given("type=time", good), good);
        }
        for bad in ["24:00", "12:60", "12:30:60", "1:30", "12:3", "12:30.5", "12:30:45.", "12:30:45.1234", "12", "12:30:45:10", "noon"] {
            assert_eq!(given("type=time", bad), "", "{bad}");
        }
        assert_eq!(given("type=datetime-local", "2024-02-29T12:30"), "2024-02-29T12:30");
        // Written with a space, it is held with a "T".
        assert_eq!(given("type=datetime-local", "2024-02-29 12:30"), "2024-02-29T12:30");
        assert_eq!(given("type=datetime-local", "2024-02-30T12:30"), "");
        assert_eq!(given("type=datetime-local", "2024-02-29"), "");
        assert_eq!(given("type=datetime-local", "2024-02-29T25:00"), "");
    }

    #[test]
    fn numbers_and_sliders_hold_only_numbers() {
        assert_eq!(given("type=number", "1e2"), "1e2");
        assert_eq!(given("type=number", "-.5"), "-.5");
        assert_eq!(given("type=number", "abc"), "");
        assert_eq!(given("type=number", "1."), "");
        assert_eq!(given("type=number", "+1"), "");
        // A number field does not clamp: it only reports what is out of range.
        assert_eq!(given("type=number min=0 max=10", "50"), "50");
        // A slider starts in the middle and always stands somewhere on its track.
        assert_eq!(held("type=range"), "50");
        assert_eq!(held("type=range min=10 max=20"), "15");
        assert_eq!(held("type=range min=10 max=5"), "10");
        assert_eq!(held("type=range min=-1 max=1 step=any"), "0");
        assert_eq!(given("type=range", "abc"), "50");
        assert_eq!(given("type=range", "150"), "100");
        assert_eq!(given("type=range", "-5"), "0");
        assert_eq!(given("type=range min=10 max=5", "7"), "10");
        // On a step, counted from the least value; the nearer one, and of two as near the greater.
        assert_eq!(given("type=range", "33.4"), "33");
        assert_eq!(given("type=range", "33.5"), "34");
        assert_eq!(given("type=range min=0 max=10 step=3", "8"), "9");
        assert_eq!(given("type=range min=0 max=10 step=3", "10"), "9");
        assert_eq!(given("type=range min=1 max=10 step=4", "6"), "5");
        assert_eq!(given("type=range min=0 max=10 step=4", "10"), "8");
        assert_eq!(given("type=range min=0 max=1 step=0.25", "0.3"), "0.25");
        assert_eq!(given("type=range step=any", "33.4"), "33.4");
        // A step that is no positive number is the default of one.
        assert_eq!(given("type=range step=-2", "33.4"), "33");
        assert_eq!(given("type=range step=wide", "33.4"), "33");
        let dom = crate::html::parse("<input id=i type=range min=10 max=30 value=15><input id=j type=range min=5 max=5>");
        assert_eq!(ends(&dom, id(&dom, "i")), (10.0, 30.0));
        assert_eq!(along(&dom, id(&dom, "i")), 0.25);
        assert_eq!(along(&dom, id(&dom, "j")), 0.0);
    }

    const LISTS: &str = "<select id=none><option disabled>pick<option>  first \n one <option value=2>two</select>\
        <select id=two><option selected>a<option selected value=B>b<option>c</select>\
        <select id=many multiple><option id=m1>a<option id=m2 selected>b<option id=m3 selected>c</select>\
        <select id=empty multiple><option>a</select><select id=bare></select>\
        <select id=grouped><optgroup label=g><option>inner</optgroup><option id=g2>outer</select>\
        <select id=off><option disabled>only</select>";

    #[test]
    fn a_list_has_the_value_of_its_chosen_option() {
        let mut dom = crate::html::parse(LISTS);
        let v = |dom: &Dom, s: &str| value(dom, id(dom, s));
        // With none marked, the first that is not disabled; its text, with white space made plain, if it has no value.
        assert_eq!(v(&dom, "none"), "first one");
        // Of several marked where one can be, the last.
        assert_eq!(v(&dom, "two"), "B");
        assert_eq!(v(&dom, "many"), "b");
        assert_eq!(v(&dom, "empty"), "");
        assert_eq!(v(&dom, "bare"), "");
        assert_eq!(v(&dom, "grouped"), "inner");
        assert_eq!(v(&dom, "off"), "only");
        assert_eq!(options(&dom, id(&dom, "grouped")).len(), 2);
        assert!(selected(&dom, id(&dom, "m2")) && selected(&dom, id(&dom, "m3")) && !selected(&dom, id(&dom, "m1")));
        // Choosing one in a list that takes one drops the others; in a list that takes many it does not.
        let g2 = id(&dom, "g2");
        select(&mut dom, g2, true);
        assert_eq!(v(&dom, "grouped"), "outer");
        assert_eq!(options(&dom, id(&dom, "grouped")).iter().filter(|&&o| selected(&dom, o)).count(), 1);
        let (m1, m2) = (id(&dom, "m1"), id(&dom, "m2"));
        select(&mut dom, m1, true);
        select(&mut dom, m2, false);
        assert!(selected(&dom, m1) && !selected(&dom, m2) && selected(&dom, id(&dom, "m3")));
        assert_eq!(v(&dom, "many"), "a");
    }

    const FORM: &str = "<form id=f action='/send?old=1#part'>\
        <input name=text value='a b&c'><input name=empty><input value=nameless><input name=off value=1 disabled>\
        <input type=checkbox name=c1 checked><input type=checkbox name=c2 value=two checked><input type=checkbox name=c3>\
        <input type=radio name=r value=1><input type=radio name=r value=2 checked>\
        <input type=hidden name=h value=' kept '><input type=file name=file><input type=password name=p value=secret>\
        <select name=s><option>one<option selected>two</select>\
        <select name=m multiple><option selected>x<option>y<option selected>z<option selected disabled>w</select>\
        <textarea name=t>line one\nline two</textarea>\
        <fieldset disabled><input name=fenced value=1></fieldset>\
        <datalist><input name=listed value=1></datalist>\
        <input type=submit name=s1 value=One id=s1><input type=submit name=s2 value=Two id=s2><button name=b value=bv id=b>B</button><button type=button name=plain value=1>P</button>\
        <input type=reset name=reset value=1><input type=image name=img id=img><input type=image id=img2>\
        </form><input name=outside value=o form=f><form id=g><input name=theirs value=1 form=g><input name=taken value=t form=f id=taken></form><input name=nobody value=1>";

    fn sent(dom: &Dom, form: &str, submitter: Option<&str>) -> String {
        entries(dom, id(dom, form), submitter.map(|s| id(dom, s))).iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&")
    }

    #[test]
    fn a_form_sends_what_its_controls_hold() {
        let mut dom = crate::html::parse(FORM);
        let all = "text=a b&c&empty=&c1=on&c2=two&r=2&h= kept &file=&p=secret&s=two&m=x&m=z&t=line one\r\nline two";
        // In the order of the document, wherever the form's own element is.
        assert_eq!(sent(&dom, "f", None), format!("{all}&outside=o&taken=t"));
        assert_eq!(sent(&dom, "g", None), "theirs=1");
        // The button that sent it goes too, and no other.
        assert_eq!(sent(&dom, "f", Some("s2")), format!("{all}&s2=Two&outside=o&taken=t"));
        assert_eq!(sent(&dom, "f", Some("b")), format!("{all}&b=bv&outside=o&taken=t"));
        assert_eq!(sent(&dom, "f", Some("img")), format!("{all}&img.x=0&img.y=0&outside=o&taken=t"));
        assert_eq!(sent(&dom, "f", Some("img2")), format!("{all}&x=0&y=0&outside=o&taken=t"));
        assert_eq!(owner(&dom, id(&dom, "taken")), Some(id(&dom, "f")));
        assert_eq!(controls(&dom, id(&dom, "g")).len(), 1);
        // What was typed and ticked since is what goes.
        let f = id(&dom, "f");
        let named = |dom: &Dom, name: &str, nth: usize| controls(dom, f).into_iter().filter(|&n| dom.element(n).unwrap().attr("name") == Some(name)).nth(nth).unwrap();
        let (text, c1, c3, r1, r2, t) = (named(&dom, "text", 0), named(&dom, "c1", 0), named(&dom, "c3", 0), named(&dom, "r", 0), named(&dom, "r", 1), named(&dom, "t", 0));
        dom.values.insert(text, "typed".into());
        dom.values.insert(t, "new\ntext\r\nhere".into());
        for (n, on) in [(c1, false), (c3, true), (r1, true), (r2, false)] {
            if let NodeData::Element(e) = &mut dom.nodes[n].data {
                e.checked = Some(on);
            }
        }
        let changed = "text=typed&empty=&c2=two&c3=on&r=1&h= kept &file=&p=secret&s=two&m=x&m=z&t=new\r\ntext\r\nhere&outside=o&taken=t";
        assert_eq!(sent(&dom, "f", None), changed);
        // Reset puts everything back as the document has it.
        reset(&mut dom, f);
        assert_eq!(sent(&dom, "f", None), format!("{all}&outside=o&taken=t"));
    }

    #[test]
    fn sending_a_form_makes_the_request_it_describes() {
        let base = url::Url::parse("http://forms.test/dir/page?here=1").unwrap();
        let go = |html: &str, submitter: Option<&str>| {
            let dom = crate::html::parse(html);
            submission(&dom, id(&dom, "f"), submitter.map(|s| id(&dom, s)), &base).map(|(u, body)| (u.to_string(), body.map(|(kind, bytes)| (kind, String::from_utf8(bytes).unwrap()))))
        };
        let fields = "<input name='a b' value='c&d=e'><input name=q value='caf\u{e9} +'><button id=s name=go value=1>";
        // GET puts the fields in place of the query the action had.
        assert_eq!(go(&format!("<form id=f action='/send?old=1'>{fields}</form>"), None), Some(("http://forms.test/send?a+b=c%26d%3De&q=caf%C3%A9+%2B".into(), None)));
        // Without an action the form goes to the page it is on.
        assert_eq!(go("<form id=f><input name=x value=1></form>", None), Some(("http://forms.test/dir/page?x=1".into(), None)));
        assert_eq!(go("<form id=f action=' next '></form>", None), Some(("http://forms.test/dir/next?".into(), None)));
        let post = go(&format!("<form id=f method=POST action=send>{fields}</form>"), Some("s")).unwrap();
        assert_eq!(post, ("http://forms.test/dir/send".into(), Some(("application/x-www-form-urlencoded".into(), "a+b=c%26d%3De&q=caf%C3%A9+%2B&go=1".into()))));
        let plain = go(&format!("<form id=f method=post enctype=TEXT/PLAIN>{fields}</form>"), None).unwrap();
        assert_eq!(plain.1, Some(("text/plain".into(), "a b=c&d=e\r\nq=caf\u{e9} +\r\n".into())));
        let (kind, body) = go("<form id=f method=post enctype=multipart/form-data><input name='a\"b' value='one'><textarea name=t>x\ny</textarea></form>", None).unwrap().1.unwrap();
        let mark = kind.strip_prefix("multipart/form-data; boundary=").unwrap();
        assert_eq!(body, format!("--{mark}\r\nContent-Disposition: form-data; name=\"a%22b\"\r\n\r\none\r\n--{mark}\r\nContent-Disposition: form-data; name=\"t\"\r\n\r\nx\r\ny\r\n--{mark}--\r\n"));
        // An unknown way of packing is the usual one, and an unknown method is GET.
        assert_eq!(go("<form id=f method=post enctype=application/json><input name=x value=1></form>", None).unwrap().1.unwrap().0, "application/x-www-form-urlencoded");
        assert_eq!(go("<form id=f method=put><input name=x value=1></form>", None), Some(("http://forms.test/dir/page?x=1".into(), None)));
        // The button that sends may say otherwise than the form.
        let over = "<form id=f action=/a method=post><input name=x value=1><button id=s formaction=/b formmethod=get>go</button><button id=d formmethod=dialog>close</button></form>";
        assert_eq!(go(over, Some("s")), Some(("http://forms.test/b?x=1".into(), None)));
        assert_eq!(go(over, None).unwrap().0, "http://forms.test/a");
        assert_eq!(go(over, Some("d")), None);
        assert_eq!(go("<form id=f method=dialog></form>", None), None);
        assert_eq!(go("<form id=f action='javascript:void(0)'></form>", None), None);
        assert_eq!(go("<form id=f action='mailto:a@b.test'></form>", None), None);
    }

    #[test]
    fn controls_are_switched_off_by_themselves_or_a_fieldset() {
        let dom = crate::html::parse("<input id=a disabled><fieldset disabled><div><input id=b><select id=c></select><textarea id=d></textarea><button id=e></button><p id=p></p></div></fieldset><fieldset><input id=f></fieldset><div disabled><input id=g></div>");
        for on in ["a", "b", "c", "d", "e"] {
            assert!(disabled(&dom, id(&dom, on)), "{on}");
            assert!(!will_validate(&dom, id(&dom, on)), "{on}");
        }
        for off in ["f", "g", "p"] {
            assert!(!disabled(&dom, id(&dom, off)), "{off}");
        }
    }

    #[test]
    fn the_first_legend_of_a_disabled_fieldset_stays_on() {
        // HTML: a control is disabled by a disabled fieldset around it unless it is inside that fieldset's first legend.
        let dom = crate::html::parse("<form id=f><fieldset disabled><legend><input id=a name=a value=1></legend><legend><input id=b name=b value=1></legend><input id=c name=c value=1></fieldset></form>");
        assert!(!disabled(&dom, id(&dom, "a")));
        assert!(disabled(&dom, id(&dom, "b")) && disabled(&dom, id(&dom, "c")));
        assert!(will_validate(&dom, id(&dom, "a")) && !will_validate(&dom, id(&dom, "b")));
        assert_eq!(sent(&dom, "f", None), "a=1");
    }

    #[test]
    fn only_some_controls_are_validated() {
        let will = |html: &str| {
            let dom = crate::html::parse(html);
            will_validate(&dom, id(&dom, "i"))
        };
        assert!(will("<input id=i>") && will("<textarea id=i></textarea>") && will("<select id=i></select>") && will("<button id=i></button>") && will("<input id=i type=submit>") && will("<input id=i type=checkbox>"));
        for not in ["<input id=i type=hidden>", "<input id=i type=button>", "<input id=i type=reset>", "<input id=i type=image>", "<input id=i readonly>", "<textarea id=i readonly></textarea>", "<input id=i disabled>",
            "<button id=i type=BUTTON></button>", "<button id=i type=reset></button>", "<datalist><input id=i></datalist>", "<div id=i></div>", "<fieldset id=i></fieldset>", "<svg><input id=i /></svg>"] {
            assert!(!will(not), "{not}");
            assert_eq!(flags(not), None, "{not}");
        }
    }

    #[test]
    fn required_controls_must_be_filled_in() {
        assert_eq!(flags("<input id=i required>"), Some(VALUE_MISSING));
        assert_eq!(flags("<input id=i required value=x>"), Some(0));
        assert_eq!(flags("<input id=i>"), Some(0));
        assert_eq!(flags("<textarea id=i required></textarea>"), Some(VALUE_MISSING));
        assert_eq!(flags("<textarea id=i required>x</textarea>"), Some(0));
        assert_eq!(flags("<input id=i type=checkbox required>"), Some(VALUE_MISSING));
        assert_eq!(flags("<input id=i type=checkbox required checked>"), Some(0));
        // A value that its type cannot hold is no value.
        assert_eq!(flags("<input id=i type=number required value=abc>"), Some(VALUE_MISSING));
        assert_eq!(flags("<input id=i type=date required value=2023-02-30>"), Some(VALUE_MISSING));
        // A slider and a colour always have one.
        assert_eq!(flags("<input id=i type=range required>"), Some(0));
        assert_eq!(flags("<input id=i type=color required>"), Some(0));
        // A list whose chosen option is the empty placeholder has none.
        assert_eq!(flags("<select id=i required><option value=''>Pick<option>a</select>"), Some(VALUE_MISSING));
        assert_eq!(flags("<select id=i required><option value=''>Pick<option selected>a</select>"), Some(0));
        assert_eq!(flags("<button id=i required></button>"), Some(0));
    }

    #[test]
    fn one_ticked_radio_button_fills_in_its_group() {
        // HTML: a required radio button is missing a value only if none in its group is checked.
        let group = "<form><input type=radio name=g id=i required><input type=radio name=g id=j checked><input type=radio name=other></form><input type=radio name=g id=k>";
        assert_eq!(flags(group), Some(0));
        assert_eq!(flags(&group.replace(" checked", "")), Some(VALUE_MISSING));
        // Another form's buttons, and those of another name, are another group.
        assert_eq!(flags("<form><input type=radio name=g id=i required><input type=radio name=h checked></form><input type=radio name=g checked>"), Some(VALUE_MISSING));
        // And if one of the group is required, all of it is.
        let dom = crate::html::parse(&group.replace(" checked", ""));
        assert_eq!(validity(&dom, id(&dom, "j")), Some(VALUE_MISSING));
        assert_eq!(validity(&dom, id(&dom, "k")), Some(0));
    }

    #[test]
    fn values_must_be_of_their_type_and_fit_their_pattern() {
        let email = |v: &str| flags(&format!("<input id=i type=email value=\"{v}\">")).unwrap() & TYPE_MISMATCH != 0;
        for good in ["a@b", "a@b.test", "first.last+tag@sub.example.com", "a!#$%&'*/=?^_`{|}~-@b-c.test", "1@2.3"] {
            assert!(!email(good), "{good}");
        }
        for bad in ["a", "@b.test", "a@", "a@b..test", "a@.b", "a@b.", "a b@c.test", "a@-b.test", "a@b-.test", "a@b_c.test", "a@b@c", "a@b.test,c@d.test", "\u{e9}@b.test"] {
            assert!(email(bad), "{bad}");
        }
        assert_eq!(flags("<input id=i type=email multiple value='a@b.test, c@d.test'>"), Some(0));
        assert_eq!(flags("<input id=i type=email multiple value='a@b.test, nope'>"), Some(TYPE_MISMATCH));
        // Empty is not wrong, only missing where required.
        assert_eq!(flags("<input id=i type=email>"), Some(0));
        assert_eq!(flags("<input id=i type=url value='http://a.test/x'>"), Some(0));
        assert_eq!(flags("<input id=i type=url value='mailto:a@b.test'>"), Some(0));
        assert_eq!(flags("<input id=i type=url value='a.test/x'>"), Some(TYPE_MISMATCH));
        assert_eq!(flags("<input id=i type=url value='/x'>"), Some(TYPE_MISMATCH));
        // The whole value must fit the pattern, not a part of it.
        assert_eq!(flags("<input id=i pattern='[a-c]+' value=abc>"), Some(0));
        assert_eq!(flags("<input id=i pattern='[a-c]+' value=abcd>"), Some(PATTERN_MISMATCH));
        assert_eq!(flags("<input id=i pattern='a|b' value=ab>"), Some(PATTERN_MISMATCH));
        assert_eq!(flags("<input id=i pattern='a|b' value=b>"), Some(0));
        assert_eq!(flags("<input id=i pattern='[0-9]{3}' value=''>"), Some(0));
        assert_eq!(flags("<input id=i pattern='\\p{Lu}.' value='\u{c9}\u{1F600}'>"), Some(0));
        // A pattern that is no pattern asks nothing, and neither does one on a type that takes none.
        assert_eq!(flags("<input id=i pattern='(' value=abc>"), Some(0));
        assert_eq!(flags("<input id=i type=number pattern='9' value=5>"), Some(0));
        assert_eq!(flags("<input id=i type=email pattern='.+@here\\.test' value='a@there.test' required>"), Some(PATTERN_MISMATCH));
        assert_eq!(flags("<textarea id=i pattern='a'>b</textarea>"), Some(0));
    }

    #[test]
    fn numbers_and_dates_keep_within_their_limits_and_on_their_steps() {
        assert_eq!(flags("<input id=i type=number min=1 max=10 value=0>"), Some(RANGE_UNDERFLOW));
        assert_eq!(flags("<input id=i type=number min=1 max=10 value=11>"), Some(RANGE_OVERFLOW));
        assert_eq!(flags("<input id=i type=number min=1 max=10 value=1>"), Some(0));
        assert_eq!(flags("<input id=i type=number min=1 max=10 value=10>"), Some(0));
        assert_eq!(flags("<input id=i type=number min=1 max=10>"), Some(0));
        assert_eq!(flags("<input id=i type=number min=low max=10 value=-5>"), Some(0));
        // Limits mean nothing to text.
        assert_eq!(flags("<input id=i min=5 max=10 value=1>"), Some(0));
        assert_eq!(flags("<input id=i type=date min=2024-01-10 max=2024-01-20 value=2024-01-09>"), Some(RANGE_UNDERFLOW));
        assert_eq!(flags("<input id=i type=date min=2024-01-10 max=2024-01-20 value=2024-01-21>"), Some(RANGE_OVERFLOW));
        assert_eq!(flags("<input id=i type=date min=2024-01-10 max=2024-01-20 value=2024-01-20>"), Some(0));
        assert_eq!(flags("<input id=i type=date min=someday value=2024-01-20>"), Some(0));
        assert_eq!(flags("<input id=i type=time min=09:00 max=17:00 value=08:59>"), Some(RANGE_UNDERFLOW));
        assert_eq!(flags("<input id=i type=month max=2024-06 value=2024-07>"), Some(RANGE_OVERFLOW));
        // Steps are whole numbers unless said otherwise, and are counted from the least value.
        let typed = |attrs: &str, v: &str| {
            let mut dom = crate::html::parse(&format!("<input id=i type=number {attrs}>"));
            let i = id(&dom, "i");
            dom.values.insert(i, v.to_string());
            validity(&dom, i)
        };
        assert_eq!(typed("", "1.5"), Some(STEP_MISMATCH));
        assert_eq!(typed("step=0.1", "0.35"), Some(STEP_MISMATCH));
        // Without a least value, the value the document gave is what steps are counted from.
        assert_eq!(flags("<input id=i type=number value=1.5>"), Some(0));
        assert_eq!(typed("value=1.5", "3.5"), Some(0));
        assert_eq!(typed("value=1.5", "3"), Some(STEP_MISMATCH));
        assert_eq!(flags("<input id=i type=number value=-3>"), Some(0));
        assert_eq!(flags("<input id=i type=number step=any value=1.5>"), Some(0));
        assert_eq!(flags("<input id=i type=number step=ANY value=1.5>"), Some(0));
        assert_eq!(flags("<input id=i type=number step=0.1 value=0.3>"), Some(0));
        assert_eq!(flags("<input id=i type=number min=1 step=2 value=4>"), Some(STEP_MISMATCH));
        assert_eq!(flags("<input id=i type=number min=1 step=2 value=5>"), Some(0));
        assert_eq!(flags("<input id=i type=number min=0.5 value=2.5>"), Some(0));
        assert_eq!(flags("<input id=i type=number step=0 value=2>"), Some(0));
        assert_eq!(flags("<input id=i type=number min=3 max=9 step=5 value=20>"), Some(RANGE_OVERFLOW | STEP_MISMATCH));
        let has = |html: &str| {
            let dom = crate::html::parse(html);
            has_range(dom.element(id(&dom, "i")).unwrap())
        };
        assert!(has("<input id=i type=number min=1>") && has("<input id=i type=date max=2024-01-01>") && has("<input id=i type=range min=0>"));
        assert!(!has("<input id=i type=number>") && !has("<input id=i min=1>") && !has("<input id=i type=checkbox max=1>") && !has("<textarea id=i min=1></textarea>"));
    }

    #[test]
    fn a_script_can_call_any_control_wrong() {
        let mut dom = crate::html::parse("<input id=i required><button id=b></button>");
        let (i, b) = (id(&dom, "i"), id(&dom, "b"));
        dom.custom_errors.insert(i, "No.".into());
        dom.custom_errors.insert(b, "Not this either.".into());
        assert_eq!(validity(&dom, i), Some(VALUE_MISSING | CUSTOM_ERROR));
        assert_eq!(validity(&dom, b), Some(CUSTOM_ERROR));
        // An empty message takes it back.
        dom.custom_errors.insert(i, String::new());
        assert_eq!(validity(&dom, i), Some(VALUE_MISSING));
    }

    #[test]
    fn what_the_user_can_write_in() {
        let can = |html: &str| {
            let dom = crate::html::parse(html);
            let e = dom.element(id(&dom, "i")).unwrap();
            (read_write(e), is_text_field(e))
        };
        assert_eq!(can("<input id=i>"), (true, true));
        assert_eq!(can("<input id=i type=email>"), (true, true));
        assert_eq!(can("<input id=i type=number>"), (true, true));
        assert_eq!(can("<textarea id=i></textarea>"), (true, true));
        assert_eq!(can("<input id=i readonly>"), (false, true));
        assert_eq!(can("<input id=i disabled>"), (false, true));
        assert_eq!(can("<textarea id=i readonly></textarea>"), (false, true));
        for kind in ["checkbox", "radio", "submit", "button", "hidden", "range", "color", "file", "image", "reset"] {
            assert_eq!(can(&format!("<input id=i type={kind}>")), (false, false), "{kind}");
        }
        assert_eq!(can("<div id=i contenteditable></div>"), (true, false));
        assert_eq!(can("<div id=i contenteditable=FALSE></div>"), (false, false));
        assert_eq!(can("<div id=i></div>"), (false, false));
        assert_eq!(can("<select id=i></select>"), (false, false));
        // What was typed is kept as typed until it is asked for as a value.
        let mut dom = crate::html::parse("<input id=i type=number value=5><textarea id=t>text</textarea>");
        let (i, t) = (id(&dom, "i"), id(&dom, "t"));
        assert_eq!((raw(&dom, i), raw(&dom, t)), ("5".to_string(), "text".to_string()));
        dom.values.insert(i, "5-".into());
        assert_eq!((raw(&dom, i), value(&dom, i)), ("5-".to_string(), String::new()));
    }

    #[test]
    fn scripts_have_a_say_in_what_a_form_sends() {
        use crate::interact::tests::Hands;
        let mut h = Hands::on("<form id=f action=/go><input name=a value=1><input name=b value=2><button id=s name=by value=me>send</button><button id=o type=button>x</button></form><button id=w>w</button><script>var how = () => {};\
            f.addEventListener('formdata', (e) => { heard.push([e.constructor.name, e.bubbles, e.cancelable, e.isTrusted, [...e.formData].join('&')].join()); how(e.formData); });</script>");
        h.click("s");
        assert!(h.heard().ends_with("FormDataEvent,true,false,true,a,1&b,2&by,me"));
        assert_eq!(h.page.pending_nav.take().unwrap().0.query(), Some("a=1&b=2&by=me"));
        h.eval("how = (d) => { d.delete('a'); d.append('more', '\u{E9}\\n'); d.append('file', new File(['x'], 'n.txt')); }; 1");
        h.click("s");
        assert_eq!(h.page.pending_nav.take().unwrap().0.query(), Some("b=2&by=me&more=%C3%A9%0D%0A&file=n.txt"));
        h.eval("f.method = 'post'; f.submit(); 1");
        assert_eq!(h.page.pending_nav.take().unwrap().1.unwrap(), ("application/x-www-form-urlencoded".to_string(), b"b=2&more=%C3%A9%0D%0A&file=n.txt".to_vec()));
        h.eval("f.enctype = 'multipart/form-data'; f.submit(); 1");
        let (kind, body) = h.page.pending_nav.take().unwrap().1.unwrap();
        let text = String::from_utf8(body).unwrap();
        let mark = kind.strip_prefix("multipart/form-data; boundary=").unwrap();
        assert!(text.ends_with(&format!("name=\"file\"; filename=\"n.txt\"\r\nContent-Type: application/octet-stream\r\n\r\nx\r\n--{mark}--\r\n")), "{text}");
        // Made by a script it is asked too, with the button or without; but not while it is being asked.
        assert_eq!(h.eval("how = (d) => d.set('a', 7); [new FormData(f).get('a'), new FormData(f, s).get('by'), new FormData(f).get('by')]"), "7,me,");
        assert_eq!(h.eval("var out = []; for (const b of [o, w, 1]) try { new FormData(f, b) } catch (e) { out.push(e.name) } how = () => { f.submit(); try { new FormData(f) } catch (e) { out.push(e.name) } }; new FormData(f); out.join()"), "TypeError,NotFoundError,TypeError,InvalidStateError");
        assert!(h.page.pending_nav.is_none());
        // One that is in no document goes nowhere.
        h.eval("f.remove(); f.submit(); 1");
        assert!(h.page.pending_nav.is_none());
    }
}
