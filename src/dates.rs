//! Dates and times as form fields hold them: reckoning with them, and the parts such a field is
//! typed into one by one (the day, the month, the hour...).
//!
//! A field of a date is a field of text that is never typed into as a whole. What it shows is put
//! together here from its parts, in the order the system writes dates; the part in hand is shown
//! as selected text is.

use crate::dom::{Dom, Element, NodeId};
use crate::forms;
use std::sync::OnceLock;

pub const DAY_MS: f64 = 86_400_000.0;
pub const LAST_YEAR: u32 = 275_760;
pub const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// Is an input of this type a field of a date or a time?
pub fn is_date(kind: &str) -> bool {
    matches!(kind, "date" | "month" | "week" | "time" | "datetime-local")
}

/// The type of an input that is a field of a date or a time.
pub fn kind_of(dom: &Dom, n: NodeId) -> Option<String> {
    dom.element(n).filter(|e| e.tag == "input").map(forms::input_type).filter(|k| is_date(k))
}

// ───────────────────────────── reckoning ─────────────────────────────

pub fn days_in_month(y: u32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        _ => 28,
    }
}

/// Days from 1 January 1970 to a date.
pub fn days_from(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let of_era = y.rem_euclid(400);
    let of_year = (153 * ((m as i64 + 9) % 12) + 2) / 5 + d as i64 - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

/// The date so many days after 1 January 1970.
pub fn date_of(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = ((doy - (153 * mp + 2) / 5 + 1) as u32, if mp < 10 { mp + 3 } else { mp - 9 } as u32);
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// The day of the week, from 0 for Sunday.
pub fn weekday(days: i64) -> u32 {
    (days + 4).rem_euclid(7) as u32
}

/// The Monday a week begins with: week 1 is the one that 4 January is in.
pub fn monday_of(y: i64, week: u32) -> i64 {
    let jan4 = days_from(y, 1, 4);
    jan4 - ((weekday(jan4) + 6) % 7) as i64 + (week as i64 - 1) * 7
}

/// The year and number of the week a day is in.
pub fn week_of(days: i64) -> (i64, u32) {
    let monday = days - ((weekday(days) + 6) % 7) as i64;
    let y = date_of(monday + 3).0;
    (y, ((monday - monday_of(y, 1)) / 7 + 1) as u32)
}

pub fn weeks_in(y: i64) -> u32 {
    ((monday_of(y + 1, 1) - monday_of(y, 1)) / 7) as u32
}

fn time_ms(t: &str) -> Option<f64> {
    let (hms, frac) = t.split_once('.').unwrap_or((t, "0"));
    let mut it = hms.split(':').map(|p| p.parse::<f64>().ok());
    let (h, m, s) = (it.next()??, it.next()??, it.next().unwrap_or(Some(0.0))?);
    let ms = format!("{frac:0<3}").get(..3)?.parse::<f64>().ok()?;
    Some(((h * 60.0 + m) * 60.0 + s) * 1000.0 + ms)
}

/// A value of a field of this type as a number: milliseconds since 1970 began or the day did, or
/// for a month how many of them since then. The value is one the type can hold.
pub fn number(kind: &str, v: &str) -> Option<f64> {
    let day = |v: &str| {
        let mut it = v.split('-');
        let (y, m, d) = (it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?);
        Some(days_from(y, m, d) as f64 * DAY_MS)
    };
    match kind {
        "date" => day(v),
        "month" => {
            let (y, m) = v.split_once('-')?;
            Some((y.parse::<f64>().ok()? - 1970.0) * 12.0 + m.parse::<f64>().ok()? - 1.0)
        }
        "week" => {
            let (y, w) = v.split_once("-W")?;
            Some(monday_of(y.parse().ok()?, w.parse().ok()?) as f64 * DAY_MS)
        }
        "time" => time_ms(v),
        "datetime-local" => {
            let (d, t) = v.split_once('T')?;
            Some(day(d)? + time_ms(t)?)
        }
        _ => forms::parse_number(v),
    }
}

fn clock(ms: f64) -> String {
    let ms = ms.rem_euclid(DAY_MS) as u64;
    let (h, m, s, f) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000);
    match (s, f) {
        (0, 0) => format!("{h:02}:{m:02}"),
        (_, 0) => format!("{h:02}:{m:02}:{s:02}"),
        _ => format!("{h:02}:{m:02}:{s:02}.{f:03}"),
    }
}

/// The value a field of this type has for a number; empty for what it cannot hold.
pub fn text(kind: &str, n: f64) -> String {
    let days = (n / DAY_MS).floor() as i64;
    let within = |y: i64| (1..=LAST_YEAR as i64).contains(&y);
    match kind {
        "date" | "datetime-local" => {
            let (y, m, d) = date_of(days);
            match kind {
                _ if !within(y) => String::new(),
                "date" => format!("{y:04}-{m:02}-{d:02}"),
                _ => format!("{y:04}-{m:02}-{d:02}T{}", clock(n)),
            }
        }
        "month" => {
            let (y, m) = (1970 + (n as i64).div_euclid(12), (n as i64).rem_euclid(12) + 1);
            if within(y) { format!("{y:04}-{m:02}") } else { String::new() }
        }
        "week" => {
            let (y, w) = week_of(days);
            if within(y) { format!("{y:04}-W{w:02}") } else { String::new() }
        }
        "time" => clock(n),
        _ => forms::format_number(n),
    }
}

/// The step a type has if none is given, and how much of its number one of that is.
pub fn step_scale(kind: &str) -> Option<(f64, f64)> {
    Some(match kind {
        "number" | "range" | "month" => (1.0, 1.0),
        "date" => (1.0, DAY_MS),
        "week" => (1.0, 7.0 * DAY_MS),
        "time" | "datetime-local" => (60.0, 1000.0),
        _ => return None,
    })
}

/// The step between the values an input takes, in the units of `number`: none for `step=any`, or
/// for a type without steps.
pub fn step(e: &Element) -> Option<f64> {
    let kind = forms::input_type(e);
    let (default, scale) = step_scale(&kind)?;
    let given = match e.attr("step") {
        Some(s) if s.trim().eq_ignore_ascii_case("any") => return None,
        Some(s) => forms::parse_number(s.trim()).filter(|v| *v > 0.0),
        None => None,
    };
    let mut step = given.unwrap_or(default);
    // Days, weeks and months are taken whole.
    if matches!(kind.as_str(), "date" | "week" | "month") {
        step = step.round().max(1.0);
    }
    Some(if matches!(kind.as_str(), "time" | "datetime-local") { (step * scale).round().max(1.0) } else { step * scale })
}

/// The least and the most a type of field can hold, where it has such.
pub fn ends(kind: &str) -> (f64, f64) {
    match kind {
        "date" | "week" | "datetime-local" => (days_from(1, 1, 1) as f64 * DAY_MS, 8.64e15),
        "month" => (-23_628.0, 3_285_488.0),
        "time" => (0.0, DAY_MS - 1.0),
        _ => (f64::NAN, f64::NAN),
    }
}

/// What the steps are counted from.
pub fn step_base(e: &Element) -> f64 {
    let kind = forms::input_type(e);
    let attr = |name: &str| e.attr(name).filter(|v| !is_date(&kind) || forms::sanitize(e, v) != "").and_then(|v| number(&kind, v));
    // Weeks are counted from the Monday before 1970 began.
    attr("min").or_else(|| attr("value")).unwrap_or(if kind == "week" { -3.0 * DAY_MS } else { 0.0 })
}

pub fn limit(e: &Element, name: &str) -> Option<f64> {
    let kind = forms::input_type(e);
    e.attr(name).filter(|v| !is_date(&kind) || !forms::sanitize(e, v).is_empty()).and_then(|v| number(&kind, v))
}

/// Does a value stand on a step of its field's?
pub fn on_step(e: &Element, v: f64) -> bool {
    step(e).is_none_or(|s| {
        let r = ((v - step_base(e)) / s).abs();
        (r - r.round()).abs() <= 1e-7 * r.max(1.0)
    })
}

/// May a field hold this, by its limits and steps?
pub fn allowed(e: &Element, v: f64) -> bool {
    let (min, max) = (limit(e, "min"), limit(e, "max"));
    let wraps = forms::input_type(e) == "time" && min.zip(max).is_some_and(|(a, b)| a > b);
    let within = if wraps { min.is_some_and(|m| v >= m) || max.is_some_and(|m| v <= m) } else { min.is_none_or(|m| v >= m) && max.is_none_or(|m| v <= m) };
    within && on_step(e, v)
}

/// The day it is and the time, where the user is: milliseconds since 1970 as that clock has it.
pub fn now() -> f64 {
    #[cfg(test)]
    return days_from(2026, 5, 14) as f64 * DAY_MS + (9.0 * 60.0 + 41.0) * 60_000.0;
    #[cfg(not(test))]
    {
        let utc = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_millis() as f64);
        utc + brio::builtins::date::offset(utc)
    }
}

// ───────────────────────────── how the system writes them ─────────────────────────────

/// How dates and times are written where the user is.
#[derive(Debug, Clone, PartialEq)]
pub struct Ways {
    /// Such as "M/d/yyyy" and "h:mm tt", as Windows has them.
    pub date: String,
    pub time: String,
    pub am: String,
    pub pm: String,
    /// The day a week begins with, from 0 for Sunday.
    pub first: u32,
}

impl Ways {
    fn of(date: &str, time: &str, first: u32) -> Ways {
        Ways { date: date.into(), time: time.into(), am: "AM".into(), pm: "PM".into(), first }
    }

    /// The ways of a language and country, as the variables of a Unix system name them ("en_AU.UTF-8").
    #[cfg_attr(windows, allow(dead_code))]
    fn named(tag: &str) -> Ways {
        let tag = tag.split(['.', '@']).next().unwrap_or("").replace('-', "_");
        let (lang, land) = tag.split_once('_').unwrap_or((&tag, ""));
        match (lang, land) {
            ("en", "GB" | "IE") => Ways::of("dd/MM/yyyy", "HH:mm", 1),
            ("en", "AU" | "NZ") => Ways { am: "am".into(), pm: "pm".into(), ..Ways::of("dd/MM/yyyy", "h:mm tt", 1) },
            ("en", "CA") => Ways::of("yyyy-MM-dd", "h:mm tt", 0),
            ("en", "IN") => Ways { am: "am".into(), pm: "pm".into(), ..Ways::of("dd/MM/yyyy", "h:mm tt", 0) },
            ("en" | "C" | "POSIX" | "", _) => Ways::of("M/d/yyyy", "h:mm tt", 0),
            ("sv" | "lt", _) => Ways::of("yyyy-MM-dd", "HH:mm", 1),
            ("ja" | "zh" | "ko", _) => Ways::of("yyyy/MM/dd", "HH:mm", 0),
            ("fr" | "es" | "it" | "pt" | "vi", _) => Ways::of("dd/MM/yyyy", "HH:mm", if lang == "pt" { 0 } else { 1 }),
            ("nl", _) => Ways::of("dd-MM-yyyy", "HH:mm", 1),
            _ => Ways::of("dd.MM.yyyy", "HH:mm", 1),
        }
    }
}

#[cfg(all(windows, not(test)))]
fn asked() -> Option<Ways> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocaleInfoEx(name: *const u16, what: u32, out: *mut u16, room: i32) -> i32;
    }
    let ask = |what: u32| {
        let mut out = [0u16; 85];
        // SAFETY: the system writes no more than the room it is told of, and answers how much it wrote.
        let n = unsafe { GetLocaleInfoEx(std::ptr::null(), what, out.as_mut_ptr(), out.len() as i32) };
        (n > 0).then(|| String::from_utf16_lossy(&out[..n as usize - 1]))
    };
    // LOCALE_SSHORTDATE, LOCALE_SSHORTTIME, LOCALE_S1159, LOCALE_S2359 and LOCALE_IFIRSTDAYOFWEEK, which is 0 for Monday.
    let first = ask(0x100C).and_then(|d| d.parse::<u32>().ok()).map_or(0, |d| (d + 1) % 7);
    Some(Ways { date: ask(0x1F)?, time: ask(0x79)?, am: ask(0x28).filter(|s| !s.is_empty()).unwrap_or("AM".into()), pm: ask(0x29).filter(|s| !s.is_empty()).unwrap_or("PM".into()), first })
}

#[cfg(not(any(windows, test)))]
fn asked() -> Option<Ways> {
    ["LC_ALL", "LC_TIME", "LANG"].into_iter().find_map(|v| std::env::var(v).ok().filter(|v| !v.is_empty())).map(|v| Ways::named(&v))
}

/// A test goes by one country's ways wherever it runs.
#[cfg(test)]
fn asked() -> Option<Ways> {
    None
}

pub fn ways() -> &'static Ways {
    static WAYS: OnceLock<Ways> = OnceLock::new();
    WAYS.get_or_init(|| asked().unwrap_or_else(|| Ways::of("M/d/yyyy", "h:mm tt", 0)))
}

// ───────────────────────────── the parts of a field ─────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Day,
    Month,
    /// The month by its name.
    Named,
    Year,
    Week,
    Hour,
    Minute,
    Second,
    Milli,
    /// Before noon or after.
    Half,
}

impl Part {
    fn slot(self) -> usize {
        match self {
            Part::Day => 0,
            Part::Month | Part::Named => 1,
            Part::Year => 2,
            Part::Week => 3,
            Part::Hour => 4,
            Part::Minute => 5,
            Part::Second => 6,
            Part::Milli => 7,
            Part::Half => 8,
        }
    }

    /// How many digits are typed into it at most.
    pub fn digits(self) -> usize {
        match self {
            Part::Year => 6,
            Part::Milli => 3,
            Part::Named | Part::Half => 0,
            _ => 2,
        }
    }

    fn empty(self) -> &'static str {
        match self {
            Part::Day => "dd",
            Part::Month => "mm",
            Part::Named => "---------",
            Part::Year => "yyyy",
            Part::Milli => "---",
            _ => "--",
        }
    }
}

/// What the parts of a field hold: numbers, or nothing yet. The hour is as the clock shows it, and
/// the half of the day 0 or 1.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Parts([Option<u32>; 9]);

impl Parts {
    pub fn get(&self, p: Part) -> Option<u32> {
        self.0[p.slot()]
    }

    pub fn set(&mut self, p: Part, v: Option<u32>) {
        self.0[p.slot()] = v;
    }

    pub fn any(&self) -> bool {
        self.0.iter().any(Option::is_some)
    }

    /// What a value has for its parts; nothing for no value.
    pub fn of(kind: &str, v: &str, ways: &Ways) -> Parts {
        let mut out = Parts::default();
        if v.is_empty() {
            return out;
        }
        let (date, time) = match kind {
            "time" => ("", v),
            "datetime-local" => v.split_once('T').unwrap_or((v, "")),
            _ => (v, ""),
        };
        let mut it = date.split('-');
        out.0[2] = it.next().and_then(|y| y.parse().ok());
        match (kind, it.next()) {
            ("week", Some(w)) => out.0[3] = w.trim_start_matches('W').parse().ok(),
            (_, m) => (out.0[1], out.0[0]) = (m.and_then(|m| m.parse().ok()), it.next().and_then(|d| d.parse().ok())),
        }
        if let Some(ms) = time_ms(time) {
            let ms = ms as u32;
            let h = ms / 3_600_000;
            out.0[4] = Some(if halves(ways) { (h + 11) % 12 + 1 } else { h });
            (out.0[5], out.0[6], out.0[7]) = (Some(ms / 60_000 % 60), Some(ms / 1000 % 60), Some(ms % 1000));
            out.0[8] = Some(h / 12);
        }
        out
    }

    /// The value the parts make: none if one is missing, or if there is no such day.
    pub fn value(&self, kind: &str, ways: &Ways) -> Option<String> {
        let date = || {
            let (y, m, d) = (self.0[2]?, self.0[1]?, self.0[0]?);
            (d <= days_in_month(y, m)).then(|| format!("{y:04}-{m:02}-{d:02}"))
        };
        let time = || {
            let h = if halves(ways) { self.0[4]? % 12 + 12 * self.0[8]? } else { self.0[4]? };
            let ms = ((h * 60 + self.0[5]?) * 60 + self.0[6].unwrap_or(0)) as f64 * 1000.0 + self.0[7].unwrap_or(0) as f64;
            Some(clock(ms))
        };
        match kind {
            "date" => date(),
            "time" => time(),
            "month" => Some(format!("{:04}-{:02}", self.0[2]?, self.0[1]?)),
            "week" => Some((self.0[2]?, self.0[3]?)).filter(|(y, w)| *w <= weeks_in(*y as i64)).map(|(y, w)| format!("{y:04}-W{w:02}")),
            _ => Some(format!("{}T{}", date()?, time()?)),
        }
    }
}

/// Does the clock go to twelve twice a day?
pub fn halves(ways: &Ways) -> bool {
    ways.time.contains('t') && ways.time.contains('h')
}

/// A piece of what a field shows: a part, or what stands between two.
#[derive(Clone, PartialEq, Debug)]
pub enum Piece {
    Between(String),
    Part(Part),
}

/// The pieces of a pattern such as "M/d/yyyy"; `None` unless it has all of `wanted`, each once.
fn pattern(p: &str, wanted: &[Part]) -> Option<Vec<Piece>> {
    let mut out: Vec<Piece> = Vec::new();
    let mut chars = p.chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        let mut n = 1;
        while c.is_ascii_alphabetic() && !quoted && chars.next_if_eq(&c).is_some() {
            n += 1;
        }
        let part = match c {
            '\'' => {
                quoted = !quoted;
                continue;
            }
            _ if quoted => None,
            // The name of a day of the week is not typed.
            'd' if n > 2 => continue,
            'd' => Some(Part::Day),
            'M' => Some(Part::Month),
            'y' => Some(Part::Year),
            'h' | 'H' => Some(Part::Hour),
            'm' => Some(Part::Minute),
            't' => Some(Part::Half),
            c if c.is_ascii_alphabetic() => continue,
            _ => None,
        };
        match (part, out.last_mut()) {
            (Some(p), _) => out.push(Piece::Part(p)),
            (None, Some(Piece::Between(s))) => s.push(c),
            (None, Some(_)) => out.push(Piece::Between(c.to_string())),
            // Nothing stands before the first part.
            (None, None) => {}
        }
    }
    if matches!(out.last(), Some(Piece::Between(_))) {
        out.pop();
    }
    let got: Vec<Part> = out.iter().filter_map(|p| if let Piece::Part(p) = p { Some(*p) } else { None }).collect();
    (got.len() == wanted.len() && wanted.iter().all(|w| got.contains(w))).then_some(out)
}

/// What a field of a type shows, in order. Seconds, and what is less, show where there are some.
pub fn pieces(kind: &str, seconds: bool, millis: bool, ways: &Ways) -> Vec<Piece> {
    use Piece::{Between, Part as P};
    let between = |s: &str| Between(s.to_string());
    let date = || pattern(&ways.date, &[Part::Day, Part::Month, Part::Year]).unwrap_or_else(|| vec![P(Part::Month), between("/"), P(Part::Day), between("/"), P(Part::Year)]);
    let time = || {
        let wanted: &[Part] = if halves(ways) { &[Part::Hour, Part::Minute, Part::Half] } else { &[Part::Hour, Part::Minute] };
        let mut out = pattern(&ways.time, wanted).unwrap_or_else(|| {
            let mut out = vec![P(Part::Hour), between(":"), P(Part::Minute)];
            if halves(ways) {
                out.extend([between(" "), P(Part::Half)]);
            }
            out
        });
        let at = out.iter().position(|p| *p == P(Part::Minute)).unwrap_or(0) + 1;
        let mut more = Vec::new();
        if seconds || millis {
            more.extend([between(":"), P(Part::Second)]);
        }
        if millis {
            more.extend([between("."), P(Part::Milli)]);
        }
        out.splice(at..at, more);
        out
    };
    match kind {
        "date" => date(),
        "time" => time(),
        "month" => vec![P(Part::Named), between(" "), P(Part::Year)],
        "week" => vec![between("Week "), P(Part::Week), between(", "), P(Part::Year)],
        _ => date().into_iter().chain([between(" ")]).chain(time()).collect(),
    }
}

/// What a field holds just now, in parts: what was typed into it so far if that is no value yet.
pub fn parts(dom: &Dom, n: NodeId) -> Parts {
    let kind = kind_of(dom, n).unwrap_or_default();
    let v = forms::value(dom, n);
    match dom.parts.get(&n) {
        Some(p) if v.is_empty() => p.clone(),
        _ => Parts::of(&kind, &v, ways()),
    }
}

/// The pieces of the field of an input.
pub fn layout_of(dom: &Dom, n: NodeId) -> Vec<Piece> {
    let Some(e) = dom.element(n) else { return Vec::new() };
    let kind = forms::input_type(e);
    let held = parts(dom, n);
    let coarse = |unit: f64| step(e).is_some_and(|s| s % unit == 0.0) && step_base(e) % unit == 0.0;
    let some = |p: Part| held.get(p).is_some_and(|v| v != 0);
    let millis = some(Part::Milli) || !coarse(1000.0);
    pieces(&kind, millis || some(Part::Second) || !coarse(60_000.0), millis, ways())
}

/// What a field shows, and its parts with the letters of it that each takes up.
pub fn shown(dom: &Dom, n: NodeId) -> (String, Vec<(Part, usize, usize)>) {
    let (held, pieces) = (parts(dom, n), layout_of(dom, n));
    let (mut text, mut spans, mut at) = (String::new(), Vec::new(), 0);
    let short = by_name(&pieces);
    for piece in pieces {
        let s = match &piece {
            Piece::Between(s) => s.clone(),
            Piece::Part(Part::Year) if short && held.get(Part::Year).is_none() => "----".into(),
            Piece::Part(p) => part_text(*p, held.get(*p), ways()),
        };
        let len = s.chars().count();
        if let Piece::Part(p) = piece {
            spans.push((p, at, at + len));
        }
        at += len;
        text += &s;
    }
    (text, spans)
}

/// A year beside a month by its name or the number of a week is empty as those are.
fn by_name(pieces: &[Piece]) -> bool {
    pieces.iter().any(|p| matches!(p, Piece::Part(Part::Named | Part::Week)))
}

fn part_text(p: Part, v: Option<u32>, ways: &Ways) -> String {
    match (p, v) {
        (_, None) => p.empty().to_string(),
        (Part::Named, Some(m)) => MONTHS[(m as usize).clamp(1, 12) - 1].to_string(),
        (Part::Half, Some(h)) => if h == 0 { ways.am.clone() } else { ways.pm.clone() },
        (Part::Year, Some(y)) => format!("{y:04}"),
        (Part::Milli, Some(v)) => format!("{v:03}"),
        (_, Some(v)) => format!("{v:02}"),
    }
}

/// The widest a field shows, for the room it takes: as it is empty, and with something in every part.
pub fn widest(dom: &Dom, n: NodeId) -> [String; 2] {
    let put = |full: bool| layout_of(dom, n).iter().map(|p| match p {
        Piece::Between(s) => s.clone(),
        Piece::Part(p @ (Part::Half | Part::Named)) => if full { part_text(*p, Some(if *p == Part::Half { 1 } else { 9 }), ways()) } else { p.empty().to_string() },
        Piece::Part(p) => if full { "0".repeat(p.empty().len()) } else { p.empty().to_string() },
    }).collect::<String>();
    [put(false), put(true)]
}

/// What a part of a field goes between, and by how much the arrows move it: none for a part that
/// the limits or the steps of the field leave no choice in.
pub fn range(dom: &Dom, n: NodeId, p: Part) -> Option<(u32, u32, u32)> {
    let e = dom.element(n)?;
    let kind = forms::input_type(e);
    let ends = ["min", "max"].map(|a| e.attr(a).map(|v| forms::sanitize(e, v)).filter(|v| !v.is_empty()).map(|v| Parts::of(&kind, &v, &Ways::of("", "HH:mm", 0))));
    let both = |p: Part| if let [Some(a), Some(b)] = &ends { a.get(p).zip(b.get(p)) } else { None };
    let same = |p: Part| both(p).is_some_and(|(a, b)| a == b);
    let (step, base) = (step(e), step_base(e));
    // A part is moved by the step where steps are so many of it, and not at all where they are more.
    let by = |unit: f64, all: u32| -> Option<u32> {
        let Some(step) = step else { return Some(1) };
        if step < unit || step % unit != 0.0 {
            return Some(1);
        }
        let k = step / unit;
        (k < all as f64 && all as f64 % k == 0.0).then_some(k as u32)
    };
    match p {
        Part::Year => {
            if same(p) {
                return None;
            }
            let end = |i: usize| ends[i].as_ref().and_then(|p| p.get(Part::Year));
            Some((end(0).unwrap_or(1), end(1).unwrap_or(LAST_YEAR), 1))
        }
        Part::Month | Part::Named => match both(p) {
            Some((a, b)) if same(Part::Year) && a <= b => (a != b).then_some((a, b, 1)),
            _ => Some((1, 12, 1)),
        },
        Part::Day => match both(p) {
            Some((a, b)) if same(Part::Year) && same(Part::Month) && a <= b => (a != b).then_some((a, b, 1)),
            _ => Some((1, 31, 1)),
        },
        Part::Week => match both(p) {
            Some((a, b)) if same(Part::Year) && a <= b => (a != b).then_some((a, b, 1)),
            _ => Some((1, 53, 1)),
        },
        Part::Hour => {
            let k = by(3_600_000.0, 24)?;
            Some(if halves(ways()) { (1, 12, if k < 12 { k } else { 1 }) } else { (0, 23, k) })
        }
        Part::Minute => by(60_000.0, 60).filter(|_| step.is_none_or(|s| s < 3_600_000.0)).map(|k| (((base / 60_000.0) as i64).rem_euclid(k as i64) as u32, 59, k)),
        Part::Second => by(1000.0, 60).filter(|_| step.is_none_or(|s| s < 60_000.0 || base % 60_000.0 != 0.0)).map(|k| (((base / 1000.0) as i64).rem_euclid(k as i64) as u32, 59, k)),
        Part::Milli => by(1.0, 1000).filter(|_| step.is_none_or(|s| s < 1000.0)).map(|k| (0, 999, k)),
        Part::Half => Some((0, 1, 1)),
    }
}

/// A value of a field of this type as the messages about it write it.
pub fn written(kind: &str, v: &str) -> String {
    let ways = ways();
    let held = Parts::of(kind, v, ways);
    let some = |p: Part| held.get(p).is_some_and(|v| v != 0);
    pieces(kind, some(Part::Second), some(Part::Milli), ways).iter().map(|p| match p {
        Piece::Between(s) => s.clone(),
        // The hour is not filled up with a nought there.
        Piece::Part(Part::Hour) if halves(ways) => held.get(Part::Hour).unwrap_or(0).to_string(),
        Piece::Part(p) => part_text(*p, held.get(*p), ways),
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_counted_as_the_calendar_has_them() {
        for (date, days) in [((1970, 1, 1), 0), ((2000, 2, 29), 11_016), ((1969, 12, 31), -1), ((1, 1, 1), -719_162), ((275_760, 9, 13), 100_000_000)] {
            assert_eq!(days_from(date.0, date.1, date.2), days);
            assert_eq!(date_of(days), date);
        }
        assert_eq!((weekday(0), weekday(-1), weekday(3)), (4, 3, 0));
        assert_eq!(week_of(days_from(2021, 1, 3)), (2020, 53));
        assert_eq!((weeks_in(2020), weeks_in(2021)), (53, 52));
        assert_eq!(date_of(monday_of(2024, 1)), (2024, 1, 1));
    }

    #[test]
    fn values_and_numbers_stand_for_each_other() {
        for (kind, v, n) in [("date", "1970-01-02", DAY_MS), ("month", "2000-03", 362.0), ("week", "1970-W01", -3.0 * DAY_MS), ("time", "01:00:00.500", 3_600_500.0), ("datetime-local", "1970-01-01T00:01", 60_000.0), ("number", "1.5", 1.5)] {
            assert_eq!(number(kind, v), Some(n), "{v}");
            assert_eq!(text(kind, n), v);
        }
        assert_eq!((number("time", "1"), number("date", "soon"), number("month", "x")), (None, None, None));
        assert_eq!((text("date", -1e15), text("month", -1e6), text("week", 1e16)), (String::new(), String::new(), String::new()));
    }

    #[test]
    fn each_country_writes_dates_its_own_way() {
        let text = |tag: &str, kind: &str| {
            let w = Ways::named(tag);
            let v = if kind == "date" { "2024-02-09" } else { "13:05" };
            let held = Parts::of(kind, v, &w);
            assert_eq!(held.value(kind, &w).as_deref(), Some(v));
            pieces(kind, false, false, &w).iter().map(|p| match p {
                Piece::Between(s) => s.clone(),
                Piece::Part(p) => part_text(*p, held.get(*p), &w),
            }).collect::<String>()
        };
        for (tag, date, time) in [("en_US.UTF-8", "02/09/2024", "01:05 PM"), ("en-AU", "09/02/2024", "01:05 pm"), ("en_GB", "09/02/2024", "13:05"), ("de_DE", "09.02.2024", "13:05"), ("sv_SE", "2024-02-09", "13:05"),
            ("ja_JP", "2024/02/09", "13:05"), ("nl_NL", "09-02-2024", "13:05"), ("fr_FR", "09/02/2024", "13:05"), ("en_CA", "2024-02-09", "01:05 PM"), ("en_IN", "09/02/2024", "01:05 pm")] {
            assert_eq!((text(tag, "date").as_str(), text(tag, "time").as_str()), (date, time), "{tag}");
        }
        // What the system says may have words in it, or the name of the day; what is missing is made up for.
        let odd = Ways { date: "dddd, d 'de' M yyyy".into(), time: "H.mm".into(), ..Ways::of("", "", 1) };
        let show = |w: &Ways, kind: &str| pieces(kind, true, true, w).iter().map(|p| match p { Piece::Between(s) => s.clone(), Piece::Part(p) => p.empty().into() }).collect::<String>();
        assert_eq!((show(&odd, "date").as_str(), show(&odd, "time").as_str()), ("dd de mm yyyy", "--.--:--.---"));
        let none = Ways::of("yyyy", "tt h", 1);
        assert_eq!((show(&none, "date").as_str(), show(&none, "time").as_str()), ("mm/dd/yyyy", "--:--:--.--- --"));
        assert_eq!(show(&none, "week"), "Week --, yyyy");
    }

    #[test]
    fn parts_make_a_value_when_all_are_there_and_it_is_one() {
        let w = ways();
        let mut p = Parts::of("date", "2024-02-29", w);
        assert_eq!(p.value("date", w).as_deref(), Some("2024-02-29"));
        p.set(Part::Year, Some(2023));
        assert_eq!(p.value("date", w), None);
        p.set(Part::Day, None);
        assert!(p.any() && p.value("date", w).is_none());
        let mut p = Parts::of("week", "2020-W53", w);
        assert_eq!(p.value("week", w).as_deref(), Some("2020-W53"));
        p.set(Part::Year, Some(2021));
        assert_eq!(p.value("week", w), None);
        let p = Parts::of("datetime-local", "2024-12-31T00:00:01.5", w);
        assert_eq!((p.get(Part::Hour), p.get(Part::Half), p.get(Part::Milli)), (Some(12), Some(0), Some(500)));
        assert_eq!(p.value("datetime-local", w).as_deref(), Some("2024-12-31T00:00:01.500"));
        assert_eq!(written("datetime-local", "2024-02-09T21:05"), "02/09/2024 9:05 PM");
        assert_eq!((written("month", "2024-05"), written("week", "2024-W05")), ("May 2024".into(), "Week 05, 2024".into()));
    }
}
