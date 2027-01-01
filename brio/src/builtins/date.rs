//! Date.

use crate::atoms::*;
use crate::realm::P;
use crate::value::*;
use crate::vm::Vm;

const DAY: f64 = 86_400_000.0;
const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// Days since 1970 of a date.
pub fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = y + m.div_euclid(12);
    let m = m.rem_euclid(12) + 1;
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468 + d - 1
}
/// Year, month from 0 and day, so many days from 1970.
pub fn date_of(day: i64) -> (i64, i64, i64) {
    let z = day + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 2 } else { mp - 10 };
    (yoe + era * 400 + (m < 2) as i64, m, doy - (153 * mp + 2) / 5 + 1)
}
/// Year, month from 0, day, hour, minute, second, millisecond, weekday.
fn fields(t: f64) -> [i64; 8] {
    let day = (t / DAY).floor();
    let ms = (t - day * DAY) as i64;
    let (y, m, d) = date_of(day as i64);
    [y, m, d, ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000, (day as i64 + 4).rem_euclid(7)]
}
fn time(y: f64, mo: f64, d: f64, h: f64, mi: f64, s: f64, ms: f64) -> f64 {
    let all = [y, mo, d, h, mi, s, ms];
    if all.iter().any(|x| !x.is_finite()) || y.abs() > 4e5 || mo.abs() > 4e6 {
        return f64::NAN;
    }
    let [y, mo, d, h, mi, s, ms] = all.map(f64::trunc);
    (days(y as i64, mo as i64, 1) as f64 + d - 1.0) * DAY + h * 3_600_000.0 + mi * 60_000.0 + s * 1000.0 + ms
}
fn clip(t: f64) -> f64 {
    if t.is_finite() && t.abs() <= 8.64e15 { t.trunc() + 0.0 } else { f64::NAN }
}

unsafe extern "C" {
    #[cfg(windows)]
    fn _localtime64_s(tm: *mut i32, t: *const i64) -> i32;
    #[cfg(unix)]
    fn localtime_r(t: *const i64, tm: *mut i32) -> *mut i32;
    fn strftime(to: *mut u8, max: usize, format: *const std::ffi::c_char, tm: *const i32) -> usize;
}

/// The local time at a moment, as the system sees it: the parts, and the name of the zone.
fn system(t: f64) -> (f64, [i32; 16]) {
    // Years that not every system knows are taken for one like them.
    let y = fields(t)[0];
    let mut s = (t / 1000.0).floor() as i64;
    if !(1971..2037).contains(&y) {
        let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
        let first = days(y, 0, 1);
        let like = (1972..2036).rev().find(|&z| (z % 4 == 0) == leap && (days(z, 0, 1) - first) % 7 == 0).unwrap_or(2000);
        s += (days(like, 0, 1) - first) * 86400;
    }
    let mut tm = [0i32; 16];
    unsafe {
        #[cfg(windows)]
        _localtime64_s(tm.as_mut_ptr(), &s);
        #[cfg(unix)]
        localtime_r(&s, tm.as_mut_ptr());
    }
    let local = days(tm[5] as i64 + 1900, tm[4] as i64, tm[3] as i64) * 86400 + tm[2] as i64 * 3600 + tm[1] as i64 * 60 + tm[0] as i64;
    ((local - s) as f64 * 1000.0, tm)
}
/// How far the clock here is ahead of UTC at a time, in milliseconds.
pub fn offset(t: f64) -> f64 {
    if t.is_finite() { system(t).0 } else { 0.0 }
}
fn local(t: f64) -> f64 {
    t + offset(t)
}
fn utc(t: f64) -> f64 {
    if !t.is_finite() {
        return t;
    }
    // The offset before a change counts for times that do not exist, the first one for those twice.
    let a = offset(t - DAY);
    if offset(t - a) == a { t - a } else { t - offset(t - offset(t + DAY)).min(offset(t - a)) }
}
fn zone(t: f64) -> String {
    let tm = system(t).1;
    let mut buf = [0u8; 80];
    let n = unsafe { strftime(buf.as_mut_ptr(), 80, c"%Z".as_ptr(), tm.as_ptr()) };
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

pub fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_millis() as f64)
}

/// The number at the start of a text, of so many digits.
fn num(s: &mut &str, n: usize) -> Option<f64> {
    let d = s.get(..n)?;
    if !d.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    *s = &s[n..];
    d.parse().ok()
}
fn iso(mut s: &str) -> Option<f64> {
    let eat = |s: &mut &str, c: char| {
        let y = s.starts_with(c);
        if y {
            *s = &s[1..];
        }
        y
    };
    let y = match s.as_bytes().first()? {
        b'+' | b'-' => {
            let neg = s.starts_with('-');
            s = &s[1..];
            let y = num(&mut s, 6)?;
            if neg && y == 0.0 {
                return None;
            }
            if neg { -y } else { y }
        }
        _ => num(&mut s, 4)?,
    };
    let (mut mo, mut d) = (1.0, 1.0);
    if eat(&mut s, '-') {
        mo = num(&mut s, 2)?;
        if eat(&mut s, '-') {
            d = num(&mut s, 2)?;
        }
    }
    let (mut h, mut mi, mut sec, mut ms) = (0.0, 0.0, 0.0, 0.0);
    let mut zone = Some(0.0);
    if eat(&mut s, 'T') || eat(&mut s, 't') || (s.len() > 1 && eat(&mut s, ' ')) {
        zone = None;
        h = num(&mut s, 2)?;
        if !eat(&mut s, ':') {
            return None;
        }
        mi = num(&mut s, 2)?;
        if eat(&mut s, ':') {
            sec = num(&mut s, 2)?;
            if eat(&mut s, '.') || eat(&mut s, ',') {
                let n = s.bytes().take_while(|b| b.is_ascii_digit()).count();
                if n == 0 {
                    return None;
                }
                ms = (format!("0.{}", &s[..n]).parse::<f64>().ok()? * 1000.0 + 1e-6).floor();
                s = &s[n..];
            }
        }
        if eat(&mut s, 'Z') || eat(&mut s, 'z') {
            zone = Some(0.0);
        } else if s.starts_with(['+', '-']) {
            let sign = if s.starts_with('-') { -1.0 } else { 1.0 };
            s = &s[1..];
            let a = num(&mut s, 2)?;
            eat(&mut s, ':');
            zone = Some(sign * (a * 60.0 + num(&mut s, 2)?));
        }
    }
    let last = days(y as i64, mo as i64, 1) - days(y as i64, mo as i64 - 1, 1);
    if !s.is_empty() || !(1.0..=12.0).contains(&mo) || d < 1.0 || d > last as f64 || h > 24.0 || mi > 59.0 || sec > 59.0 || (h == 24.0 && mi + sec + ms > 0.0) {
        return None;
    }
    let t = time(y, mo - 1.0, d, h, mi, sec, ms);
    Some(match zone {
        Some(z) => t - z * 60_000.0,
        None => utc(t),
    })
}
/// Dates as people and other programs write them.
fn loose(s: &str) -> Option<f64> {
    let s = s.trim();
    let (mut y, mut mo, mut hms, mut zone, mut pm) = (None, None, None::<[f64; 4]>, None, None);
    let d;
    let mut nums: Vec<(f64, usize)> = Vec::new();
    let b: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == '(' {
            let mut deep = 0;
            while i < b.len() {
                deep += (b[i] == '(') as i32 - (b[i] == ')') as i32;
                i += 1;
                if deep == 0 {
                    break;
                }
            }
        } else if c.is_ascii_digit() {
            let from = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            let n: f64 = b[from..i].iter().collect::<String>().parse().ok()?;
            if b.get(i) == Some(&':') && hms.is_none() {
                let mut t = [n, 0.0, 0.0, 0.0];
                for v in t.iter_mut().skip(1).take(2) {
                    if b.get(i) != Some(&':') {
                        break;
                    }
                    i += 1;
                    let from = i;
                    while i < b.len() && b[i].is_ascii_digit() {
                        i += 1;
                    }
                    *v = b[from..i].iter().collect::<String>().parse().ok()?;
                }
                if b.get(i) == Some(&'.') {
                    let from = i;
                    i += 1;
                    while i < b.len() && b[i].is_ascii_digit() {
                        i += 1;
                    }
                    t[3] = (format!("0{}", b[from..i].iter().collect::<String>()).parse::<f64>().ok()? * 1000.0).floor();
                }
                hms = Some(t);
            } else {
                nums.push((n, i - from));
            }
        } else if c.is_alphabetic() {
            let from = i;
            while i < b.len() && (b[i].is_alphabetic() || b[i] == '.') {
                i += 1;
            }
            let w = b[from..i].iter().collect::<String>().to_lowercase();
            let w = w.trim_end_matches('.');
            if let Some(m) = MONTHS.iter().position(|m| w.len() >= 3 && m.to_lowercase().starts_with(w)) {
                mo = Some(m as f64);
            } else if w == "am" || w == "pm" {
                pm = Some(w == "pm");
            } else if matches!(w, "z" | "gmt" | "utc" | "ut") {
                zone = Some(zone.unwrap_or(0.0));
            } else if let Some(z) = ["edt", "est", "cdt", "cst", "mdt", "mst", "pdt", "pst"].iter().position(|z| *z == w) {
                zone = Some([-240.0, -300.0, -300.0, -360.0, -360.0, -420.0, -420.0, -480.0][z]);
            } else if !(DAYS.iter().any(|d| w.len() >= 3 && d.to_lowercase().starts_with(w)) || (w == "t" && !nums.is_empty())) {
                return None;
            }
        } else if (c == '+' || c == '-') && (hms.is_some() || zone.is_some()) && b.get(i + 1).is_some_and(|c| c.is_ascii_digit()) {
            i += 1;
            let mut digits = String::new();
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == ':') {
                if b[i] != ':' {
                    digits.push(b[i]);
                }
                i += 1;
            }
            let n: f64 = digits.parse().ok()?;
            let m = if digits.len() <= 2 { n * 60.0 } else { (n / 100.0).floor() * 60.0 + n % 100.0 };
            zone = Some(if c == '-' { -m } else { m });
        } else {
            i += 1;
        }
    }
    let mut it = nums.into_iter();
    let first = it.next()?;
    if first.1 >= 3 || first.0 > 31.0 {
        // The year first.
        y = Some(first.0);
        if mo.is_none() {
            mo = it.next().map(|n| n.0 - 1.0);
        }
        d = it.next().map(|n| n.0);
    } else if mo.is_some() {
        d = Some(first.0);
    } else {
        mo = Some(first.0 - 1.0);
        d = it.next().map(|n| n.0);
    }
    if y.is_none() {
        y = it.next().map(|n| if n.1 <= 2 { n.0 + if n.0 < 50.0 { 2000.0 } else { 1900.0 } } else { n.0 });
    }
    let (y, mo, d) = (y.unwrap_or(2001.0), mo?, d.unwrap_or(1.0));
    let mut t = hms.unwrap_or([0.0; 4]);
    if let Some(pm) = pm {
        if t[0] > 12.0 {
            return None;
        }
        t[0] = t[0] % 12.0 + if pm { 12.0 } else { 0.0 };
    }
    if !(0.0..12.0).contains(&mo) || !(1.0..=31.0).contains(&d) || t[0] > 24.0 || t[1] > 59.0 || t[2] > 59.0 {
        return None;
    }
    let t = time(y, mo, d, t[0], t[1], t[2], t[3]);
    Some(match zone {
        Some(z) => t - z * 60_000.0,
        None => utc(t),
    })
}
fn parse(s: &str) -> f64 {
    // There is no year before the year 0 that is the year 0.
    if s.trim_start().starts_with("-000000") {
        return f64::NAN;
    }
    clip(iso(s.trim()).or_else(|| loose(s)).unwrap_or(f64::NAN))
}

fn year(y: i64) -> String {
    if y < 0 { format!("-{:06}", -y) } else { format!("{y:04}") }
}
fn date_text(f: &[i64; 8]) -> String {
    format!("{} {} {:02} {}", &DAYS[f[7] as usize][..3], &MONTHS[f[1] as usize][..3], f[2], year(f[0]))
}
fn time_text(t: f64, f: &[i64; 8]) -> String {
    let o = (offset(t) / 60_000.0) as i64;
    let name = zone(t);
    let name = if name.is_empty() { name } else { format!(" ({name})") };
    format!("{:02}:{:02}:{:02} GMT{}{:02}{:02}{name}", f[3], f[4], f[5], if o < 0 { '-' } else { '+' }, o.abs() / 60, o.abs() % 60)
}
fn iso_text(t: f64) -> String {
    let f = fields(t);
    let y = if (0..=9999).contains(&f[0]) { format!("{:04}", f[0]) } else { format!("{}{:06}", if f[0] < 0 { '-' } else { '+' }, f[0].abs()) };
    format!("{y}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z", f[1] + 1, f[2], f[3], f[4], f[5], f[6])
}

fn this_time(vm: &mut Vm, v: Value) -> Res<f64> {
    match v.to_obj().map(|o| unsafe { &(*o.0).data }) {
        Some(Data::Date(t)) => Ok(*t),
        _ => vm.type_err("this is not a Date object."),
    }
}
fn from_parts(vm: &mut Vm, args: Args) -> Res<f64> {
    let mut p = [f64::NAN, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
    for (i, &v) in args.all().iter().take(7).enumerate() {
        p[i] = vm.to_num(v)?;
    }
    if p[0].is_finite() && (0.0..=99.0).contains(&p[0].trunc()) {
        p[0] = 1900.0 + p[0].trunc();
    }
    Ok(time(p[0], p[1], p[2], p[3], p[4], p[5], p[6]))
}
/// Set some of the parts, from a place on.
fn set(vm: &mut Vm, this: Value, args: Args, from: usize, most: usize, is_utc: bool) -> Res {
    let t = this_time(vm, this)?;
    let mut given = Vec::new();
    for &v in args.all().iter().take(most) {
        given.push(vm.to_num(v)?);
    }
    if given.is_empty() {
        given.push(f64::NAN);
    }
    let base = if t.is_nan() {
        if from != 0 {
            return Ok(Value::double(f64::NAN));
        }
        0.0
    } else if is_utc {
        t
    } else {
        local(t)
    };
    let mut p = fields(base).map(|x| x as f64);
    given.iter().enumerate().for_each(|(i, &x)| p[from + i] = x);
    let n = time(p[0], p[1], p[2], p[3], p[4], p[5], p[6]);
    let n = clip(if is_utc { n } else { utc(n) });
    this.as_obj().data = Data::Date(n);
    Ok(Value::num(n))
}

/// Which parts to show, out of what a caller asks for: weekday, year, month, day, hour, minute,
/// second; the clock with 12 hours.
fn locale(vm: &mut Vm, this: Value, args: Args, date: bool, clock: bool) -> Res {
    let t = this_time(vm, this)?;
    if t.is_nan() {
        return Ok(vm.str("Invalid Date"));
    }
    let mut want: [Option<String>; 7] = Default::default();
    let (mut h12, mut in_utc) = (true, false);
    if let Some(o) = args.get(1).to_obj() {
        for (i, n) in ["weekday", "year", "month", "day", "hour", "minute", "second"].iter().enumerate() {
            let v = vm.get_name(o, n)?;
            if !v.is_undef() {
                want[i] = Some(vm.to_text(v)?);
            }
        }
        let v = vm.get_name(o, "hour12")?;
        h12 = v.is_undef() || vm.truthy(v);
        let v = vm.get_name(o, "timeZone")?;
        in_utc = !v.is_undef() && vm.to_text(v)?.eq_ignore_ascii_case("utc");
    }
    let f = fields(if in_utc { t } else { local(t) });
    let none = want.iter().all(|w| w.is_none());
    if none || (date && !clock && want[..4].iter().all(|w| w.is_none())) {
        if date {
            for w in &mut want[1..4] {
                *w = Some("numeric".into());
            }
        }
    }
    if none || (clock && !date && want[4..].iter().all(|w| w.is_none())) {
        if clock {
            for w in &mut want[4..] {
                *w = Some("numeric".into());
            }
        }
    }
    let two = |w: &Option<String>, n: i64| if w.as_deref() == Some("2-digit") { format!("{:02}", n % 100) } else { n.to_string() };
    let day = want[3].as_ref().map(|_| two(&want[3], f[2]));
    let yr = want[1].as_ref().map(|_| two(&want[1], f[0]));
    let wd = want[0].as_ref().map(|w| if w == "long" { DAYS[f[7] as usize].to_string() } else { DAYS[f[7] as usize][..3].to_string() });
    let mut out = String::new();
    let words = matches!(want[2].as_deref(), Some("long" | "short" | "narrow"));
    if words {
        let m = MONTHS[f[1] as usize];
        let m = match want[2].as_deref() {
            Some("long") => m,
            Some("narrow") => &m[..1],
            _ => &m[..3],
        };
        let mut s = m.to_string();
        if let Some(d) = &day {
            s += &format!(" {d}");
        }
        if let Some(y) = &yr {
            s += &if day.is_some() { format!(", {y}") } else { format!(" {y}") };
        }
        out = wd.into_iter().chain([s]).collect::<Vec<_>>().join(", ");
    } else {
        let m = want[2].as_ref().map(|_| two(&want[2], f[1] + 1));
        let s = [m, day, yr].into_iter().flatten().collect::<Vec<_>>().join("/");
        out += &wd.into_iter().chain((!s.is_empty()).then_some(s)).collect::<Vec<_>>().join(", ");
    }
    if want[4..].iter().any(|w| w.is_some()) {
        let mut p = Vec::new();
        if want[4].is_some() {
            let h = if h12 { (f[3] + 11) % 12 + 1 } else { f[3] };
            p.push(if h12 { two(&want[4], h) } else { format!("{h:02}") });
        }
        for (i, w) in want.iter().enumerate().skip(5) {
            if w.is_some() {
                p.push(if p.is_empty() { f[i - 1].to_string() } else { format!("{:02}", f[i - 1]) });
            }
        }
        let mut s = p.join(":");
        if want[4].is_some() && h12 {
            s += if f[3] < 12 { " AM" } else { " PM" };
        }
        out = if out.is_empty() { s } else { format!("{out}{} {s}", if words && want[2].as_deref() == Some("long") { " at" } else { "," }) };
    }
    Ok(vm.str(&out))
}

pub fn setup(vm: &mut Vm) {
    let p = vm.proto_object(P::Date, P::Object);
    let c = vm.constructor(P::Date, "Date", 7, |vm, _, args| {
        if vm.new_target.is_undef() {
            let t = now();
            let f = fields(local(t));
            return Ok(vm.str(&format!("{} {}", date_text(&f), time_text(t, &f))));
        }
        let nt = vm.new_target;
        let t = match args.n {
            0 => now(),
            1 => {
                let v = args.get(0);
                match v.to_obj().map(|o| unsafe { &(*o.0).data }) {
                    Some(Data::Date(t)) => *t,
                    _ => {
                        let v = vm.to_prim(v, crate::convert::Hint::Any)?;
                        if v.is_str() { parse(&v.as_str().to_string()) } else { clip(vm.to_num(v)?) }
                    }
                }
            }
            _ => clip(utc(from_parts(vm, args)?)),
        };
        vm.object_for(nt, P::Date, Class::Date, Data::Date(t)).map(Value::obj)
    });
    vm.methods_on(
        c,
        &[
            ("now", 0, |_, _, _| Ok(Value::num(now()))),
            ("parse", 1, |vm, _, args| {
                let s = vm.to_text(args.get(0))?;
                Ok(Value::num(parse(&s)))
            }),
            ("UTC", 7, |vm, _, args| Ok(Value::num(clip(from_parts(vm, args)?)))),
        ],
    );
    macro_rules! get {
        ($($n:literal $u:literal $i:expr),*) => {
            vm.methods_on(p, &[$(
                ($n, 0, |vm, this, _| { let t = this_time(vm, this)?; Ok(if t.is_nan() { Value::num(t) } else { Value::num(fields(local(t))[$i] as f64) }) }),
                ($u, 0, |vm, this, _| { let t = this_time(vm, this)?; Ok(if t.is_nan() { Value::num(t) } else { Value::num(fields(t)[$i] as f64) }) }),
            )*])
        };
    }
    get!("getFullYear" "getUTCFullYear" 0, "getMonth" "getUTCMonth" 1, "getDate" "getUTCDate" 2, "getHours" "getUTCHours" 3, "getMinutes" "getUTCMinutes" 4,
        "getSeconds" "getUTCSeconds" 5, "getMilliseconds" "getUTCMilliseconds" 6, "getDay" "getUTCDay" 7);
    macro_rules! set {
        ($($n:literal $u:literal $i:literal $most:literal),*) => {
            vm.methods_on(p, &[$(
                ($n, $most, |vm, this, args| set(vm, this, args, $i, $most, false)),
                ($u, $most, |vm, this, args| set(vm, this, args, $i, $most, true)),
            )*])
        };
    }
    set!("setFullYear" "setUTCFullYear" 0 3, "setMonth" "setUTCMonth" 1 2, "setDate" "setUTCDate" 2 1, "setHours" "setUTCHours" 3 4, "setMinutes" "setUTCMinutes" 4 3,
        "setSeconds" "setUTCSeconds" 5 2, "setMilliseconds" "setUTCMilliseconds" 6 1);
    vm.methods_on(
        p,
        &[
            ("getTime", 0, |vm, this, _| this_time(vm, this).map(Value::num)),
            ("valueOf", 0, |vm, this, _| this_time(vm, this).map(Value::num)),
            ("getTimezoneOffset", 0, |vm, this, _| {
                let t = this_time(vm, this)?;
                Ok(Value::num(if t.is_nan() { t } else { -offset(t) / 60_000.0 + 0.0 }))
            }),
            ("getYear", 0, |vm, this, _| {
                let t = this_time(vm, this)?;
                Ok(Value::num(if t.is_nan() { t } else { fields(local(t))[0] as f64 - 1900.0 }))
            }),
            ("setYear", 1, |vm, this, args| {
                this_time(vm, this)?;
                let y = vm.to_num(args.get(0))?;
                let y = if (0.0..=99.0).contains(&y.trunc()) { 1900.0 + y.trunc() } else { y };
                set(vm, this, Args::of(&[Value::num(y)]), 0, 1, false)
            }),
            ("setTime", 1, |vm, this, args| {
                this_time(vm, this)?;
                let t = clip(vm.to_num(args.get(0))?);
                this.as_obj().data = Data::Date(t);
                Ok(Value::num(t))
            }),
            ("toISOString", 0, |vm, this, _| {
                let t = this_time(vm, this)?;
                if t.is_nan() { vm.range_err("Invalid time value") } else { Ok(vm.str(&iso_text(t))) }
            }),
            ("toTemporalInstant", 0, |vm, this, _| {
                let t = this_time(vm, this)?;
                super::temporal::from_date(vm, t)
            }),
            ("toJSON", 1, |vm, this, _| {
                let o = Value::obj(vm.to_object(this)?);
                let p = vm.to_prim(o, crate::convert::Hint::Number)?;
                if p.is_num() && !p.as_num().is_finite() {
                    return Ok(NULL);
                }
                vm.invoke_method(o, a::TO_ISO_STRING, &[])
            }),
            ("toString", 0, |vm, this, _| {
                let t = this_time(vm, this)?;
                if t.is_nan() {
                    return Ok(vm.str("Invalid Date"));
                }
                let f = fields(local(t));
                Ok(vm.str(&format!("{} {}", date_text(&f), time_text(t, &f))))
            }),
            ("toDateString", 0, |vm, this, _| {
                let t = this_time(vm, this)?;
                Ok(vm.str(&if t.is_nan() { "Invalid Date".into() } else { date_text(&fields(local(t))) }))
            }),
            ("toTimeString", 0, |vm, this, _| {
                let t = this_time(vm, this)?;
                Ok(vm.str(&if t.is_nan() { "Invalid Date".into() } else { time_text(t, &fields(local(t))) }))
            }),
            ("toLocaleString", 0, |vm, this, args| locale(vm, this, args, true, true)),
            ("toLocaleDateString", 0, |vm, this, args| locale(vm, this, args, true, false)),
            ("toLocaleTimeString", 0, |vm, this, args| locale(vm, this, args, false, true)),
        ],
    );
    let f = vm.method_on(p, "toUTCString", 0, |vm, this, _| {
        let t = this_time(vm, this)?;
        if t.is_nan() {
            return Ok(vm.str("Invalid Date"));
        }
        let f = fields(t);
        Ok(vm.str(&format!("{}, {:02} {} {} {:02}:{:02}:{:02} GMT", &DAYS[f[7] as usize][..3], f[2], &MONTHS[f[1] as usize][..3], year(f[0]), f[3], f[4], f[5])))
    });
    vm.put_name(p, "toGMTString", f, HIDDEN);
    vm.symbol_method(
        p,
        sym::TO_PRIMITIVE,
        "[Symbol.toPrimitive]",
        1,
        |vm, this, args| {
            let Some(o) = this.to_obj() else { return vm.incompatible("Date.prototype[Symbol.toPrimitive]", this) };
            let h = if args.get(0).is_str() { args.get(0).as_str().to_string() } else { String::new() };
            let order = match &h[..] {
                "string" | "default" => [a::TO_STRING, a::VALUE_OF],
                "number" => [a::VALUE_OF, a::TO_STRING],
                _ => return vm.type_err("Invalid hint"),
            };
            for k in order {
                let f = vm.get(o, k)?;
                if f.is_callable() {
                    let r = vm.call(f, this, &[])?;
                    if !r.is_obj() {
                        return Ok(r);
                    }
                }
            }
            vm.type_err("Cannot convert object to primitive value")
        },
        CONFIGURABLE,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(days(1970, 0, 1), 0);
        assert_eq!(days(2000, 1, 29), 11016);
        assert_eq!(fields(951782400000.0)[..3], [2000, 1, 29]);
        assert_eq!(fields(-1.0), [1969, 11, 31, 23, 59, 59, 999, 3]);
        assert_eq!(iso_text(-62198755200000.0), "-000001-01-01T00:00:00.000Z");
        for (s, t) in [("2020-01-02", 1577923200000.0), ("2020-01-02T03:04:05.678Z", 1577934245678.0), ("Thu, 02 Jan 2020 03:04:05 GMT", 1577934245000.0), ("Jan 2, 2020 3:04 pm UTC", 1577977440000.0), ("2020-01-02T03:04+01:00", 1577930640000.0), ("1/2/2020 00:00 +0000", 1577923200000.0)] {
            assert_eq!(parse(s), t, "{s}");
        }
        assert!(parse("2020-13-01").is_nan() && parse("nonsense").is_nan());
        let t = time(2021.0, 5.0, 1.0, 12.0, 0.0, 0.0, 0.0);
        assert_eq!(local(utc(t)), t);
    }
}
