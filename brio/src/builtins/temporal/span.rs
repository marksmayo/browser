//! Durations: what lies between two times, adding it, and rounding it. None where the standard throws a RangeError.

use super::iso::*;
use super::zone::Zone;

/// The ten parts of a duration, from years to nanoseconds: whole numbers, all of the same sign.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Length(pub [f64; 10]);

/// A duration as it is worked with: the days and above, and the rest in nanoseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Inner {
    pub date: Span,
    pub time: i128,
}

/// For a time that is not in the one and only place on the clock.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Choice {
    Compatible,
    Earlier,
    Later,
    Reject,
}

impl Length {
    pub const ZERO: Length = Length([0.0; 10]);

    /// None if it is too long, or if some parts are positive and some negative.
    pub fn checked(self) -> Option<Length> {
        let n = self.0;
        if n.iter().any(|x| *x > 0.0) && n.iter().any(|x| *x < 0.0) || n[..3].iter().any(|x| x.abs() >= 4294967296.0) {
            return None;
        }
        let mut t = 0;
        for (x, (unit, _)) in n.iter().zip(UNITS).skip(3) {
            if x.abs() * unit.len() as f64 > 1e26 {
                return None;
            }
            t += *x as i128 * unit.len();
        }
        (t.abs() <= LONGEST).then(|| Length(n.map(|x| x + 0.0)))
    }
    pub fn sign(&self) -> i64 {
        self.0.iter().find(|x| **x != 0.0).map_or(0, |x| x.signum() as i64)
    }
    pub fn negated(&self) -> Length {
        Length(self.0.map(|x| 0.0 - x))
    }
    /// The largest unit that it has any of.
    pub fn largest(&self) -> Unit {
        self.0.iter().zip(UNITS).find(|x| *x.0 != 0.0).map_or(Unit::Nano, |x| x.1.0)
    }
    /// From some part on, in nanoseconds.
    pub fn time(&self, from: Unit) -> i128 {
        self.0.iter().zip(UNITS).skip(from as usize).map(|(x, u)| *x as i128 * u.0.len()).sum()
    }
    pub fn inner(&self) -> Inner {
        let [y, m, w, d] = [0, 1, 2, 3].map(|i| self.0[i] as i64);
        Inner { date: Span::new(y, m, w, d), time: self.time(Unit::Hour) }
    }
    /// With days of 24 hours, which count as time.
    pub fn inner_24(&self) -> Inner {
        let i = self.inner();
        Inner { date: Span { d: 0, ..i.date }, time: self.time(Unit::Day) }
    }
    /// With the time in units no larger than this.
    pub fn of(i: Inner, largest: Unit) -> Option<Length> {
        let mut out = [i.date.y as f64, i.date.m as f64, i.date.w as f64, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let mut rest = i.time;
        for (n, (unit, _)) in UNITS.iter().enumerate().skip(largest.max(Unit::Day) as usize) {
            out[n] = (rest / unit.len()) as f64;
            rest %= unit.len();
        }
        out[3] += i.date.d as f64;
        Length(out).checked()
    }
    pub fn text(&self, p: Precision) -> String {
        let mut out = format!("{}P", if self.sign() < 0 { "-" } else { "" });
        for (x, c) in self.0.iter().zip("YMWD".chars()) {
            if *x != 0.0 {
                out += &format!("{}{c}", x.abs());
            }
        }
        let mut time = String::new();
        for (x, c) in self.0[4..].iter().zip("HM".chars()) {
            if *x != 0.0 {
                time += &format!("{}{c}", x.abs());
            }
        }
        let s = self.time(Unit::Second).abs();
        if s != 0 || self.largest() >= Unit::Second || p != Precision::Auto {
            time += &format!("{}{}S", s / 1_000_000_000, fraction_text(s % 1_000_000_000, p));
        }
        if time.is_empty() { out } else { format!("{out}T{time}") }
    }
}

impl Inner {
    fn sign(self) -> i64 {
        if self.date.sign() != 0 { self.date.sign() } else { self.time.signum() as i64 }
    }
    fn all_time(self) -> i128 {
        self.time + self.date.d as i128 * DAY
    }
}

fn valid(ns: i128) -> Option<i128> {
    (ns.abs() <= LAST).then_some(ns)
}
fn within(t: i128) -> Option<i128> {
    (t.abs() <= LONGEST).then_some(t)
}

/// The moment at which clocks show a time.
pub fn moment(zone: &Zone, t: DateTime, choice: Choice) -> Option<i128> {
    let all = zone.moments(t);
    if all.iter().any(|m| valid(*m).is_none()) {
        return None;
    }
    pick(zone, t, &all, choice)
}
pub fn pick(zone: &Zone, t: DateTime, all: &[i128], choice: Choice) -> Option<i128> {
    match (all, choice) {
        ([one], _) => Some(*one),
        (_, Choice::Reject) => None,
        ([], Choice::Earlier) => valid(zone.leapt(t).0),
        ([], _) => valid(zone.leapt(t).1),
        (_, Choice::Later) => all.last().copied(),
        _ => all.first().copied(),
    }
}
/// The first moment of a day.
pub fn start_of_day(zone: &Zone, d: Date) -> Option<i128> {
    let t = d.at(0);
    valid(zone.moments(t).first().copied().unwrap_or_else(|| zone.after_gap(t)))
}

/// A moment, a duration later.
pub fn add_zoned(at: i128, zone: &Zone, i: Inner, reject: bool) -> Option<i128> {
    if i.date.sign() == 0 {
        return valid(at + i.time);
    }
    let t = zone.local_time(at);
    let to = add(t.date, i.date, reject)?.at(t.time);
    valid(moment(zone, Some(to).filter(|t| t.in_range())?, Choice::Compatible)? + i.time)
}

pub fn between(one: DateTime, two: DateTime, largest: Unit) -> Inner {
    let (mut time, mut to) = (two.time - one.time, two.date);
    let sign = time.signum() as i64;
    if sign != 0 && sign == one.date.cmp(&two.date) as i64 {
        to = to.plus(sign);
        time -= sign as i128 * DAY;
    }
    let date = until(one.date, to, largest.min(Unit::Day));
    if largest > Unit::Day {
        return Inner { date: Span::default(), time: time + date.d as i128 * DAY };
    }
    Inner { date, time }
}
fn between_zoned(one: i128, two: i128, zone: &Zone, largest: Unit) -> Option<Inner> {
    let (from, to) = (zone.local_time(one), zone.local_time(two));
    if from.date == to.date {
        return Some(Inner { date: Span::default(), time: two - one });
    }
    let sign = if two < one { 1 } else { -1 };
    let first = ((to.time - from.time).signum() as i64 == sign) as i64;
    for n in first..=if sign == -1 { 2 } else { 1 } {
        let day = to.date.plus(n * sign);
        let time = two - moment(zone, day.at(from.time), Choice::Compatible)?;
        if time.signum() as i64 != sign {
            return Some(Inner { date: until(from.date, day, largest.min(Unit::Day)), time });
        }
    }
    None
}

/// Where a duration begins, which its length in time depends on.
struct Place<'a> {
    from: DateTime,
    zone: Option<&'a Zone>,
    origin: i128,
    to: i128,
    sign: i64,
}

/// How a duration is to be rounded.
#[derive(Clone, Copy, Debug)]
pub struct Rounding {
    pub largest: Unit,
    pub smallest: Unit,
    pub step: i128,
    pub mode: Round,
}

/// A rounded duration, the moment that it leads to, and whether a unit as long as a day or more was added.
struct Nudged {
    to: Inner,
    at: i128,
    more: bool,
}

impl Place<'_> {
    fn moment(&self, t: DateTime) -> Option<i128> {
        self.zone.map_or(Some(t.utc()), |z| moment(z, t, Choice::Compatible))
    }
    fn after(&self, s: Span) -> Option<i128> {
        self.moment(add(self.from.date, s, false)?.at(self.from.time))
    }
    /// The number of units at both ends of the step that the duration ends in, with what leads there and when that is.
    #[allow(clippy::type_complexity)]
    fn window(&self, s: Span, unit: Unit, step: i64, further: bool) -> Option<(i64, [(Span, i128); 2])> {
        let n = match unit {
            Unit::Year => s.y,
            Unit::Month => s.m,
            Unit::Week => {
                let start = add(self.from.date, Span { w: 0, d: 0, ..s }, false)?;
                s.w + until(start, start.plus(s.d), Unit::Week).w
            }
            _ => s.d,
        };
        let n = n / step * step + if further { step * self.sign } else { 0 };
        let with = |n| match unit {
            Unit::Year => Span::new(n, 0, 0, 0),
            Unit::Month => Span::new(s.y, n, 0, 0),
            Unit::Week => Span::new(s.y, s.m, n, 0),
            _ => Span { d: n, ..s },
        };
        let (one, two) = (with(n).checked()?, with(n + step * self.sign).checked()?);
        let start = if one.sign() == 0 { self.origin } else { self.after(one)? };
        Some((n, [(one, start), (two, self.after(two)?)]))
    }
    /// To a unit that has no one length. The whole in that unit comes along, as a fraction.
    fn by_calendar(&self, i: Inner, unit: Unit, step: i128, mode: Round) -> Option<(Nudged, (i128, i128))> {
        let inside = |w: &[(Span, i128); 2]| (w[0].1.min(w[1].1)..=w[0].1.max(w[1].1)).contains(&self.to);
        let mut w = self.window(i.date, unit, step as i64, false)?;
        let mut more = false;
        if !inside(&w.1) {
            w = self.window(i.date, unit, step as i64, true)?;
            more = true;
        }
        let (n, ends) = w;
        let (part, whole) = (self.to - ends[0].1, ends[1].1 - ends[0].1);
        if whole == 0 {
            return None;
        }
        let up = part == whole || part != 0 && mode.up(self.sign < 0, (part.abs() * 2).cmp(&whole.abs()), n as i128 / step % 2 == 0);
        let (date, at) = ends[up as usize];
        Some((Nudged { to: Inner { date, time: 0 }, at, more: more || up }, (n as i128 * whole + part * step * self.sign as i128, whole)))
    }
    /// To hours or less, where the last day may have more or fewer than 24.
    fn by_time(&self, zone: &Zone, i: Inner, r: Rounding) -> Option<Nudged> {
        let start = add(self.from.date, i.date, false)?;
        let [a, b] = [start, start.plus(self.sign)].map(|d| moment(zone, d.at(self.from.time), Choice::Compatible));
        let (a, b) = (a?, b?);
        let step = r.smallest.len() * r.step;
        let time = within(round(i.time, step, r.mode))?;
        let past = time - (b - a);
        if past.signum() as i64 == -self.sign {
            return Some(Nudged { to: Inner { time, ..i }, at: a + time, more: false });
        }
        let time = within(round(past, step, r.mode))?;
        Some(Nudged { to: Inner { date: Span { d: i.date.d + self.sign, ..i.date }, time }, at: b + time, more: true })
    }
    /// To days of 24 hours or less.
    fn by_day(&self, i: Inner, r: Rounding) -> Option<Nudged> {
        let time = i.all_time();
        let to = within(round(time, r.smallest.len() * r.step, r.mode))?;
        let more = (to / DAY - time / DAY).signum() == time.signum();
        let days = if r.largest.is_date() { to / DAY } else { 0 };
        let date = Span { d: days as i64, ..i.date }.checked()?;
        Some(Nudged { to: Inner { date, time: to - days * DAY }, at: self.to + to - time, more })
    }
    /// A month of 31 days that was rounded up to is one month, and so on.
    fn carry(&self, n: Nudged, largest: Unit, smallest: Unit) -> Option<Inner> {
        let mut out = n.to;
        for (unit, _) in UNITS[largest as usize..(smallest as usize).max(largest as usize)].iter().rev() {
            if *unit == Unit::Week && largest != Unit::Week {
                continue;
            }
            let d = out.date;
            let date = match unit {
                Unit::Year => Span::new(d.y + self.sign, 0, 0, 0),
                Unit::Month => Span::new(d.y, d.m + self.sign, 0, 0),
                _ => Span::new(d.y, d.m, d.w + self.sign, 0),
            };
            let past = n.at - self.after(date.checked()?)?;
            if past.signum() as i64 == -self.sign {
                break;
            }
            out = Inner { date, time: 0 };
        }
        Some(out)
    }
    fn round(&self, i: Inner, r: Rounding) -> Option<Inner> {
        let n = match self.zone {
            _ if r.smallest.of_calendar() || self.zone.is_some() && r.smallest == Unit::Day => self.by_calendar(i, r.smallest, r.step, r.mode)?.0,
            Some(z) => self.by_time(z, i, r)?,
            None => self.by_day(i, r)?,
        };
        if n.more && r.smallest != Unit::Week { self.carry(n, r.largest, r.smallest.min(Unit::Day)) } else { Some(n.to) }
    }
    fn total(&self, i: Inner, unit: Unit) -> Option<f64> {
        if unit.of_calendar() || self.zone.is_some() && unit == Unit::Day {
            let (n, d) = self.by_calendar(i, unit, 1, Round::Trunc)?.1;
            return Some(ratio(n, d));
        }
        Some(ratio(i.all_time(), unit.len()))
    }
}

/// What kind of times a duration lies between.
#[derive(Clone, Copy)]
pub enum Ends<'a> {
    Plain(DateTime, DateTime),
    Zoned(i128, i128, &'a Zone),
}

impl<'a> Ends<'a> {
    fn place(self, largest: Unit) -> Option<(Inner, Place<'a>)> {
        let (i, from, zone, origin, to) = match self {
            Ends::Plain(a, b) => {
                if !a.in_range() || !b.in_range() {
                    return None;
                }
                (between(a, b, largest), a, None, a.utc(), b.utc())
            }
            Ends::Zoned(a, b, z) => (between_zoned(a, b, z, largest)?, z.local_time(a), Some(z), a, b),
        };
        Some((i, Place { from, zone, origin, to, sign: if i.sign() < 0 { -1 } else { 1 } }))
    }
    /// Moments are not among these: the day after them has to be in range even so.
    fn same_dates(self) -> bool {
        matches!(self, Ends::Plain(a, b) if a == b)
    }
    pub fn rounded(self, r: Rounding) -> Option<Inner> {
        if self.same_dates() {
            return Some(Inner::default());
        }
        if let (Ends::Zoned(a, b, _), true) = (self, r.largest > Unit::Day) {
            return Some(Inner { date: Span::default(), time: round(b - a, r.smallest.len() * r.step, r.mode) });
        }
        let (i, place) = self.place(r.largest)?;
        if r.smallest == Unit::Nano && r.step == 1 { Some(i) } else { place.round(i, r) }
    }
    pub fn total(self, unit: Unit) -> Option<f64> {
        if self.same_dates() {
            return Some(0.0);
        }
        if let (Ends::Zoned(a, b, _), true) = (self, unit > Unit::Day) {
            return Some(ratio(b - a, unit.len()));
        }
        let (i, place) = self.place(unit)?;
        place.total(i, unit)
    }
}
/// Between two dates, where there is no time to be rounded.
pub fn round_dates(one: Date, two: Date, i: Span, r: Rounding) -> Option<Span> {
    let place = Place { from: one.at(0), zone: None, origin: one.at(0).utc(), to: two.at(0).utc(), sign: if i.sign() < 0 { -1 } else { 1 } };
    Some(place.round(Inner { date: i, time: 0 }, r)?.date)
}

#[cfg(test)]
mod tests {
    use super::super::parse::{date_time, duration};
    use super::*;

    fn t(s: &str) -> DateTime {
        let p = date_time(s, false, false).unwrap();
        p.date().at(p.time.unwrap_or(0))
    }
    fn len(s: &str) -> Length {
        Length(duration(s).unwrap()).checked().unwrap()
    }

    #[test]
    fn lengths() {
        for s in ["P1Y2M3W4DT5H6M7.00800901S", "-PT0.5S", "PT0S", "P1D", "PT1M", "-P104249991374DT7H36M31.999999999S"] {
            assert_eq!(len(s).text(Precision::Auto), s);
        }
        assert_eq!(len("P1D").text(Precision::Digits(2)), "P1DT0.00S");
        assert_eq!(Length::of(len("-P1DT25H").inner_24(), Unit::Hour), Some(len("-PT49H")));
        assert_eq!(Length::of(len("PT90061.001S").inner(), Unit::Day), Some(len("P1DT1H1M1.001S")));
        assert!(Length([0.0, 0.0, 0.0, 1.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0]).checked().is_none());
        assert!(Length([4294967296.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]).checked().is_none());
        assert!(Length([0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1e300]).checked().is_none());
    }

    #[test]
    fn plain() {
        let of = |a, b, largest, smallest, step, mode| {
            let i = Ends::Plain(t(a), t(b)).rounded(Rounding { largest, smallest, step, mode }).unwrap();
            Length::of(i, largest).unwrap().text(Precision::Auto)
        };
        let (a, b) = ("2020-01-31T10:00", "2021-03-01T09:30");
        assert_eq!(of(a, b, Unit::Year, Unit::Nano, 1, Round::Trunc), "P1Y28DT23H30M");
        assert_eq!(of(b, a, Unit::Month, Unit::Nano, 1, Round::Trunc), "-P13MT23H30M");
        assert_eq!(of(a, b, Unit::Hour, Unit::Hour, 1, Round::Ceil), "PT9480H");
        assert_eq!(of(a, b, Unit::Year, Unit::Month, 1, Round::HalfExpand), "P1Y1M");
        assert_eq!(of(a, b, Unit::Week, Unit::Week, 4, Round::Floor), "P56W");
        assert_eq!(of("2020-01-01", "2020-12-31T23:59", Unit::Year, Unit::Hour, 1, Round::HalfExpand), "P1Y");
        assert_eq!(of("2020-12-31T23:59", "2020-01-01", Unit::Year, Unit::Month, 1, Round::Expand), "-P1Y");
        assert_eq!(Ends::Plain(t("2020-01-01"), t("2020-07-02")).total(Unit::Year), Some(0.5));
        assert_eq!(Ends::Plain(t("2020-01-01"), t("2020-01-02T12:00")).total(Unit::Day), Some(1.5));
        assert_eq!(Ends::Plain(t("2020-01-01"), t("2020-01-01")).total(Unit::Day), Some(0.0));
    }

    #[test]
    fn zoned() {
        let Some(z) = Zone::named("America/New_York") else { return };
        let at = |s| moment(&z, t(s), Choice::Compatible).unwrap();
        let of = |a, b, largest, smallest, mode| {
            let i = Ends::Zoned(at(a), at(b), &z).rounded(Rounding { largest, smallest, step: 1, mode }).unwrap();
            Length::of(i, Unit::Hour).unwrap().text(Precision::Auto)
        };
        // A day of 23 hours.
        let (a, b) = ("2024-03-09T12:00", "2024-03-10T12:00");
        assert_eq!(of(a, b, Unit::Hour, Unit::Nano, Round::Trunc), "PT23H");
        assert_eq!(of(a, b, Unit::Day, Unit::Nano, Round::Trunc), "P1D");
        assert_eq!(of(b, a, Unit::Year, Unit::Nano, Round::Trunc), "-P1D");
        assert_eq!(of(a, "2024-03-10T11:31", Unit::Day, Unit::Hour, Round::HalfExpand), "P1D");
        assert_eq!(of(a, "2024-03-12T00:31", Unit::Day, Unit::Day, Round::HalfExpand), "P3D");
        assert_eq!(Ends::Zoned(at(a), at("2024-03-10T00:00"), &z).total(Unit::Day), Some(12.0 / 23.0));
        assert_eq!(add_zoned(at(a), &z, len("P1DT1H").inner(), false), Some(at("2024-03-10T13:00")));
        assert_eq!(add_zoned(at(a), &z, len("PT24H").inner(), false), Some(at("2024-03-10T13:00")));
        assert_eq!(add_zoned(LAST, &z, len("PT1S").inner(), false), None);
        assert_eq!(moment(&z, t("2024-03-10T02:30"), Choice::Reject), None);
        assert_eq!(moment(&z, t("2024-03-10T02:30"), Choice::Earlier), Some(at("2024-03-10T01:30")));
        assert_eq!(moment(&z, t("2024-11-03T01:30"), Choice::Later), Some(at("2024-11-03T01:30") + Unit::Hour.len()));
        assert_eq!(start_of_day(&z, t(a).date), Some(at("2024-03-09")));
    }
}
