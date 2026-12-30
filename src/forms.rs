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
                v = if snapped > max { snapped - step } else { snapped };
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
            let options: Vec<NodeId> = dom.descendants(n).into_iter().filter(|&o| dom.tag(o) == "option").collect();
            let chosen = options.iter().copied().find(|&o| dom.element(o).is_some_and(|e| e.checked.unwrap_or(e.attr("selected").is_some())));
            let chosen = chosen.or_else(|| options.first().copied().filter(|_| e.attr("multiple").is_none()));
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
    let mut p = dom.nodes[n].parent;
    while let Some(a) = p {
        if let NodeData::Element(pe) = &dom.nodes[a].data {
            if pe.tag == "datalist" || (pe.tag == "fieldset" && pe.attr("disabled").is_some()) {
                return false;
            }
        }
        p = dom.nodes[a].parent;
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
    if e.attr("required").is_some() {
        let missing = match kind.as_str() {
            "checkbox" | "radio" => !e.checked.unwrap_or(e.attr("checked").is_some()),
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
            if let Ok(re) = regress::Regex::with_flags(&format!("^(?:{p})$"), "u") {
                if re.find(&v).is_none() {
                    flags |= PATTERN_MISMATCH;
                }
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
