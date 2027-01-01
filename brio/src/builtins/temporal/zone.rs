//! Time zones, by the rules that the system has: Windows keeps them in its ICU, the others as files in
//! /usr/share/zoneinfo. Where there is neither, UTC and fixed offsets are all there is.

use super::iso::*;
use super::parse::{ZoneName, zone as parse_zone};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone)]
pub enum Zone {
    /// Minutes east of UTC.
    Offset(i64),
    Named(Rc<Named>),
}

pub struct Named {
    pub name: String,
    /// The name that others for the same zone go by.
    primary: String,
    rules: Option<Box<dyn Rules>>,
}

/// When the clocks of a place change. In seconds since 1970.
trait Rules {
    /// How far the clocks are ahead of UTC at a time.
    fn offset(&self, at: i64) -> i64;
    /// The first change after a time.
    fn next(&self, at: i64) -> Option<i64>;
    /// The last change before a time.
    fn last(&self, at: i64) -> Option<i64>;
}

const SECOND: i128 = 1_000_000_000;

thread_local!(static KNOWN: RefCell<HashMap<String, Option<Zone>>> = RefCell::default());

impl Zone {
    /// The zone that a name or an offset stands for.
    pub fn named(s: &str) -> Option<Zone> {
        let name = match parse_zone(s)? {
            ZoneName::Offset(m) => return Some(Zone::Offset(m)),
            ZoneName::Name(n) => n,
        };
        let key = name.to_ascii_lowercase();
        if let Some(z) = KNOWN.with_borrow(|k| k.get(&key).cloned()) {
            return z;
        }
        let z = if key == "utc" {
            Some(Named { name: "UTC".into(), primary: "UTC".into(), rules: None })
        } else {
            system::find(name).map(|(name, primary, rules)| {
                let utc = matches!(&primary[..], "Etc/UTC" | "Etc/GMT" | "Etc/UCT" | "GMT" | "UCT");
                Named { name, primary: if utc { "UTC".into() } else { primary }, rules: Some(rules) }
            })
        };
        let z = z.map(|z| Zone::Named(Rc::new(z)));
        KNOWN.with_borrow_mut(|k| k.insert(key, z.clone()));
        z
    }
    /// The one that this machine is in.
    pub fn local() -> Zone {
        system::local().and_then(|n| Zone::named(&n)).unwrap_or_else(|| Zone::named("UTC").unwrap())
    }
    pub fn id(&self) -> String {
        match self {
            Zone::Offset(m) => offset_text(*m as i128 * Unit::Minute.len()),
            Zone::Named(n) => n.name.clone(),
        }
    }
    pub fn same(&self, o: &Zone) -> bool {
        match (self, o) {
            (Zone::Offset(a), Zone::Offset(b)) => a == b,
            (Zone::Named(a), Zone::Named(b)) => a.primary == b.primary,
            _ => false,
        }
    }
    fn rules(&self) -> Option<&dyn Rules> {
        match self {
            Zone::Named(n) => n.rules.as_deref(),
            _ => None,
        }
    }
    /// How far the clocks are ahead of UTC at a moment, in nanoseconds as all here.
    pub fn offset(&self, at: i128) -> i128 {
        match self {
            Zone::Offset(m) => *m as i128 * Unit::Minute.len(),
            _ => self.rules().map_or(0, |r| r.offset(at.div_euclid(SECOND) as i64) as i128 * SECOND),
        }
    }
    /// What the clocks show at a moment.
    pub fn local_time(&self, at: i128) -> DateTime {
        DateTime::of_utc(at + self.offset(at))
    }
    pub fn next(&self, at: i128) -> Option<i128> {
        let t = self.rules()?.next(at.div_euclid(SECOND) as i64)? as i128 * SECOND;
        (t <= LAST).then_some(t)
    }
    pub fn last(&self, at: i128) -> Option<i128> {
        // Rounded up: a change earlier in the same second is before it.
        let t = self.rules()?.last(-(-at).div_euclid(SECOND) as i64)? as i128 * SECOND;
        (t >= -LAST).then_some(t)
    }
    /// The offsets a day before and a day after a local time.
    fn around(&self, t: i128) -> (i128, i128) {
        (self.offset(t - DAY), self.offset(t + DAY))
    }
    /// The moments at which the clocks show a time: one, or two when they are put back, or none when forward.
    pub fn moments(&self, t: DateTime) -> Vec<i128> {
        let t = t.utc();
        let (a, b) = self.around(t);
        let mut all: Vec<_> = [t - a, t - b].into_iter().filter(|&m| m + self.offset(m) == t).collect();
        all.sort();
        all.dedup();
        all
    }
    /// The moments before and after the gap, for a time that the clocks leap over.
    pub fn leapt(&self, t: DateTime) -> (i128, i128) {
        let t = t.utc();
        let (a, b) = self.around(t);
        (t - b, t - a)
    }
    /// The first moment after the gap that the time is in.
    pub fn after_gap(&self, t: DateTime) -> i128 {
        let t = t.utc();
        let mut at = t - 2 * DAY;
        while let Some(n) = self.next(at) {
            if n + self.offset(n) > t {
                return n;
            }
            at = n;
        }
        t
    }
}

/// The time zones of ICU, which has been part of Windows since version 1903. Its rules are as old as its
/// copy of the database: 2022g in Windows 11 of 2026, so what countries have changed since is not in it.
#[cfg(windows)]
mod system {
    use super::Rules;
    use std::cell::OnceCell;
    use std::ffi::{CStr, c_char, c_void};

    unsafe extern "system" {
        fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
        fn GetProcAddress(library: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    /// Look in the folder of the system and nowhere else.
    const SYSTEM32: u32 = 0x800;

    type Calendar = *mut c_void;
    struct Icu {
        open: unsafe extern "C" fn(*const u16, i32, *const c_char, i32, &mut i32) -> Calendar,
        close: unsafe extern "C" fn(Calendar),
        set: unsafe extern "C" fn(Calendar, f64, &mut i32),
        get: unsafe extern "C" fn(Calendar, i32, &mut i32) -> i32,
        change: unsafe extern "C" fn(Calendar, i32, &mut f64, &mut i32) -> i8,
        primary: unsafe extern "C" fn(*const u16, i32, *mut u16, i32, *mut i8, &mut i32) -> i32,
        local: unsafe extern "C" fn(*mut u16, i32, &mut i32) -> i32,
        names: Vec<String>,
    }

    thread_local!(static ICU: OnceCell<Option<&'static Icu>> = const { OnceCell::new() });

    fn icu() -> Option<&'static Icu> {
        ICU.with(|i| *i.get_or_init(|| unsafe { load() }.map(|i| &*Box::leak(Box::new(i)))))
    }
    /// SAFETY: the functions have been as in Windows' own icu.h ever since.
    unsafe fn load() -> Option<Icu> {
        let name: Vec<u16> = "icu.dll\0".encode_utf16().collect();
        unsafe {
            let library = LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), SYSTEM32);
            if library.is_null() {
                return None;
            }
            let find = |name: &CStr| Some(GetProcAddress(library, name.as_ptr())).filter(|f| !f.is_null());
            macro_rules! f {
                ($name:literal) => {
                    std::mem::transmute::<*mut c_void, _>(find($name)?)
                };
            }
            let all: unsafe extern "C" fn(&mut i32) -> *mut c_void = f!(c"ucal_openTimeZones");
            let next: unsafe extern "C" fn(*mut c_void, *mut i32, &mut i32) -> *const c_char = f!(c"uenum_next");
            let done: unsafe extern "C" fn(*mut c_void) = f!(c"uenum_close");
            let (mut names, mut e) = (Vec::new(), 0);
            let list = all(&mut e);
            while e <= 0 {
                let n = next(list, std::ptr::null_mut(), &mut e);
                if n.is_null() {
                    break;
                }
                names.push(CStr::from_ptr(n).to_string_lossy().into_owned());
            }
            done(list);
            // What ICU has beyond the names of IANA.
            names.retain(|n| !(n.len() == 3 && n.bytes().all(|c| c.is_ascii_uppercase()) && !KEPT.contains(&&n[..])) && !n.starts_with("SystemV/") && n != "Etc/Unknown");
            Some(Icu {
                open: f!(c"ucal_open"),
                close: f!(c"ucal_close"),
                set: f!(c"ucal_setMillis"),
                get: f!(c"ucal_get"),
                change: f!(c"ucal_getTimeZoneTransitionDate"),
                primary: f!(c"ucal_getCanonicalTimeZoneID"),
                local: f!(c"ucal_getDefaultTimeZone"),
                names,
            })
        }
    }
    const KEPT: [&str; 12] = ["CET", "EET", "EST", "GMT", "HST", "MET", "MST", "PRC", "ROC", "ROK", "UCT", "WET"];

    fn text(f: impl FnOnce(*mut u16, i32, &mut i32) -> i32) -> Option<String> {
        let (mut buf, mut e) = ([0u16; 128], 0);
        let n = f(buf.as_mut_ptr(), 128, &mut e);
        (e <= 0 && n > 0).then(|| String::from_utf16_lossy(&buf[..n.min(128) as usize]))
    }
    pub fn local() -> Option<String> {
        let icu = icu()?;
        text(|to, n, e| unsafe { (icu.local)(to, n, e) })
    }
    pub fn find(name: &str) -> Option<(String, String, Box<dyn Rules>)> {
        let icu = icu()?;
        let name = icu.names.iter().find(|n| n.eq_ignore_ascii_case(name))?;
        let id: Vec<u16> = name.encode_utf16().collect();
        let n = id.len() as i32;
        let primary = text(|to, len, e| unsafe { (icu.primary)(id.as_ptr(), n, to, len, std::ptr::null_mut(), e) }).unwrap_or_else(|| name.clone());
        let mut e = 0;
        // 1: the Gregorian calendar.
        let calendar = unsafe { (icu.open)(id.as_ptr(), n, c"en_US".as_ptr(), 1, &mut e) };
        (e <= 0 && !calendar.is_null()).then(|| (name.clone(), primary, Box::new(Place { icu, calendar }) as Box<dyn Rules>))
    }

    /// A calendar of ICU's, for what it knows of its time zone.
    struct Place {
        icu: &'static Icu,
        calendar: Calendar,
    }
    impl Place {
        fn change(&self, mut at: i64, back: bool) -> Option<i64> {
            loop {
                let (mut e, mut to) = (0, 0.0);
                unsafe { (self.icu.set)(self.calendar, at as f64 * 1000.0, &mut e) };
                let found = unsafe { (self.icu.change)(self.calendar, if back { 2 } else { 0 }, &mut to, &mut e) };
                if e > 0 || found == 0 || to.abs() > 8.64e15 {
                    return None;
                }
                at = (to / 1000.0) as i64;
                // Some changes are only of the name.
                if self.offset(at) != self.offset(at - 1) {
                    return Some(at);
                }
            }
        }
    }
    impl Rules for Place {
        fn offset(&self, at: i64) -> i64 {
            let mut e = 0;
            unsafe { (self.icu.set)(self.calendar, at as f64 * 1000.0, &mut e) };
            // 15 and 16: the offset of the zone, and what summer time adds.
            [15, 16].into_iter().map(|f| unsafe { (self.icu.get)(self.calendar, f, &mut e) } as i64).sum::<i64>() / 1000
        }
        fn next(&self, at: i64) -> Option<i64> {
            self.change(at, false)
        }
        fn last(&self, at: i64) -> Option<i64> {
            self.change(at, true)
        }
    }
    impl Drop for Place {
        fn drop(&mut self) {
            unsafe { (self.icu.close)(self.calendar) };
        }
    }
}

#[cfg(unix)]
mod system {
    use super::{Rules, files};
    use std::path::Path;

    const AT: &str = "/usr/share/zoneinfo";

    pub fn local() -> Option<String> {
        if let Ok(t) = std::env::var("TZ") {
            let t = t.trim_start_matches(':');
            if let Some(n) = files::name(Path::new(AT), t) {
                return Some(n);
            }
        }
        let to = std::fs::canonicalize("/etc/localtime").ok()?;
        let to = to.to_str()?;
        // macOS has it in a folder of another name, which begins with this one.
        let rest = &to[to.find("/zoneinfo")? + 1..];
        files::name(Path::new(AT), &rest[rest.find('/')? + 1..]).or_else(|| std::fs::read_to_string("/etc/timezone").ok().map(|t| t.trim().to_string()))
    }
    pub fn find(name: &str) -> Option<(String, String, Box<dyn Rules>)> {
        files::find(Path::new(AT), name)
    }
}

#[cfg(not(any(unix, windows)))]
mod system {
    pub fn local() -> Option<String> {
        None
    }
    pub fn find(_: &str) -> Option<(String, String, Box<dyn super::Rules>)> {
        None
    }
}

/// The files of the time zone database, as RFC 9636 has them.
#[cfg(any(unix, test))]
mod files {
    use super::Rules;
    use crate::builtins::date::{date_of, days};
    use std::path::Path;

    /// The name of a zone as its file is called, whatever its case here.
    pub fn name(root: &Path, name: &str) -> Option<String> {
        let (mut at, mut out) = (root.to_path_buf(), Vec::new());
        for part in name.split('/') {
            let found = std::fs::read_dir(&at).ok()?.flatten().filter_map(|e| e.file_name().into_string().ok()).find(|n| n.eq_ignore_ascii_case(part))?;
            at.push(&found);
            out.push(found);
        }
        let out = out.join("/");
        let other = ["posix/", "right/", "posixrules", "localtime", "Factory"].iter().any(|o| out.starts_with(o));
        (!other && at.is_file()).then_some(out)
    }
    pub fn find(root: &Path, id: &str) -> Option<(String, String, Box<dyn Rules>)> {
        let name = name(root, id)?;
        let table = Table::read(&std::fs::read(root.join(&name)).ok()?)?;
        let list = |f: &str| std::fs::read_to_string(root.join(f)).unwrap_or_default();
        // A zone that a country has to itself is no other's, even where the files make it a link.
        let own = list("zone.tab").lines().any(|l| !l.starts_with('#') && l.split('\t').nth(2) == Some(&name));
        let mut primary = name.clone();
        if !own {
            for l in list("tzdata.zi").lines() {
                let mut w = l.split(' ');
                if let (Some("L"), Some(to), Some(from)) = (w.next(), w.next(), w.next()) {
                    if from == name {
                        primary = to.to_string();
                    }
                }
            }
        }
        Some((name, primary, Box::new(table)))
    }

    /// The changes that are listed, and the rule for what comes after.
    #[derive(Debug)]
    pub struct Table {
        /// The offset before the first change.
        first: i64,
        /// When, and the offset from then on.
        list: Vec<(i64, i64)>,
        /// Where the list ends and the rule takes over: maybe at a change of the name only, which is not in the list.
        end: i64,
        rule: Option<Rule>,
    }

    /// Winter and summer time, and when each begins: the day, and the second of that day by the clock.
    #[derive(Debug)]
    struct Rule {
        offsets: [i64; 2],
        from: [(Day, i64); 2],
    }
    #[derive(Debug, Clone, Copy)]
    enum Day {
        /// Of a month from 1, which one of such a day of the week. 5 is the last.
        Week(i64, i64, i64),
        /// Of the year, from 1, and February 29 never counts.
        Fixed(i64),
        /// Of the year, from 0.
        Count(i64),
    }

    impl Day {
        fn of(self, y: i64) -> i64 {
            let first = days(y, 0, 1);
            match self {
                Day::Count(n) => first + n,
                Day::Fixed(n) => first + n - 1 + (n >= 60 && crate::builtins::temporal::iso::leap(y)) as i64,
                Day::Week(m, w, d) => {
                    let (start, end) = (days(y, m - 1, 1), days(y, m, 1));
                    let n = start + (d - (start + 4)).rem_euclid(7) + (w - 1) * 7;
                    if n >= end { n - 7 } else { n }
                }
            }
        }
    }

    impl Table {
        pub fn read(b: &[u8]) -> Option<Table> {
            let big = |at: usize, n: usize| Some(b.get(at..at + n)?.iter().enumerate().fold(0i64, |x, (i, c)| if i == 0 { *c as i8 as i64 } else { x << 8 | *c as i64 }));
            let head = |at: usize| {
                if b.get(at..at + 4)? != b"TZif" {
                    return None;
                }
                let mut n = [0usize; 6];
                for (i, n) in n.iter_mut().enumerate() {
                    *n = big(at + 20 + i * 4, 4)? as usize;
                }
                Some(n)
            };
            // The old form comes first, with times of four bytes.
            let [ut, std, leaps, times, types, chars] = head(0)?;
            let (mut at, mut size) = (44, 4);
            let mut n = [ut, std, leaps, times, types, chars];
            if *b.get(4)? >= b'2' {
                let skip = 44 + times * 5 + types * 6 + chars + leaps * 8 + std + ut;
                n = head(skip)?;
                (at, size) = (skip + 44, 8);
            }
            let [ut, std, leaps, times, types, chars] = n;
            let kinds = at + times * size;
            let offsets = kinds + times;
            let offset = |k: usize| big(offsets + k * 6, 4);
            let mut t = Table { first: offset(0)?, list: Vec::new(), end: i64::MIN, rule: None };
            for i in 0..times {
                let (when, to) = (big(at + i * size, size)?, offset(*b.get(kinds + i)? as usize)?);
                t.end = when;
                if when < -8_640_000_000_000 {
                    t.first = to;
                } else if to != t.list.last().map_or(t.first, |l| l.1) {
                    t.list.push((when, to));
                }
            }
            if size == 8 {
                let end = offsets + types * 6 + chars + leaps * 12 + std + ut;
                let text = std::str::from_utf8(b.get(end..)?).ok()?.trim_matches('\n');
                t.rule = rule(text);
                // The last may have been long ago, with the rule as it still is.
                if t.list.is_empty() {
                    if let Some(r) = t.rule.as_ref().filter(|r| r.offsets[0] == r.offsets[1]) {
                        t.first = r.offsets[0];
                    }
                }
            }
            Some(t)
        }
        /// The changes by the rule in the years around a time, in order.
        fn by_rule(&self, at: i64) -> Vec<(i64, i64)> {
            let Some(r) = self.rule.as_ref().filter(|r| r.offsets[0] != r.offsets[1]) else { return Vec::new() };
            let y = date_of(at.div_euclid(86400)).0;
            let mut out: Vec<_> = (y - 1..=y + 1)
                .flat_map(|y| [0, 1].map(|i| (r.from[i].0.of(y) * 86400 + r.from[i].1 - r.offsets[1 - i], r.offsets[i])))
                .filter(|c| c.0 > self.end)
                .collect();
            out.sort();
            // The rule may begin with a change to what the list ended with.
            if let (Some(l), Some(c)) = (self.list.last(), out.first()) {
                if c.1 == l.1 && c.0 - self.end < 366 * 86400 {
                    out.remove(0);
                }
            }
            out
        }
    }
    impl Rules for Table {
        fn offset(&self, at: i64) -> i64 {
            if at > self.end {
                if let Some(c) = self.by_rule(at).iter().rev().find(|c| c.0 <= at) {
                    return c.1;
                }
            }
            let n = self.list.partition_point(|l| l.0 <= at);
            if n == 0 { self.first } else { self.list[n - 1].1 }
        }
        fn next(&self, at: i64) -> Option<i64> {
            let n = self.list.partition_point(|l| l.0 <= at);
            match self.list.get(n) {
                Some(l) => Some(l.0),
                None => self.by_rule(at.max(self.end)).iter().map(|c| c.0).find(|c| *c > at),
            }
        }
        fn last(&self, at: i64) -> Option<i64> {
            if let Some(c) = self.by_rule(at).iter().rev().find(|c| c.0 < at) {
                return Some(c.0);
            }
            self.list.iter().rev().map(|l| l.0).find(|l| *l < at)
        }
    }

    /// A rule as POSIX writes them in `TZ`: `CET-1CEST,M3.5.0,M10.5.0/3`.
    fn rule(s: &str) -> Option<Rule> {
        fn name(s: &str) -> Option<&str> {
            match s.strip_prefix('<') {
                Some(r) => Some(&r[r.find('>')? + 1..]),
                None => Some(s.trim_start_matches(|c: char| c.is_ascii_alphabetic())),
            }
        }
        /// Hours, minutes and seconds, in seconds.
        fn time(s: &str) -> Option<i64> {
            let (sign, s) = s.strip_prefix('-').map_or((1, s), |r| (-1, r));
            let mut t = 0;
            for (i, p) in s.trim_start_matches('+').split(':').enumerate().take(3) {
                t += p.parse::<i64>().ok()? * [3600, 60, 1][i];
            }
            Some(sign * t)
        }
        let mut parts = s.split(',');
        let rest = name(parts.next()?)?;
        let n = rest.find(|c: char| c.is_ascii_alphabetic() || c == '<').unwrap_or(rest.len());
        let winter = -time(&rest[..n])?;
        if n == rest.len() {
            return Some(Rule { offsets: [winter; 2], from: [(Day::Count(0), 0); 2] });
        }
        let rest = name(&rest[n..])?;
        let summer = if rest.is_empty() { winter + 3600 } else { -time(rest)? };
        let mut day = || {
            let p = parts.next()?;
            let (d, t) = p.split_once('/').map_or((p, Some(7200)), |(d, t)| (d, time(t)));
            let d = if let Some(d) = d.strip_prefix('M') {
                let n: Vec<i64> = d.split('.').filter_map(|n| n.parse().ok()).collect();
                let [m, w, d] = n[..] else { return None };
                Day::Week(m, w, d)
            } else if let Some(d) = d.strip_prefix('J') {
                Day::Fixed(d.parse().ok()?)
            } else {
                Day::Count(d.parse().ok()?)
            };
            Some((d, t?))
        };
        let (to_summer, to_winter) = (day()?, day()?);
        Some(Rule { offsets: [winter, summer], from: [to_winter, to_summer] })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// A file with these changes and this rule.
        pub fn file(list: &[(i64, u8)], offsets: &[i32], rule: &str) -> Vec<u8> {
            let mut out = Vec::new();
            for size in [4, 8] {
                out.extend(b"TZif2");
                out.extend([0; 15]);
                for n in [0, 0, 0, list.len(), offsets.len(), 4] {
                    out.extend((n as u32).to_be_bytes());
                }
                list.iter().for_each(|l| out.extend(&l.0.to_be_bytes()[8 - size..]));
                out.extend(list.iter().map(|l| l.1));
                for o in offsets {
                    out.extend(o.to_be_bytes());
                    out.extend([0, 0]);
                }
                out.extend(b"ABC\0");
            }
            out.extend(format!("\n{rule}\n").as_bytes());
            out
        }

        #[test]
        fn changes() {
            let day = |y, m, d| days(y, m, d) * 86400;
            let t = Table::read(&file(&[(-9e12 as i64, 0), (day(1950, 0, 1), 1), (day(1960, 0, 1), 1), (day(1996, 9, 27) + 3600, 1)], &[561, 3600], "CET-1CEST,M3.5.0,M10.5.0/3")).unwrap();
            assert_eq!((t.first, t.list.len()), (561, 1));
            assert_eq!(t.offset(day(1949, 11, 31)), 561);
            let (spring, autumn) = (day(2024, 2, 31) + 3600, day(2024, 9, 27) + 3600);
            assert_eq!([spring - 1, spring, autumn - 1, autumn].map(|x| t.offset(x)), [3600, 7200, 7200, 3600]);
            assert_eq!((t.next(spring - 1), t.next(spring), t.last(autumn), t.last(autumn + 1)), (Some(spring), Some(autumn), Some(spring), Some(autumn)));
            assert_eq!((t.next(day(1900, 0, 1)), t.last(day(1950, 0, 1)), t.last(day(1950, 0, 2))), (Some(day(1950, 0, 1)), None, Some(day(1950, 0, 1))));
            assert!(Table::read(b"something else").is_none());
            // The last change of the list was a week before the rule would have it.
            let t = Table::read(&file(&[(day(1995, 2, 26), 1), (day(1995, 9, 22) + 3600, 0)], &[0, 3600], "GMT0BST,M3.5.0/1,M10.5.0")).unwrap();
            assert_eq!(t.next(day(1995, 9, 23)), Some(day(1996, 2, 31) + 3600));
            // There was no summer time in the year before the rule begins.
            let t = Table::read(&file(&[(day(1999, 2, 28), 1), (day(1999, 9, 31), 0), (day(2001, 0, 2), 0)], &[0, 3600], "GMT0BST,M3.5.0/1,M10.5.0")).unwrap();
            assert_eq!((t.offset(day(2000, 6, 1)), t.offset(day(2001, 6, 1)), t.next(day(1999, 10, 1))), (0, 3600, Some(day(2001, 2, 25) + 3600)));
        }

        #[test]
        fn rules() {
            let r = rule("<-03>3<-02>,M3.5.0/-2,M10.5.0/-1").unwrap();
            assert_eq!((r.offsets, r.from[1].1), ([-10800, -7200], -7200));
            let r = rule("IST-1GMT0,J60/0,300/1:30").unwrap();
            assert_eq!(r.offsets, [3600, 0]);
            assert_eq!((r.from[1].0.of(2024), r.from[1].0.of(2023)), (days(2024, 2, 1), days(2023, 2, 1)));
            assert_eq!((r.from[0].0.of(2024), r.from[0].1), (days(2024, 0, 301), 5400));
            assert_eq!(rule("UTC0").unwrap().offsets, [0, 0]);
            assert!(rule("").is_none() && rule("AAA0BBB").is_none() && rule("AAA0BBB,M1.2,M3").is_none());
        }

        #[test]
        fn folders() {
            let root = std::env::temp_dir().join(format!("brio-zones-{}", std::process::id()));
            std::fs::create_dir_all(root.join("Europe")).unwrap();
            let data = file(&[], &[0], "GMT0");
            for n in ["Europe/Here", "Europe/There", "Europe/Own", "Factory"] {
                std::fs::write(root.join(n), &data).unwrap();
            }
            std::fs::write(root.join("tzdata.zi"), "# version\nL Europe/Here Europe/There\nL Europe/Here Europe/Own\n").unwrap();
            std::fs::write(root.join("zone.tab"), "#codes\nXX\t+0000\tEurope/Own\n").unwrap();
            let names = |n| find(&root, n).map(|z| (z.0, z.1));
            assert_eq!(names("europe/there"), Some(("Europe/There".into(), "Europe/Here".into())));
            assert_eq!(names("EUROPE/OWN"), Some(("Europe/Own".into(), "Europe/Own".into())));
            assert_eq!([names("Factory"), names("Europe"), names("Europe/Nowhere"), names("zone.tab")], [const { None }; 4]);
            std::fs::remove_dir_all(root).unwrap();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(y: i64, m: i64, d: i64, hour: i128) -> DateTime {
        Date::new(y, m, d).at(hour * Unit::Hour.len())
    }

    #[test]
    fn fixed() {
        let z = Zone::named("-0130").unwrap();
        assert_eq!((z.id(), z.offset(0), z.next(0), z.last(0)), ("-01:30".into(), -5_400_000_000_000, None, None));
        let utc = Zone::named("utc").unwrap();
        assert_eq!((utc.id(), utc.offset(0), utc.next(0)), ("UTC".into(), 0, None));
        assert!(!utc.same(&z) && z.same(&Zone::Offset(-90)) && Zone::named("Nowhere/Special").is_none());
        assert!(!Zone::local().id().is_empty());
    }

    /// The rules of the system, where it has any.
    #[test]
    fn places() {
        let Some(z) = Zone::named("america/new_york") else { return };
        assert_eq!(z.id(), "America/New_York");
        let hour = Unit::Hour.len();
        assert_eq!((z.offset(at(2024, 1, 1, 0).utc()), z.offset(at(2024, 7, 1, 0).utc()), z.offset(at(2050, 7, 1, 0).utc())), (-5 * hour, -4 * hour, -4 * hour));
        // Put forward on March 10, 2024, and back on November 3.
        let gap = at(2024, 3, 10, 2);
        let change = at(2024, 3, 10, 7).utc();
        assert!(z.moments(gap).is_empty());
        assert_eq!(z.leapt(gap), (change - hour, change));
        assert_eq!(z.after_gap(gap), change);
        let twice = z.moments(at(2024, 11, 3, 1));
        assert_eq!(twice, [at(2024, 11, 3, 5).utc(), at(2024, 11, 3, 6).utc()]);
        assert_eq!((z.next(change), z.next(change - 1), z.last(change + 1), z.last(twice[1])), (Some(twice[1]), Some(change), Some(change), Some(change)));
        assert_eq!(z.last(-LAST), None);
        assert!(Zone::named("US/Eastern").is_none_or(|e| e.same(&z)));
        assert!(Zone::named("Etc/GMT").is_none_or(|e| e.same(&Zone::named("UTC").unwrap())));
        assert!(Zone::named("PST").is_none());
        // (Some systems leave out the names that are only there for old programs, and this is one.)
        assert!(Zone::named("EST").is_none_or(|e| e.offset(change) == -5 * hour));
    }
}
