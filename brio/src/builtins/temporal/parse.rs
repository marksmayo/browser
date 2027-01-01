//! Reading dates, times, durations and time zones as ISO 8601 and RFC 9557 write them.

use super::iso::*;

/// What a text says. What it leaves out is none, except that a day left out is the first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parsed {
    pub year: Option<i64>,
    pub month: i64,
    pub day: i64,
    pub time: Option<i128>,
    /// It ends in `Z`.
    pub utc: bool,
    pub offset: Option<Offset>,
    pub zone: Option<String>,
    pub calendar: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Offset {
    pub ns: i128,
    /// It is given to the second or finer.
    pub fine: bool,
}

impl Parsed {
    pub fn date(&self) -> Date {
        Date::new(self.year.unwrap_or(1972), self.month, self.day)
    }
}

#[derive(Clone)]
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn eat(&mut self, any: &[u8]) -> Option<u8> {
        let c = *self.0.first()?;
        any.contains(&c).then(|| {
            self.0 = &self.0[1..];
            c
        })
    }
    /// So many digits.
    fn digits(&mut self, n: usize) -> Option<i64> {
        let d = self.0.get(..n)?;
        if !d.iter().all(u8::is_ascii_digit) {
            return None;
        }
        self.0 = &self.0[n..];
        Some(d.iter().fold(0, |x, c| x * 10 + (c - b'0') as i64))
    }
    fn two(&mut self, from: i64, to: i64) -> Option<i64> {
        self.digits(2).filter(|n| (from..=to).contains(n))
    }
    /// However many digits there are, at least one.
    fn run(&mut self) -> Option<&'a [u8]> {
        let n = self.0.iter().take_while(|c| c.is_ascii_digit()).count();
        let (d, rest) = self.0.split_at(n);
        self.0 = rest;
        (n > 0).then_some(d)
    }
    /// A part after the decimal point, in nanoseconds. Nothing if there is none, or if it is not right.
    fn fraction(&mut self) -> Option<i128> {
        if self.eat(b".,").is_none() {
            return Some(0);
        }
        let d = self.run()?;
        (d.len() <= 9).then(|| d.iter().chain(&[b'0'; 9]).take(9).fold(0, |x, c| x * 10 + (c - b'0') as i128))
    }

    fn year(&mut self) -> Option<i64> {
        match self.eat(b"+-") {
            None => self.digits(4),
            Some(c) => match (c, self.digits(6)?) {
                (b'-', 0) => None,
                (b'-', y) => Some(-y),
                (_, y) => Some(y),
            },
        }
    }
    fn date(&mut self) -> Option<Parsed> {
        let year = self.year()?;
        let wide = self.eat(b"-").is_some();
        let month = self.two(1, 12)?;
        if wide {
            self.eat(b"-")?;
        }
        let day = self.two(1, month_len(year, month))?;
        Some(Parsed { year: Some(year), month, day, ..Parsed::default() })
    }
    fn year_month(&mut self) -> Option<Parsed> {
        let year = self.year()?;
        self.eat(b"-");
        Some(Parsed { year: Some(year), month: self.two(1, 12)?, day: 1, ..Parsed::default() })
    }
    fn month_day(&mut self) -> Option<Parsed> {
        if self.0.starts_with(b"--") {
            self.0 = &self.0[2..];
        }
        let month = self.two(1, 12)?;
        self.eat(b"-");
        Some(Parsed { month, day: self.two(1, month_len(2000, month))?, ..Parsed::default() })
    }
    /// The hour, and the minutes and seconds if there are any. How many parts there were comes along.
    fn clock(&mut self, last: i64) -> Option<(i128, usize)> {
        let mut t = self.two(0, 23)? as i128 * Unit::Hour.len();
        let wide = self.0.first() == Some(&b':');
        let more = |s: &mut Self| if wide { s.eat(b":").is_some() } else { s.0.first().is_some_and(u8::is_ascii_digit) };
        if !more(self) {
            return Some((t, 1));
        }
        t += self.two(0, 59)? as i128 * Unit::Minute.len();
        if !more(self) {
            return Some((t, 2));
        }
        t += self.two(0, last)?.min(59) as i128 * Unit::Second.len();
        Some((t + self.fraction()?, 3))
    }
    fn offset(&mut self) -> Option<Offset> {
        let sign = if self.eat(b"+-")? == b'-' { -1 } else { 1 };
        let (t, parts) = self.clock(59)?;
        Some(Offset { ns: sign * t, fine: parts == 3 })
    }
    /// An offset if there is one. None if it is not right.
    fn offsets(&mut self, p: &mut Parsed, utc: bool) -> Option<()> {
        if utc && self.eat(b"Zz").is_some() {
            p.utc = true;
        } else if matches!(self.0.first(), Some(b'+' | b'-')) {
            p.offset = Some(self.offset()?);
        }
        Some(())
    }
    /// What may follow in brackets, up to the end.
    fn notes(&mut self, p: &mut Parsed) -> Option<()> {
        let (mut first, mut strict) = (true, false);
        while !self.0.is_empty() {
            self.eat(b"[")?;
            let critical = self.eat(b"!").is_some();
            let n = self.0.iter().position(|c| *c == b']')?;
            let note = std::str::from_utf8(&self.0[..n]).ok()?;
            self.0 = &self.0[n + 1..];
            match note.split_once('=') {
                None if first => p.zone = Some(zone(note).map(|_| note.to_string())?),
                None => return None,
                Some((key, value)) => {
                    let low = |c: u8| c.is_ascii_lowercase() || c == b'_';
                    let right = key.bytes().next().is_some_and(low) && key.bytes().all(|c| low(c) || c.is_ascii_digit() || c == b'-');
                    if !right || !is_value(value) {
                        return None;
                    }
                    if key != "u-ca" {
                        if critical {
                            return None;
                        }
                    } else if p.calendar.is_none() {
                        p.calendar = Some(value.to_string());
                        strict = critical;
                    } else if critical || strict {
                        return None;
                    }
                }
            }
            first = false;
        }
        Some(())
    }
}

/// What the value of a note may be, and so the name of a calendar.
pub fn is_value(s: &str) -> bool {
    s.split('-').all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_alphanumeric()))
}

/// The name of a time zone, or an offset in minutes. None if it cannot be either.
#[derive(Debug, PartialEq)]
pub enum ZoneName<'a> {
    Offset(i64),
    Name(&'a str),
}
pub fn zone(s: &str) -> Option<ZoneName<'_>> {
    if s.starts_with(['+', '-']) {
        return offset(s).filter(|o| !o.fine).map(|o| ZoneName::Offset((o.ns / Unit::Minute.len()) as i64));
    }
    let first = |c: u8| c.is_ascii_alphabetic() || c == b'.' || c == b'_';
    let part = |p: &str| p.bytes().next().is_some_and(first) && p.bytes().all(|c| first(c) || c.is_ascii_digit() || c == b'-' || c == b'+');
    s.split('/').all(part).then_some(ZoneName::Name(s))
}

pub fn offset(s: &str) -> Option<Offset> {
    let mut r = Reader(s.as_bytes());
    r.offset().filter(|_| r.0.is_empty())
}

/// A date, or a date and a time. `zoned`: the zone has to be there, and `Z` may be. `timed`: so has the time.
pub fn date_time(s: &str, zoned: bool, timed: bool) -> Option<Parsed> {
    let mut r = Reader(s.as_bytes());
    let mut p = r.date()?;
    if r.eat(b" Tt").is_some() {
        p.time = Some(r.clock(60)?.0);
        r.offsets(&mut p, zoned)?;
    } else if timed {
        return None;
    }
    r.notes(&mut p)?;
    (!zoned || p.zone.is_some()).then_some(p)
}
pub fn instant(s: &str) -> Option<Parsed> {
    let mut r = Reader(s.as_bytes());
    let mut p = r.date()?;
    r.eat(b" Tt")?;
    p.time = Some(r.clock(60)?.0);
    r.offsets(&mut p, true)?;
    r.notes(&mut p)?;
    (p.utc || p.offset.is_some()).then_some(p)
}
pub fn time(s: &str) -> Option<Parsed> {
    let alone = || {
        let mut r = Reader(s.as_bytes());
        let marked = r.eat(b"Tt").is_some();
        let mut p = Parsed { month: 1, day: 1, time: Some(r.clock(60)?.0), ..Parsed::default() };
        r.offsets(&mut p, false)?;
        // What could be a date as well has to say that it is a time.
        let bare = Reader(&s.as_bytes()[..s.len() - r.0.len()]);
        let whole = |f: fn(&mut Reader) -> Option<Parsed>| {
            let mut b = bare.clone();
            f(&mut b).is_some() && b.0.is_empty()
        };
        if !marked && (whole(|r| r.month_day()) || whole(|r| r.year_month())) {
            return None;
        }
        r.notes(&mut p)?;
        Some(p)
    };
    alone().or_else(|| date_time(s, false, true))
}
/// Without a whole date only the ISO calendar will do.
fn partial(s: &str, read: fn(&mut Reader) -> Option<Parsed>) -> Option<Parsed> {
    let mut r = Reader(s.as_bytes());
    let mut p = read(&mut r)?;
    r.notes(&mut p)?;
    p.calendar.as_ref().is_none_or(|c| c.eq_ignore_ascii_case("iso8601")).then_some(p)
}
pub fn year_month(s: &str) -> Option<Parsed> {
    partial(s, |r| r.year_month()).or_else(|| date_time(s, false, false))
}
pub fn month_day(s: &str) -> Option<Parsed> {
    partial(s, |r| r.month_day()).or_else(|| date_time(s, false, false))
}
/// Any of them, for those who want only the calendar or the zone.
pub fn any(s: &str) -> Option<Parsed> {
    date_time(s, true, false).or_else(|| date_time(s, false, false)).or_else(|| instant(s)).or_else(|| time(s)).or_else(|| month_day(s)).or_else(|| year_month(s))
}

/// The ten parts of a duration.
pub fn duration(s: &str) -> Option<[f64; 10]> {
    let mut r = Reader(s.as_bytes());
    let sign = if r.eat(b"+-") == Some(b'-') { -1.0 } else { 1.0 };
    r.eat(b"Pp")?;
    let mut out = [0.0; 10];
    let number = |d: &[u8]| std::str::from_utf8(d).ok()?.parse::<f64>().ok().filter(|n| n.is_finite());
    let (mut next, mut any) = (0, false);
    while !r.0.is_empty() && r.0[0].to_ascii_uppercase() != b'T' {
        let n = number(r.run()?)?;
        let c = r.eat(b"YyMmWwDd")?.to_ascii_uppercase();
        let i = b"YMWD".iter().position(|x| *x == c).filter(|i| *i >= next)?;
        out[i] = n;
        (next, any) = (i + 1, true);
    }
    if r.eat(b"Tt").is_some() {
        next = 0;
        loop {
            let n = number(r.run()?)?;
            let whole = !matches!(r.0.first(), Some(b'.' | b','));
            let part = r.fraction()?;
            let c = r.eat(b"HhMmSs")?.to_ascii_uppercase();
            let i = b"HMS".iter().position(|x| *x == c).filter(|i| *i >= next)?;
            out[4 + i] = n;
            next = i + 1;
            if !whole {
                // The rest goes to the smaller units, and nothing may come after.
                let rest = clock(part * [Unit::Hour, Unit::Minute, Unit::Second][i].len() / Unit::Second.len());
                for (o, x) in out.iter_mut().zip([0; 4].into_iter().chain(rest)).skip(5 + i) {
                    *o = x as f64;
                }
                next = 3;
            }
            if r.0.is_empty() {
                break;
            }
        }
        any = true;
    }
    (any && r.0.is_empty()).then(|| out.map(|n| n * sign + 0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_times() {
        let p = date_time("+002020-02-29T23:59:60,5+01:30[!Europe/Paris][u-ca=gregory][x-y=z]", false, true).unwrap();
        assert_eq!((p.date(), p.time), (Date::new(2020, 2, 29), Some(86_399_500_000_000)));
        assert_eq!((p.offset, p.zone.as_deref(), p.calendar.as_deref()), (Some(Offset { ns: 5_400_000_000_000, fine: false }), Some("Europe/Paris"), Some("gregory")));
        assert!(instant("20200229t2359Z").unwrap().utc);
        for s in ["2021-02-29", "-000000-01-01", "2020-0101", "2020-13-01", "2020-01-01T24:00", "2020-01-01T00:0000", "2020-01-01T00:00Z", "2020-01-01[u-ca=iso8601][!u-ca=gregory]", "2020-01-01[!a=b]", "2020-01-01[a=b][UTC]", "2020-01-01[U=b]", "2020-01-01[u-ca=x--y]", "2020-01-01+01:00", "2020-01-01T00:00.5", "2020-01-01T00:00:00.1234567890", "2020-01-01["] {
            assert_eq!(date_time(s, false, false), None, "{s}");
        }
        for s in ["2020-01-01T00:00", "2020-01-01Z", "2020-01-01"] {
            assert_eq!(instant(s), None, "{s}");
        }
        assert_eq!(date_time("2020-01-01", true, false), None);
    }

    #[test]
    fn parts_of_dates() {
        assert_eq!(time("T1214").unwrap().time, time("12:14").unwrap().time);
        for s in ["1214", "12-14", "202112", "2021-12", "2020-01-01", "12:1", "T12:14Z"] {
            assert_eq!(time(s), None, "{s}");
        }
        assert!(time("1314").is_some() && time("2021-13").is_some() && time("2020-01-01 10").is_some());
        assert_eq!(month_day("--02-29").unwrap().date(), Date::new(1972, 2, 29));
        assert_eq!(year_month("-271821-04").unwrap().date(), Date::new(-271821, 4, 1));
        assert_eq!((month_day("0230"), year_month("2020-01[u-ca=roc]")), (None, None));
        assert!(any("12:00").is_some() && any("2020-01-01T00:00Z").is_some() && any("nothing").is_none());
    }

    #[test]
    fn zones() {
        assert_eq!(zone("-0130"), Some(ZoneName::Offset(-90)));
        assert_eq!(zone("Etc/GMT+5"), Some(ZoneName::Name("Etc/GMT+5")));
        for s in ["+01:00:00", "+24", "", "a//b", "1a", "+01:0"] {
            assert_eq!(zone(s), None, "{s}");
        }
    }

    #[test]
    fn durations() {
        assert_eq!(duration("P1Y2M3W4DT5H6M7.008009010S"), Some([1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0]));
        assert_eq!(duration("-pt1,5h"), Some([0.0, 0.0, 0.0, 0.0, -1.0, -30.0, 0.0, 0.0, 0.0, 0.0]));
        assert_eq!(duration("PT0.000000001H").unwrap()[7..], [0.0, 3.0, 600.0]);
        for s in ["P", "PT", "P1", "P1M1Y", "P1.5D", "PT1.5H1M", "PT1S1M", "P1DT", "1D", "PT1D", "P1D1D"] {
            assert_eq!(duration(s), None, "{s}");
        }
    }
}
