//! Form controls: their current values, value sanitization and constraint validation.
//!
//! A control's value starts as its `value` attribute and is then whatever a script (or the user)
//! last set; that live value is kept in `Dom::values`. Validation here backs both the
//! `validity` object scripts see and the `:valid` / `:invalid` / `:in-range` selectors.

use crate::dom::{Dom, Element, NodeData, NodeId};

pub const VALUE_MISSING: u32 = 1;
pub const TYPE_MISMATCH: u32 = 2;
pub const PATTERN_MISMATCH: u32 = 4;
pub const RANGE_UNDERFLOW: u32 = 16;
pub const RANGE_OVERFLOW: u32 = 32;
pub const STEP_MISMATCH: u32 = 64;
pub const CUSTOM_ERROR: u32 = 256;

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

fn days_in_month(y: u32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        _ => 28,
    }
}

fn valid_month(s: &str) -> bool {
    let Some((y, m)) = s.split_once('-') else { return false };
    y.len() >= 4 && y.bytes().all(|b| b.is_ascii_digit()) && y.parse::<u32>().is_ok_and(|y| y > 0) && digits(m, 2) && (1..=12).contains(&m.parse::<u32>().unwrap_or(0))
}

fn valid_date(s: &str) -> bool {
    let Some((ym, d)) = s.rsplit_once('-') else { return false };
    if !valid_month(ym) || !digits(d, 2) {
        return false;
    }
    let (y, m) = ym.split_once('-').unwrap();
    (1..=days_in_month(y.parse().unwrap_or(1), m.parse().unwrap_or(1))).contains(&d.parse::<u32>().unwrap_or(0))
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
    y.len() >= 4 && y.bytes().all(|b| b.is_ascii_digit()) && y.parse::<u32>().is_ok_and(|y| y > 0) && digits(w, 2) && (1..=53).contains(&w.parse::<u32>().unwrap_or(0))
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

fn format_number(v: f64) -> String {
    if v == v.trunc() && v.abs() < 1e15 { format!("{}", v as i64) } else { format!("{v}") }
}

/// Clean a value up the way its input type requires: a control never holds a value its type cannot represent.
pub fn sanitize(e: &Element, value: &str) -> String {
    let no_breaks = |v: &str| v.replace(['\n', '\r'], "");
    match input_type(e).as_str() {
        "text" | "search" | "tel" | "password" => no_breaks(value),
        "url" => no_breaks(value).trim().to_string(),
        "email" => {
            let v = no_breaks(value);
            if e.attr("multiple").is_some() { v.split(',').map(|p| p.trim()).collect::<Vec<_>>().join(",") } else { v.trim().to_string() }
        }
        "date" => if valid_date(value) { value.to_string() } else { String::new() },
        "month" => if valid_month(value) { value.to_string() } else { String::new() },
        "week" => if valid_week(value) { value.to_string() } else { String::new() },
        "time" => if valid_time(value) { value.to_string() } else { String::new() },
        "datetime-local" => {
            let v = value.replace(' ', "T");
            match v.split_once('T') {
                Some((d, t)) if valid_date(d) && valid_time(t) => v,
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
            if let Some(step) = step_of(e, "range") {
                let snapped = min + ((v - min) / step).round() * step;
                v = if snapped > max && max >= min { snapped - step } else { snapped };
            }
            format_number(v)
        }
        "color" => {
            let v = value.to_ascii_lowercase();
            if v.len() == 7 && v.starts_with('#') && v[1..].bytes().all(|b| b.is_ascii_hexdigit()) { v } else { "#000000".to_string() }
        }
        _ => value.to_string(),
    }
}

/// The step of a numeric control, in its own units; `None` for `step=any`.
fn step_of(e: &Element, kind: &str) -> Option<f64> {
    let default = 1.0;
    match e.attr("step") {
        Some(s) if s.eq_ignore_ascii_case("any") => None,
        Some(s) => Some(parse_number(s.trim()).filter(|v| *v > 0.0).unwrap_or(default)),
        None => Some(default),
    }
    .filter(|_| matches!(kind, "number" | "range"))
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

/// The options of a `<select>`.
pub fn options(dom: &Dom, select: NodeId) -> Vec<NodeId> {
    dom.descendants(select).into_iter().filter(|&o| dom.tag(o) == "option").collect()
}

/// The first selected option of a `<select>`.
pub fn chosen(dom: &Dom, select: NodeId) -> Option<NodeId> {
    let options = options(dom, select);
    let on = |&o: &NodeId| dom.element(o).is_some_and(|e| e.checked.unwrap_or(e.attr("selected").is_some()));
    if dom.element(select)?.attr("multiple").is_some() {
        return options.iter().copied().find(on);
    }
    // Of several marked options in a list that takes one, the last counts.
    options.iter().copied().rev().find(on).or_else(|| options.iter().copied().find(|&o| dom.element(o).is_some_and(|e| e.attr("disabled").is_none()))).or(options.first().copied())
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

/// Is this a control the user types text into?
pub fn is_text_field(e: &Element) -> bool {
    match e.tag.as_str() {
        "textarea" => true,
        "input" => !matches!(input_type(e).as_str(), "hidden" | "checkbox" | "radio" | "file" | "submit" | "image" | "reset" | "button" | "range" | "color"),
        _ => false,
    }
}

/// What is in a text field as typed, before it is held to what its type allows.
pub fn raw(dom: &Dom, n: NodeId) -> String {
    match (dom.values.get(&n), dom.element(n)) {
        (Some(v), _) => v.clone(),
        (None, Some(e)) if e.tag == "input" => e.attr("value").unwrap_or("").to_string(),
        _ => value(dom, n),
    }
}

/// The form a control belongs to: the one its `form` attribute names, else the one it is inside.
pub fn owner(dom: &Dom, n: NodeId) -> Option<NodeId> {
    if let Some(id) = dom.element(n).and_then(|e| e.attr("form")) {
        return dom.descendants(Dom::ROOT).into_iter().find(|&f| dom.element(f).is_some_and(|e| e.tag == "form" && e.id.as_deref() == Some(id)));
    }
    dom.nodes[n].parent.and_then(|p| dom.closest(p, "form"))
}

/// The controls that belong to a form.
pub fn controls(dom: &Dom, form: NodeId) -> Vec<NodeId> {
    let control = |&n: &NodeId| matches!(dom.tag(n), "input" | "button" | "select" | "textarea") || dom.internals.contains_key(&n);
    dom.descendants(Dom::ROOT).into_iter().filter(control).filter(|&n| owner(dom, n) == Some(form)).collect()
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
fn radio_group(dom: &Dom, n: NodeId) -> Vec<NodeId> {
    let Some(name) = dom.element(n).and_then(|e| e.attr("name")).filter(|v| !v.is_empty()) else { return vec![n] };
    let form = owner(dom, n);
    let radio = |&r: &NodeId| dom.element(r).is_some_and(|e| e.tag == "input" && e.attr("name") == Some(name) && input_type(e) == "radio") && owner(dom, r) == form;
    dom.descendants(Dom::ROOT).into_iter().filter(radio).collect()
}

/// The names and values a form sends.
pub fn entries(dom: &Dom, form: NodeId, submitter: Option<NodeId>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for n in controls(dom, form) {
        let Some(e) = dom.element(n) else { continue };
        // A custom element sends what it has said it sends.
        if let Some(own) = dom.internals.get(&n) {
            if e.attr("disabled").is_none() {
                out.extend(own.iter().cloned());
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
                out.push((format!("{dot}x"), "0".into()));
                out.push((format!("{dot}y"), "0".into()));
            }
            "submit" | "button" | "reset" | "image" if submitter != Some(n) => {}
            _ if name.is_empty() => {}
            "submit" | "button" => out.push((name, e.attr("value").unwrap_or("").to_string())),
            "checkbox" | "radio" if !e.checked.unwrap_or(e.attr("checked").is_some()) => {}
            "file" => out.push((name, String::new())),
            "select" => {
                for o in options(dom, n) {
                    if selected(dom, o) && dom.element(o).is_some_and(|e| e.attr("disabled").is_none()) {
                        out.push((name.clone(), option_value(dom, o)));
                    }
                }
            }
            _ => out.push((name, value(dom, n).replace("\r\n", "\n").replace('\n', "\r\n"))),
        }
    }
    out
}

/// What following a link or sending a form asks for: an address and, for POST, a content type and body.
pub type Request = (url::Url, Option<(String, Vec<u8>)>);

/// The request that submitting a form makes. `None` if the form does not go anywhere.
pub fn submission(dom: &Dom, form: NodeId, submitter: Option<NodeId>, base: &url::Url) -> Option<Request> {
    let own = |over: &str, name: &str| {
        submitter.and_then(|s| dom.element(s)).and_then(|e| e.attr(over)).or_else(|| dom.element(form)?.attr(name)).unwrap_or("").trim().to_string()
    };
    let method = own("formmethod", "method").to_ascii_lowercase();
    if method == "dialog" {
        return None;
    }
    let mut url = base.join(&own("formaction", "action")).ok()?;
    let list = entries(dom, form, submitter);
    if !matches!(url.scheme(), "http" | "https" | "file" | "data") {
        return None;
    }
    if method != "post" {
        url.set_query(None);
        url.query_pairs_mut().extend_pairs(&list);
        return Some((url, None));
    }
    Some((url, Some(match own("formenctype", "enctype").to_ascii_lowercase().as_str() {
        "multipart/form-data" => {
            let mark = "----browserformboundary7MA4YWxkTrZu0gW";
            let safe = |s: &str| s.replace('"', "%22").replace('\r', "%0D").replace('\n', "%0A");
            let mut body = String::new();
            for (k, v) in &list {
                body += &format!("--{mark}\r\nContent-Disposition: form-data; name=\"{}\"\r\n\r\n{v}\r\n", safe(k));
            }
            body += &format!("--{mark}--\r\n");
            (format!("multipart/form-data; boundary={mark}"), body.into_bytes())
        }
        "text/plain" => ("text/plain".into(), list.iter().map(|(k, v)| format!("{k}={v}\r\n")).collect::<String>().into_bytes()),
        _ => ("application/x-www-form-urlencoded".into(), url::form_urlencoded::Serializer::new(String::new()).extend_pairs(&list).finish().into_bytes()),
    })))
}

/// Put a form's controls back as the document has them.
pub fn reset(dom: &mut Dom, form: NodeId) {
    for n in controls(dom, form) {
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

fn valid_email(s: &str) -> bool {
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
        // The date and time formats sort as strings.
        "date" | "month" | "week" | "time" | "datetime-local" => {
            let ok = |s: &str| sanitize(e, s) == s && !s.is_empty();
            if e.attr("min").is_some_and(|m| ok(m) && v < m) {
                flags |= RANGE_UNDERFLOW;
            }
            if e.attr("max").is_some_and(|m| ok(m) && v > m) {
                flags |= RANGE_OVERFLOW;
            }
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
    if !will_validate(dom, n) {
        return None;
    }
    let e = dom.element(n)?;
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
            "range" | "color" | "submit" => false,
            _ => v.is_empty(),
        };
        if missing {
            flags |= VALUE_MISSING;
        }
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
    if let (Some(step), Some(x)) = (step_of(e, &kind), parse_number(&v)) {
        let base = e.attr("min").and_then(parse_number).or_else(|| e.attr("value").and_then(parse_number)).unwrap_or(0.0);
        let r = ((x - base) / step).abs();
        if (r - r.round()).abs() > 1e-7 * r.max(1.0) {
            flags |= STEP_MISMATCH;
        }
    }
    Some(flags)
}

/// Whether the element can be edited by the user (`:read-write`).
pub fn read_write(e: &Element) -> bool {
    let editable = match e.tag.as_str() {
        "input" => !matches!(input_type(e).as_str(), "hidden" | "checkbox" | "radio" | "file" | "submit" | "image" | "reset" | "button" | "range" | "color"),
        "textarea" => true,
        _ => return e.attr("contenteditable").is_some_and(|v| !v.eq_ignore_ascii_case("false")),
    };
    editable && e.attr("readonly").is_none() && e.attr("disabled").is_none()
}
