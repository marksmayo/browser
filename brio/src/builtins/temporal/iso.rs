//! Dates, times and calendars as whole numbers: what Temporal works out without the machine.

use std::cmp::Ordering;

pub const DAY: i128 = 86_400_000_000_000;
/// How far an instant may be from 1970, in nanoseconds.
pub const LAST: i128 = 100_000_000 * DAY;
/// The longest stretch of time that a duration may have.
pub const LONGEST: i128 = (1 << 53) * 1_000_000_000 - 1;

/// From the largest to the smallest.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Unit {
    Year,
    Month,
    Week,
    Day,
    Hour,
    Minute,
    Second,
    Milli,
    Micro,
    Nano,
}
use Unit::*;

pub const UNITS: [(Unit, &str); 10] = [
    (Year, "year"),
    (Month, "month"),
    (Week, "week"),
    (Day, "day"),
    (Hour, "hour"),
    (Minute, "minute"),
    (Second, "second"),
    (Milli, "millisecond"),
    (Micro, "microsecond"),
    (Nano, "nanosecond"),
];

impl Unit {
    /// Years, months and weeks: how long they are depends on the calendar.
    pub fn of_calendar(self) -> bool {
        self <= Week
    }
    pub fn is_date(self) -> bool {
        self <= Day
    }
    /// In nanoseconds.
    pub fn len(self) -> i128 {
        [0, 0, 0, DAY, DAY / 24, DAY / 1440, 1_000_000_000, 1_000_000, 1000, 1][self as usize]
    }
    /// How many make one of the next, which is the most that can be rounded to.
    pub fn most(self) -> Option<i128> {
        [None, None, None, None, Some(24), Some(60), Some(60), Some(1000), Some(1000), Some(1000)][self as usize]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Round {
    Ceil,
    Floor,
    Expand,
    Trunc,
    HalfCeil,
    HalfFloor,
    HalfExpand,
    HalfTrunc,
    HalfEven,
}

pub const ROUNDS: [(Round, &str); 9] = [
    (Round::Ceil, "ceil"),
    (Round::Floor, "floor"),
    (Round::Expand, "expand"),
    (Round::Trunc, "trunc"),
    (Round::HalfCeil, "halfCeil"),
    (Round::HalfFloor, "halfFloor"),
    (Round::HalfExpand, "halfExpand"),
    (Round::HalfTrunc, "halfTrunc"),
    (Round::HalfEven, "halfEven"),
];

impl Round {
    pub fn negated(self) -> Round {
        match self {
            Round::Ceil => Round::Floor,
            Round::Floor => Round::Ceil,
            Round::HalfCeil => Round::HalfFloor,
            Round::HalfFloor => Round::HalfCeil,
            r => r,
        }
    }
    /// Is a size between two steps taken for the larger? `half`: how it compares to the middle.
    pub fn up(self, negative: bool, half: Ordering, even: bool) -> bool {
        match self {
            Round::Ceil => !negative,
            Round::Floor => negative,
            Round::Expand => true,
            Round::Trunc => false,
            _ if half != Ordering::Equal => half == Ordering::Greater,
            Round::HalfCeil => !negative,
            Round::HalfFloor => negative,
            Round::HalfExpand => true,
            Round::HalfTrunc => false,
            Round::HalfEven => !even,
        }
    }
}

/// To a multiple of `step`.
pub fn round(x: i128, step: i128, mode: Round) -> i128 {
    let (q, r) = (x.abs() / step, x.abs() % step);
    let up = r != 0 && mode.up(x < 0, (r * 2).cmp(&step), q % 2 == 0);
    (q + up as i128) * step * if x < 0 { -1 } else { 1 }
}
/// The same for moments, where up is later, before 1970 too.
pub fn round_moment(x: i128, step: i128, mode: Round) -> i128 {
    let (q, r) = (x.div_euclid(step), x.rem_euclid(step));
    let up = r != 0 && mode.up(false, (r * 2).cmp(&step), q.rem_euclid(2) == 0);
    (q + up as i128) * step
}

/// The number closest to a fraction.
pub fn ratio(n: i128, d: i128) -> f64 {
    let negative = (n < 0) != (d < 0);
    let (n, d) = (n.unsigned_abs(), d.unsigned_abs());
    if n == 0 {
        return 0.0;
    }
    let (mut q, mut r, mut e) = (n / d, n % d, 0);
    while q < 1 << 64 {
        r <<= 1;
        q = q << 1 | (r >= d) as u128;
        r -= if r >= d { d } else { 0 };
        e -= 1;
    }
    let x = (q | (r != 0) as u128) as f64 * 2f64.powi(e);
    if negative { -x } else { x }
}

/// A date of the ISO calendar. The month is from 1.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Date {
    pub y: i64,
    pub m: i64,
    pub d: i64,
}

/// A date with the nanoseconds since its midnight.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct DateTime {
    pub date: Date,
    pub time: i128,
}

pub fn leap(y: i64) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}
pub fn month_len(y: i64, m: i64) -> i64 {
    match m {
        2 => 28 + leap(y) as i64,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

impl Date {
    pub fn new(y: i64, m: i64, d: i64) -> Date {
        Date { y, m, d }
    }
    /// The date with these numbers, if there is one.
    pub fn checked(y: f64, m: f64, d: f64) -> Option<Date> {
        let ok = y.abs() < 1e9 && (1.0..=12.0).contains(&m) && d >= 1.0 && d <= month_len(y as i64, m as i64) as f64;
        ok.then(|| Date::new(y as i64, m as i64, d as i64))
    }
    /// Days since 1970.
    pub fn days(self) -> i64 {
        super::super::date::days(self.y, self.m - 1, self.d)
    }
    pub fn of_days(n: i64) -> Date {
        let (y, m, d) = super::super::date::date_of(n);
        Date::new(y, m + 1, d)
    }
    pub fn plus(self, days: i64) -> Date {
        Date::of_days(self.days() + days)
    }
    /// Is it one that a `PlainDate` may have?
    pub fn in_range(self) -> bool {
        self.at(DAY / 2).in_range()
    }
    /// Is its month one that a `PlainYearMonth` may have?
    pub fn month_in_range(self) -> bool {
        (-271821, 4) <= (self.y, self.m) && (self.y, self.m) <= (275760, 9)
    }
    pub fn at(self, time: i128) -> DateTime {
        DateTime { date: self, time }
    }
    /// From 1, which is Monday.
    pub fn weekday(self) -> i64 {
        (self.days() + 3).rem_euclid(7) + 1
    }
    pub fn day_of_year(self) -> i64 {
        self.days() - Date::new(self.y, 1, 1).days() + 1
    }
    /// The week and the year that it belongs to.
    pub fn week(self) -> (i64, i64) {
        // The week is in the year that its Thursday is in.
        let t = self.plus(4 - self.weekday());
        ((t.day_of_year() - 1) / 7 + 1, t.y)
    }
    /// The same day some months later, or the last of that month if it has no such day.
    pub fn plus_months(self, years: i64, months: i64, reject: bool) -> Option<Date> {
        let n = self.m - 1 + months;
        let (y, m) = (self.y + years + n.div_euclid(12), n.rem_euclid(12) + 1);
        let last = month_len(y, m);
        (!reject || self.d <= last).then(|| Date::new(y, m, self.d.min(last)))
    }
}

impl DateTime {
    /// As if it were at UTC.
    pub fn utc(self) -> i128 {
        self.date.days() as i128 * DAY + self.time
    }
    pub fn of_utc(ns: i128) -> DateTime {
        Date::of_days(ns.div_euclid(DAY) as i64).at(ns.rem_euclid(DAY))
    }
    pub fn in_range(self) -> bool {
        self.utc().abs() < LAST + DAY
    }
    pub fn rounded(self, step: i128, mode: Round) -> DateTime {
        let t = round(self.time, step, mode);
        self.date.plus(t.div_euclid(DAY) as i64).at(t.rem_euclid(DAY))
    }
}

/// Hour, minute, second, and the three parts of a second.
pub fn clock(time: i128) -> [i64; 6] {
    let t = time as i64;
    [t / 3_600_000_000_000, t / 60_000_000_000 % 60, t / 1_000_000_000 % 60, t / 1_000_000 % 1000, t / 1000 % 1000, t % 1000]
}
const CLOCK: [i64; 6] = [23, 59, 59, 999, 999, 999];
pub fn time_of(c: [f64; 6], reject: bool) -> Option<i128> {
    let mut t = 0;
    for ((x, most), unit) in c.into_iter().zip(CLOCK).zip([Hour, Minute, Second, Milli, Micro, Nano]) {
        if reject && !(0.0..=most as f64).contains(&x) {
            return None;
        }
        t += x.clamp(0.0, most as f64) as i128 * unit.len();
    }
    Some(t)
}

/// Years, months, weeks and days.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Span {
    pub y: i64,
    pub m: i64,
    pub w: i64,
    pub d: i64,
}

impl Span {
    pub fn new(y: i64, m: i64, w: i64, d: i64) -> Span {
        Span { y, m, w, d }
    }
    pub fn sign(self) -> i64 {
        [self.y, self.m, self.w, self.d].into_iter().map(i64::signum).find(|s| *s != 0).unwrap_or(0)
    }
    /// None if it is longer than a duration may be.
    pub fn checked(self) -> Option<Span> {
        let big = [self.y, self.m, self.w].iter().any(|n| n.abs() >= 1 << 32);
        (!big && (self.d as i128 * DAY).abs() <= LONGEST).then_some(self)
    }
}

/// A date with a span added to it. None if that is out of range, or if there is no such day.
pub fn add(date: Date, s: Span, reject: bool) -> Option<Date> {
    let r = date.plus_months(s.y, s.m, reject)?.plus(s.w * 7 + s.d);
    r.in_range().then_some(r)
}

/// From one date to another, in units no larger than `largest`.
pub fn until(one: Date, two: Date, largest: Unit) -> Span {
    let sign = match one.cmp(&two) {
        Ordering::Equal => return Span::default(),
        Ordering::Less => 1,
        Ordering::Greater => -1,
    };
    // Does the day so many months on, even if there is none, lie beyond?
    let beyond = |n: i64| {
        let m = one.m - 1 + n;
        let at = (one.y + m.div_euclid(12), m.rem_euclid(12) + 1, one.d);
        at.cmp(&(two.y, two.m, two.d)) == if sign > 0 { Ordering::Greater } else { Ordering::Less }
    };
    let mut months = 0;
    if largest <= Month {
        months = (two.y - one.y) * 12 + two.m - one.m;
        if beyond(months) {
            months -= sign;
        }
    }
    let from = one.plus_months(0, months, false).unwrap();
    let days = two.days() - from.days();
    match largest {
        Year => Span::new(months / 12, months % 12, 0, days),
        Week => Span::new(0, 0, days / 7, days % 7),
        _ => Span::new(0, months, 0, days),
    }
}

/// The calendars there are. All have the months of ISO 8601, and count the years in their own way.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Calendar {
    Iso,
    Gregory,
    Japanese,
    Buddhist,
    Roc,
}

pub const CALENDARS: [(Calendar, &str); 5] =
    [(Calendar::Iso, "iso8601"), (Calendar::Gregory, "gregory"), (Calendar::Japanese, "japanese"), (Calendar::Buddhist, "buddhist"), (Calendar::Roc, "roc")];

/// The eras of Japan with the day that each began. The first is from when the calendar was taken over.
const JAPAN: [(&str, Date); 5] = [
    ("reiwa", Date { y: 2019, m: 5, d: 1 }),
    ("heisei", Date { y: 1989, m: 1, d: 8 }),
    ("showa", Date { y: 1926, m: 12, d: 25 }),
    ("taisho", Date { y: 1912, m: 7, d: 30 }),
    ("meiji", Date { y: 1873, m: 1, d: 1 }),
];
const MEIJI_BEFORE: i64 = 1867;

impl Calendar {
    pub fn named(name: &str) -> Option<Calendar> {
        CALENDARS.iter().find(|c| c.1.eq_ignore_ascii_case(name)).map(|c| c.0)
    }
    pub fn id(self) -> &'static str {
        CALENDARS[self as usize].1
    }
    /// The year here that is year 0 of ISO 8601.
    pub fn zero(self) -> i64 {
        match self {
            Calendar::Buddhist => 543,
            Calendar::Roc => -1911,
            _ => 0,
        }
    }
    pub fn has_eras(self) -> bool {
        self != Calendar::Iso
    }
    /// The era of a date, and the year in it.
    pub fn era(self, date: Date) -> Option<(&'static str, i64)> {
        let y = date.y + self.zero();
        let sides = |after, before| Some(if y > 0 { (after, y) } else { (before, 1 - y) });
        match self {
            Calendar::Iso => None,
            Calendar::Buddhist => Some(("be", y)),
            Calendar::Roc => sides("roc", "broc"),
            Calendar::Japanese if date >= JAPAN[4].1 => {
                let e = JAPAN.iter().find(|e| date >= e.1).unwrap();
                Some((e.0, y - if e.0 == "meiji" { MEIJI_BEFORE } else { e.1.y - 1 }))
            }
            _ => sides("ce", "bce"),
        }
    }
    /// The year of this calendar that a year of an era is.
    pub fn year_of_era(self, era: &str, n: f64) -> Option<f64> {
        match (self, era) {
            (Calendar::Gregory | Calendar::Japanese, "ce" | "ad") | (Calendar::Buddhist, "be") | (Calendar::Roc, "roc") => Some(n),
            (Calendar::Gregory | Calendar::Japanese, "bce" | "bc") | (Calendar::Roc, "broc") => Some(1.0 - n),
            (Calendar::Japanese, "meiji") => Some(n + MEIJI_BEFORE as f64),
            (Calendar::Japanese, _) => JAPAN.iter().find(|e| e.0 == era).map(|e| n + (e.1.y - 1) as f64),
            _ => None,
        }
    }
}

// Writing.

pub fn year_text(y: i64) -> String {
    if (0..=9999).contains(&y) { format!("{y:04}") } else { format!("{}{:06}", if y < 0 { '-' } else { '+' }, y.abs()) }
}
pub fn date_text(d: Date) -> String {
    format!("{}-{:02}-{:02}", year_text(d.y), d.m, d.d)
}

/// How much of the time to write.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Precision {
    Minute,
    /// As many digits after the seconds as it takes.
    Auto,
    Digits(usize),
}

pub fn fraction_text(ns: i128, p: Precision) -> String {
    let all = format!(".{ns:09}");
    match p {
        Precision::Digits(n) if n > 0 => all[..=n].to_string(),
        Precision::Auto if ns != 0 => all.trim_end_matches('0').to_string(),
        _ => String::new(),
    }
}
pub fn time_text(t: i128, p: Precision) -> String {
    let c = clock(t);
    if p == Precision::Minute {
        return format!("{:02}:{:02}", c[0], c[1]);
    }
    format!("{:02}:{:02}:{:02}{}", c[0], c[1], c[2], fraction_text(t % 1_000_000_000, p))
}
/// `+01:00`, with seconds if there are any.
pub fn offset_text(ns: i128) -> String {
    let p = if ns % Minute.len() == 0 { Precision::Minute } else { Precision::Auto };
    format!("{}{}", if ns < 0 { '-' } else { '+' }, time_text(ns.abs(), p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding() {
        // Of 25 and -25 to tens, and of 35 as a moment before 1970.
        let want = [(30, -20), (20, -30), (30, -30), (20, -20), (30, -20), (20, -30), (30, -30), (20, -20), (20, -20)];
        for ((mode, name), (up, down)) in ROUNDS.into_iter().zip(want) {
            assert_eq!((round(25, 10, mode), round(-25, 10, mode)), (up, down), "{name}");
            assert_eq!(round(25, 10, mode.negated()), -down, "{name}");
        }
        assert_eq!([Round::Expand, Round::Trunc, Round::HalfExpand, Round::HalfEven].map(|m| round_moment(-35, 10, m)), [-30, -40, -30, -40]);
        assert_eq!((round(26, 10, Round::HalfTrunc), round(24, 10, Round::HalfExpand), round(20, 10, Round::Expand)), (30, 20, 20));
    }

    #[test]
    fn fractions() {
        assert_eq!(ratio(1, 3), 1.0 / 3.0);
        assert_eq!(ratio(-7, 2), -3.5);
        assert_eq!(ratio(0, -5), 0.0);
        assert_eq!(ratio((1 << 53) + 1, 1), 9007199254740992.0);
        assert_eq!(ratio(((1 << 53) + 1) * 1000 + 1, 1000), 9007199254740994.0);
        assert_eq!(ratio(LONGEST, DAY), (1u64 << 53) as f64 / 86400.0);
    }

    #[test]
    fn dates() {
        assert_eq!(Date::of_days(-1), Date::new(1969, 12, 31));
        assert_eq!(Date::new(2024, 12, 30).week(), (1, 2025));
        assert_eq!(Date::new(2021, 1, 1).week(), (53, 2020));
        assert_eq!((Date::new(2024, 12, 31).day_of_year(), Date::new(2027, 1, 1).weekday()), (366, 5));
        let (a, b) = (Date::new(2020, 1, 31), Date::new(2021, 3, 1));
        assert_eq!(until(a, b, Year), Span::new(1, 1, 0, 1));
        assert_eq!(until(b, a, Year), Span::new(-1, -1, 0, -1));
        assert_eq!(until(a, b, Month), Span::new(0, 13, 0, 1));
        assert_eq!(until(a, b, Week), Span::new(0, 0, 56, 3));
        assert_eq!(until(a, b, Day), Span::new(0, 0, 0, 395));
        assert_eq!(add(a, Span::new(0, 1, 0, 0), false), Some(Date::new(2020, 2, 29)));
        assert_eq!(add(a, Span::new(0, 1, 0, 0), true), None);
        assert!(Date::new(275760, 9, 13).in_range() && !Date::new(275760, 9, 14).in_range());
        assert!(Date::new(-271821, 4, 19).in_range() && !Date::new(-271821, 4, 18).in_range());
    }

    #[test]
    fn eras() {
        let d = Date::new(2019, 4, 30);
        assert_eq!(CALENDARS.map(|c| c.0.era(d)), [None, Some(("ce", 2019)), Some(("heisei", 31)), Some(("be", 2562)), Some(("roc", 108))]);
        assert_eq!(Calendar::Japanese.era(Date::new(1873, 1, 1)), Some(("meiji", 6)));
        assert_eq!(Calendar::Japanese.era(Date::new(1872, 12, 31)), Some(("ce", 1872)));
        assert_eq!(Calendar::Roc.era(Date::new(1911, 1, 1)), Some(("broc", 1)));
        assert_eq!(Calendar::Japanese.year_of_era("showa", 64.0), Some(1989.0));
        assert_eq!(Calendar::Gregory.year_of_era("reiwa", 1.0), None);
    }
}
