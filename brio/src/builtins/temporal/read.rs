//! What scripts give to the functions of Temporal: options, objects with fields, and strings.
//! The order in which properties are read is that of the standard, as a script can see it.

use super::parse::{self, Parsed};
use super::*;
use crate::convert::Hint;

pub const NO_DATE: &str = "There is no such date";
pub const NO_DURATION: &str = "The parts do not make a duration";
pub const CROSSED: &str = "largestUnit is smaller than smallestUnit";

// Numbers.

/// A whole number, without what comes after the point.
pub fn int(vm: &mut Vm, v: Value) -> Res<f64> {
    let n = vm.to_num(v)?;
    need(vm, n.is_finite().then_some(n.trunc() + 0.0), "The number is not finite")
}
/// A number that has to be whole.
pub fn whole(vm: &mut Vm, v: Value) -> Res<f64> {
    let n = vm.to_num(v)?;
    need(vm, (n.is_finite() && n.trunc() == n).then_some(n + 0.0), "The number is not whole")
}
/// The parts of a time as arguments, where 0 may be left out.
pub fn clock_args(vm: &mut Vm, args: Args, from: usize) -> Res<[f64; 6]> {
    let mut t = [0.0; 6];
    for (i, t) in t.iter_mut().enumerate() {
        let v = args.get(from + i);
        if !v.is_undef() {
            *t = int(vm, v)?;
        }
    }
    Ok(t)
}

// Options.

pub type Options = Option<Gc<Obj>>;

pub fn options(vm: &mut Vm, v: Value) -> Res<Options> {
    if v.is_undef() || v.is_obj() { Ok(v.to_obj()) } else { vm.type_err("The options are not an object") }
}
/// Where a string stands for the one option that is needed.
pub fn string_or_options(vm: &mut Vm, v: Value, name: &str) -> Res<Options> {
    if v.is_undef() {
        return vm.type_err(&format!("The {name} is missing"));
    }
    if v.is_str() {
        let o = vm.object_of(Class::Object, None, Data::None);
        vm.put_name(o, name, v, crate::value::ALL);
        return Ok(Some(o));
    }
    options(vm, v)
}
pub fn get(vm: &mut Vm, o: Options, name: &str) -> Res {
    o.map_or(Ok(UNDEFINED), |o| vm.get_name(o, name))
}
/// An option that is one of some words.
pub fn choose<T: Copy>(vm: &mut Vm, o: Options, name: &str, list: &[(T, &str)]) -> Res<Option<T>> {
    let v = get(vm, o, name)?;
    if v.is_undef() {
        return Ok(None);
    }
    let s = vm.to_text(v)?;
    match list.iter().find(|x| x.1 == s) {
        Some(x) => Ok(Some(x.0)),
        None => vm.range_err(&format!("{s} is not a valid {name}")),
    }
}

/// Must the numbers be right? Otherwise what is too large is brought down to what there is.
pub fn overflow(vm: &mut Vm, o: Options) -> Res<bool> {
    Ok(choose(vm, o, "overflow", &[(false, "constrain"), (true, "reject")])?.unwrap_or(false))
}
pub fn disambiguation(vm: &mut Vm, o: Options) -> Res<Choice> {
    let list = [(Choice::Compatible, "compatible"), (Choice::Earlier, "earlier"), (Choice::Later, "later"), (Choice::Reject, "reject")];
    Ok(choose(vm, o, "disambiguation", &list)?.unwrap_or(Choice::Compatible))
}
/// What to do with an offset that may not be that of the time zone.
#[derive(Clone, Copy, PartialEq)]
pub enum Offsets {
    Prefer,
    Use,
    Ignore,
    Reject,
}
pub fn offset_option(vm: &mut Vm, o: Options, usual: Offsets) -> Res<Offsets> {
    let list = [(Offsets::Prefer, "prefer"), (Offsets::Use, "use"), (Offsets::Ignore, "ignore"), (Offsets::Reject, "reject")];
    Ok(choose(vm, o, "offset", &list)?.unwrap_or(usual))
}
pub fn rounding_mode(vm: &mut Vm, o: Options, usual: Round) -> Res<Round> {
    Ok(choose(vm, o, "roundingMode", &ROUNDS)?.unwrap_or(usual))
}
#[derive(Clone, Copy, PartialEq)]
pub enum Show {
    Auto,
    Always,
    Never,
    Critical,
}
pub fn show_calendar(vm: &mut Vm, o: Options) -> Res<Show> {
    let list = [(Show::Auto, "auto"), (Show::Always, "always"), (Show::Never, "never"), (Show::Critical, "critical")];
    Ok(choose(vm, o, "calendarName", &list)?.unwrap_or(Show::Auto))
}
pub fn calendar_note(c: Calendar, show: Show) -> String {
    match show {
        Show::Never => String::new(),
        Show::Auto if c == Calendar::Iso => String::new(),
        _ => format!("[{}u-ca={}]", if show == Show::Critical { "!" } else { "" }, c.id()),
    }
}
/// How many digits of the second to write.
pub fn digits(vm: &mut Vm, o: Options) -> Res<Precision> {
    const WRONG: &str = "fractionalSecondDigits is not auto or from 0 to 9";
    let v = get(vm, o, "fractionalSecondDigits")?;
    if v.is_undef() {
        return Ok(Precision::Auto);
    }
    if !v.is_num() {
        let auto = vm.to_text(v)? == "auto";
        return need(vm, auto.then_some(Precision::Auto), WRONG);
    }
    let n = v.as_num().floor();
    need(vm, (0.0..=9.0).contains(&n).then_some(Precision::Digits(n as usize)), WRONG)
}
/// Every how many units to round to.
pub fn increment(vm: &mut Vm, o: Options) -> Res<i128> {
    let v = get(vm, o, "roundingIncrement")?;
    if v.is_undef() {
        return Ok(1);
    }
    let n = int(vm, v)?;
    need(vm, (1.0..=1e9).contains(&n).then_some(n as i128), "The roundingIncrement is out of range")
}
pub fn check_step(vm: &mut Vm, step: i128, most: i128, inclusive: bool) -> Res<()> {
    let ok = most % step == 0 && (step < most || inclusive || most == 1);
    need(vm, ok.then_some(()), "The roundingIncrement does not divide the next larger unit")
}

/// A unit that was given, or none inside if it was `auto`.
pub type Asked = Option<Option<Unit>>;
pub type Group = (Unit, Unit);
pub const ALL_UNITS: Group = (Unit::Year, Unit::Nano);
pub const DATES: Group = (Unit::Year, Unit::Day);
pub const TIMES: Group = (Unit::Hour, Unit::Nano);

pub fn unit(vm: &mut Vm, o: Options, name: &str) -> Res<Asked> {
    let v = get(vm, o, name)?;
    if v.is_undef() {
        return Ok(None);
    }
    let s = vm.to_text(v)?;
    if s == "auto" {
        return Ok(Some(None));
    }
    match UNITS.iter().find(|u| s.strip_prefix(u.1).is_some_and(|rest| matches!(rest, "" | "s"))) {
        Some(u) => Ok(Some(Some(u.0))),
        None => vm.range_err(&format!("{s} is not a valid {name}")),
    }
}
/// The unit if one was given, which has to be from a group.
pub fn in_group(vm: &mut Vm, u: Asked, g: Group, name: &str) -> Res<Option<Unit>> {
    match u {
        None => Ok(None),
        Some(Some(u)) if (g.0..=g.1).contains(&u) => Ok(Some(u)),
        _ => vm.range_err(&format!("This {name} cannot be used here")),
    }
}
/// How finely to write a time: as a number of digits, and the nanoseconds to round to.
pub fn precision(vm: &mut Vm, u: Asked, digits: Precision) -> Res<(Precision, i128)> {
    let p = match in_group(vm, u, (Unit::Minute, Unit::Nano), "smallestUnit")? {
        None => digits,
        Some(Unit::Minute) => Precision::Minute,
        Some(u) => Precision::Digits((u as usize - Unit::Second as usize) * 3),
    };
    Ok((p, match p {
        Precision::Minute => Unit::Minute.len(),
        Precision::Auto => 1,
        Precision::Digits(n) => 10i128.pow(9 - n as u32),
    }))
}
/// What `until` and `since` are to give. `usual`: the smallest unit, and the largest if that is not larger.
pub fn settings(vm: &mut Vm, v: Value, back: bool, g: Group, smallest: Unit, largest: Unit, barred: &[Unit]) -> Res<Rounding> {
    let o = options(vm, v)?;
    let big = unit(vm, o, "largestUnit")?;
    let (step, mode, small) = (increment(vm, o)?, rounding_mode(vm, o, Round::Trunc)?, unit(vm, o, "smallestUnit")?);
    let big = if big == Some(None) { None } else { in_group(vm, big, g, "largestUnit")? };
    let small = in_group(vm, small, g, "smallestUnit")?.unwrap_or(smallest);
    if barred.contains(&small) || big.is_some_and(|b| barred.contains(&b)) {
        return vm.range_err("This unit cannot be used here");
    }
    let largest = big.unwrap_or(largest.min(small));
    if largest > small {
        return vm.range_err(CROSSED);
    }
    if let Some(most) = small.most() {
        check_step(vm, step, most, false)?;
    }
    Ok(Rounding { largest, smallest: small, step, mode: if back { mode.negated() } else { mode } })
}
/// What `round` is to do. The units are `from` one on.
pub fn round_to(vm: &mut Vm, v: Value, from: Unit) -> Res<Rounding> {
    let o = string_or_options(vm, v, "smallestUnit")?;
    let (step, mode, u) = (increment(vm, o)?, rounding_mode(vm, o, Round::HalfExpand)?, unit(vm, o, "smallestUnit")?);
    let u = in_group(vm, u, (from, Unit::Nano), "smallestUnit")?;
    let smallest = need(vm, u, "The smallestUnit is missing")?;
    Ok(Rounding { largest: smallest, smallest, step, mode })
}

// Calendars and time zones.

const NO_CALENDAR: &str = "The calendar is not known";

/// From an argument of a constructor.
pub fn calendar_named(vm: &mut Vm, v: Value) -> Res<Calendar> {
    if v.is_undef() {
        return Ok(Calendar::Iso);
    }
    if !v.is_str() {
        return vm.type_err("The calendar is not a string");
    }
    need(vm, Calendar::named(&v.as_str().to_string()), NO_CALENDAR)
}
pub fn to_calendar(vm: &mut Vm, v: Value) -> Res<Calendar> {
    if let Some(c) = slot(v).and_then(Temporal::calendar) {
        return Ok(c);
    }
    if !v.is_str() {
        return vm.type_err("The calendar is not a string");
    }
    let s = v.as_str().to_string();
    let c = match parse::any(&s) {
        Some(p) => Calendar::named(p.calendar.as_deref().unwrap_or("iso8601")),
        None => Calendar::named(&s),
    };
    need(vm, c, NO_CALENDAR)
}
fn calendar_of(vm: &mut Vm, o: Gc<Obj>) -> Res<Calendar> {
    if let Some(c) = slot(Value::obj(o)).and_then(Temporal::calendar) {
        return Ok(c);
    }
    let v = vm.get_name(o, "calendar")?;
    if v.is_undef() { Ok(Calendar::Iso) } else { to_calendar(vm, v) }
}
fn calendar_in(vm: &mut Vm, p: &Parsed) -> Res<Calendar> {
    need(vm, Calendar::named(p.calendar.as_deref().unwrap_or("iso8601")), NO_CALENDAR)
}
pub fn same_calendar(vm: &mut Vm, a: Calendar, b: Calendar) -> Res<()> {
    need(vm, (a == b).then_some(()), "The calendars are not the same")
}
pub fn zone_named(vm: &mut Vm, s: &str) -> Res<Zone> {
    need(vm, Zone::named(s), "The time zone is not known")
}
pub fn to_zone(vm: &mut Vm, v: Value) -> Res<Zone> {
    if let Some(Temporal::Zoned(_, z, _)) = slot(v) {
        return Ok(z.clone());
    }
    if !v.is_str() {
        return vm.type_err("The time zone is not a string");
    }
    let s = v.as_str().to_string();
    if parse::zone(&s).is_some() {
        return zone_named(vm, &s);
    }
    match parse::any(&s) {
        Some(Parsed { zone: Some(z), .. }) => zone_named(vm, &z),
        Some(Parsed { utc: true, .. }) => zone_named(vm, "UTC"),
        Some(Parsed { offset: Some(o), .. }) if !o.fine => Ok(Zone::Offset((o.ns / Unit::Minute.len()) as i64)),
        _ => vm.range_err("There is no time zone in this"),
    }
}

// Objects with fields.

pub const YEAR: u8 = 1;
pub const MONTH: u8 = 2;
pub const DAY_OF_MONTH: u8 = 4;
pub const DATE: u8 = 7;
pub const CLOCK: u8 = 8;
pub const OFFSET: u8 = 16;
pub const ZONE: u8 = 32;

pub enum Kind {
    Date,
    YearMonth,
    MonthDay,
}

/// The parts of dates and times that an object has.
#[derive(Default)]
pub struct Fields {
    pub year: Option<f64>,
    pub era: Option<String>,
    pub era_year: Option<f64>,
    pub month: Option<f64>,
    /// The month by its code. Of a leap month, or beyond December, it is 0, as no calendar here has those.
    pub code: Option<f64>,
    pub day: Option<f64>,
    pub clock: [Option<f64>; 6],
    pub offset: Option<i128>,
    pub zone: Option<Zone>,
}

/// An object with some fields, which is not itself one of Temporal's.
pub fn partial(vm: &mut Vm, v: Value) -> Res<Gc<Obj>> {
    let Some(o) = v.to_obj() else { return vm.type_err("The fields are not an object") };
    if !matches!(slot(v), None | Some(Temporal::Instant(_) | Temporal::Duration(_))) {
        return vm.type_err("The fields are an object of Temporal");
    }
    for name in ["calendar", "timeZone"] {
        if !vm.get_name(o, name)?.is_undef() {
            return vm.type_err(&format!("The {name} cannot be changed this way"));
        }
    }
    Ok(o)
}

fn text(vm: &mut Vm, v: Value, name: &str) -> Res<String> {
    let v = vm.to_prim(v, Hint::String)?;
    if v.is_str() { Ok(v.as_str().to_string()) } else { vm.type_err(&format!("The {name} is not a string")) }
}
fn month_code(vm: &mut Vm, v: Value) -> Res<f64> {
    let s = text(vm, v, "monthCode")?;
    let n = match *s.as_bytes() {
        [b'M', a @ b'0'..=b'9', b @ b'0'..=b'9'] if (a, b) != (b'0', b'0') => Some((a - b'0') as f64 * 10.0 + (b - b'0') as f64),
        [b'M', b'0'..=b'9', b'0'..=b'9', b'L'] => Some(0.0),
        _ => None,
    };
    need(vm, n, "The monthCode is not one").map(|n| if n > 12.0 { 0.0 } else { n })
}

impl Fields {
    /// Read those of a set. `some`: any will do, but there has to be one.
    pub fn read(vm: &mut Vm, o: Gc<Obj>, c: Calendar, set: u8, some: bool) -> Res<Fields> {
        let (mut f, mut any) = (Fields::default(), false);
        let eras = if c.has_eras() { YEAR } else { 0 };
        let order = [
            ("day", DAY_OF_MONTH),
            ("era", eras),
            ("eraYear", eras),
            ("hour", CLOCK),
            ("microsecond", CLOCK),
            ("millisecond", CLOCK),
            ("minute", CLOCK),
            ("month", MONTH),
            ("monthCode", MONTH),
            ("nanosecond", CLOCK),
            ("offset", OFFSET),
            ("second", CLOCK),
            ("timeZone", ZONE),
            ("year", YEAR),
        ];
        for (name, of) in order {
            if set & of == 0 {
                continue;
            }
            let v = vm.get_name(o, name)?;
            if v.is_undef() {
                if name == "timeZone" && set & NEEDED != 0 {
                    return vm.type_err("The timeZone is missing");
                }
                continue;
            }
            any = true;
            match name {
                "era" => f.era = Some(vm.to_text(v)?),
                "monthCode" => f.code = Some(month_code(vm, v)?),
                "offset" => {
                    let s = text(vm, v, "offset")?;
                    f.offset = Some(need(vm, parse::offset(&s), "The offset is not one")?.ns);
                }
                "timeZone" => f.zone = Some(to_zone(vm, v)?),
                _ => {
                    let n = int(vm, v)?;
                    let to = match name {
                        "day" | "month" if n < 1.0 => return vm.range_err(&format!("The {name} is less than 1")),
                        "day" => &mut f.day,
                        "month" => &mut f.month,
                        "year" => &mut f.year,
                        "eraYear" => &mut f.era_year,
                        "hour" => &mut f.clock[0],
                        "minute" => &mut f.clock[1],
                        "second" => &mut f.clock[2],
                        "millisecond" => &mut f.clock[3],
                        "microsecond" => &mut f.clock[4],
                        _ => &mut f.clock[5],
                    };
                    *to = Some(n);
                }
            }
        }
        if some && !any {
            return vm.type_err("There are no fields that could be used");
        }
        Ok(f)
    }
    pub fn of(d: Date, c: Calendar) -> Fields {
        Fields { year: Some((d.y + c.zero()) as f64), code: Some(d.m as f64), day: Some(d.d as f64), ..Fields::default() }
    }
    pub fn with_time(self, t: i128) -> Fields {
        Fields { clock: iso::clock(t).map(|n| Some(n as f64)), ..self }
    }
    /// With others in place of these. The ways to give a year or a month go together.
    pub fn merged(self, new: Fields) -> Fields {
        let year = new.year.is_some() || new.era.is_some() || new.era_year.is_some();
        let month = new.month.is_some() || new.code.is_some();
        let mut clock = new.clock;
        clock.iter_mut().zip(self.clock).for_each(|(n, old)| *n = n.or(old));
        Fields {
            year: if year { new.year } else { self.year },
            code: if month { new.code } else { self.code },
            day: new.day.or(self.day),
            clock,
            offset: new.offset.or(self.offset),
            ..new
        }
    }
    /// The date that the fields make up.
    pub fn date(&self, vm: &mut Vm, c: Calendar, kind: Kind, reject: bool) -> Res<Date> {
        let of_year = !matches!(kind, Kind::MonthDay);
        if self.era.is_some() != self.era_year.is_some() {
            return vm.type_err("The era and the eraYear go together");
        }
        let has_year = self.year.is_some() || self.era.is_some();
        // A month of a calendar with a year of its own could be another in another year.
        if !has_year && (of_year || c != Calendar::Iso && self.month.is_some()) {
            return vm.type_err("The year is missing");
        }
        let day = match (self.day, &kind) {
            (_, Kind::YearMonth) => 1.0,
            (Some(d), _) => d,
            _ => return vm.type_err("The day is missing"),
        };
        let Some(month) = self.code.or(self.month) else { return vm.type_err("The month is missing") };
        let mut year = self.year.unwrap_or((1972 + c.zero()) as f64);
        if let (Some(e), Some(n)) = (&self.era, self.era_year) {
            let y = need(vm, c.year_of_era(e, n), "The era is not one of this calendar")?;
            if self.year.is_some_and(|x| x != y) {
                return vm.range_err("The year is not that of the era");
            }
            year = y;
        }
        if month == 0.0 || self.month.is_some_and(|m| m != month) {
            return vm.range_err("The month is not that of the monthCode");
        }
        year -= c.zero() as f64;
        if c == Calendar::Iso && !of_year {
            // Any year will do, to see whether February has 29 days.
            year = year.rem_euclid(400.0);
        } else if year.abs() > 300_000.0 {
            return vm.range_err(NO_DATE);
        }
        let (m, d) = if reject { (month, day) } else { (month.min(12.0), day.min(month_len(year as i64, month.min(12.0) as i64) as f64)) };
        let d = need(vm, Date::checked(year, m, d), NO_DATE)?;
        match kind {
            Kind::Date => need(vm, Some(d).filter(|d| d.in_range()), NO_DATE),
            Kind::YearMonth => need(vm, Some(d).filter(|d| d.month_in_range()), NO_DATE),
            Kind::MonthDay if c != Calendar::Iso && !d.in_range() => vm.range_err(NO_DATE),
            Kind::MonthDay => Ok(Date { y: 1972, ..d }),
        }
    }
    pub fn time(&self, vm: &mut Vm, reject: bool) -> Res<i128> {
        need(vm, time_of(self.clock.map(|n| n.unwrap_or(0.0)), reject), "There is no such time")
    }
    pub fn date_time(&self, vm: &mut Vm, c: Calendar, reject: bool) -> Res<DateTime> {
        let d = self.date(vm, c, Kind::Date, reject)?;
        Ok(d.at(self.time(vm, reject)?))
    }
}
/// With `ZONE`: there has to be one.
const NEEDED: u8 = 64;

// What an argument stands for.

fn parsed(vm: &mut Vm, v: Value, what: &str, f: impl Fn(&str) -> Option<Parsed>) -> Res<Parsed> {
    if !v.is_str() {
        return vm.type_err(&format!("This is neither an object nor a string for a {what}"));
    }
    let s = v.as_str().to_string();
    need(vm, f(&s), &format!("{s} is not a {what}"))
}
fn plain(s: &str) -> Option<Parsed> {
    parse::date_time(s, false, false)
}
fn only_overflow(vm: &mut Vm, v: Value) -> Res<bool> {
    let o = options(vm, v)?;
    overflow(vm, o)
}

pub fn to_instant(vm: &mut Vm, v: Value) -> Res<i128> {
    if let Some(Temporal::Instant(at) | Temporal::Zoned(at, ..)) = slot(v) {
        return Ok(*at);
    }
    let v = vm.to_prim(v, Hint::String)?;
    let p = parsed(vm, v, "time with an offset", parse::instant)?;
    let at = p.date().at(p.time.unwrap_or(0)).utc() - p.offset.map_or(0, |o| o.ns);
    need(vm, Some(at).filter(|n| n.abs() <= LAST), RANGE)
}
pub fn to_date(vm: &mut Vm, v: Value, opts: Value) -> Res<(Date, Calendar)> {
    let made = match slot(v) {
        Some(Temporal::Date(d, c)) => Some((*d, *c)),
        Some(Temporal::DateTime(t, c)) => Some((t.date, *c)),
        Some(Temporal::Zoned(at, z, c)) => Some((z.local_time(*at).date, *c)),
        _ => None,
    };
    if let Some(made) = made {
        only_overflow(vm, opts)?;
        return Ok(made);
    }
    if let Some(o) = v.to_obj() {
        let c = calendar_of(vm, o)?;
        let f = Fields::read(vm, o, c, DATE, false)?;
        let reject = only_overflow(vm, opts)?;
        return Ok((f.date(vm, c, Kind::Date, reject)?, c));
    }
    let p = parsed(vm, v, "date", plain)?;
    let c = calendar_in(vm, &p)?;
    only_overflow(vm, opts)?;
    Ok((need(vm, Some(p.date()).filter(|d| d.in_range()), RANGE)?, c))
}
pub fn to_date_time(vm: &mut Vm, v: Value, opts: Value) -> Res<(DateTime, Calendar)> {
    let made = match slot(v) {
        Some(Temporal::DateTime(t, c)) => Some((*t, *c)),
        Some(Temporal::Date(d, c)) => Some((d.at(0), *c)),
        Some(Temporal::Zoned(at, z, c)) => Some((z.local_time(*at), *c)),
        _ => None,
    };
    let (t, c) = if let Some(made) = made {
        only_overflow(vm, opts)?;
        made
    } else if let Some(o) = v.to_obj() {
        let c = calendar_of(vm, o)?;
        let f = Fields::read(vm, o, c, DATE | CLOCK, false)?;
        let reject = only_overflow(vm, opts)?;
        (f.date_time(vm, c, reject)?, c)
    } else {
        let p = parsed(vm, v, "date and time", plain)?;
        let c = calendar_in(vm, &p)?;
        only_overflow(vm, opts)?;
        (p.date().at(p.time.unwrap_or(0)), c)
    };
    Ok((need(vm, Some(t).filter(|t| t.in_range()), RANGE)?, c))
}
pub fn to_time(vm: &mut Vm, v: Value, opts: Value) -> Res<i128> {
    let made = match slot(v) {
        Some(Temporal::Time(t)) => Some(*t),
        Some(Temporal::DateTime(t, _)) => Some(t.time),
        Some(Temporal::Zoned(at, z, _)) => Some(z.local_time(*at).time),
        _ => None,
    };
    if let Some(made) = made {
        only_overflow(vm, opts)?;
        return Ok(made);
    }
    if let Some(o) = v.to_obj() {
        let f = Fields::read(vm, o, Calendar::Iso, CLOCK, true)?;
        let reject = only_overflow(vm, opts)?;
        return f.time(vm, reject);
    }
    let p = parsed(vm, v, "time", parse::time)?;
    only_overflow(vm, opts)?;
    Ok(p.time.unwrap_or(0))
}
pub fn time_or_midnight(vm: &mut Vm, v: Value) -> Res<i128> {
    if v.is_undef() { Ok(0) } else { to_time(vm, v, UNDEFINED) }
}
pub fn to_year_month(vm: &mut Vm, v: Value, opts: Value) -> Res<(Date, Calendar)> {
    if let Some(Temporal::YearMonth(d, c)) = slot(v) {
        only_overflow(vm, opts)?;
        return Ok((*d, *c));
    }
    if let Some(o) = v.to_obj() {
        let c = calendar_of(vm, o)?;
        let f = Fields::read(vm, o, c, YEAR | MONTH, false)?;
        let reject = only_overflow(vm, opts)?;
        return Ok((f.date(vm, c, Kind::YearMonth, reject)?, c));
    }
    let p = parsed(vm, v, "month", parse::year_month)?;
    let c = calendar_in(vm, &p)?;
    only_overflow(vm, opts)?;
    Ok((need(vm, Some(Date { d: 1, ..p.date() }).filter(|d| d.month_in_range()), RANGE)?, c))
}
pub fn to_month_day(vm: &mut Vm, v: Value, opts: Value) -> Res<(Date, Calendar)> {
    if let Some(Temporal::MonthDay(d, c)) = slot(v) {
        only_overflow(vm, opts)?;
        return Ok((*d, *c));
    }
    if let Some(o) = v.to_obj() {
        let c = calendar_of(vm, o)?;
        let f = Fields::read(vm, o, c, DATE, false)?;
        let reject = only_overflow(vm, opts)?;
        return Ok((f.date(vm, c, Kind::MonthDay, reject)?, c));
    }
    let p = parsed(vm, v, "day of a month", parse::month_day)?;
    let c = calendar_in(vm, &p)?;
    only_overflow(vm, opts)?;
    let d = p.date();
    if c != Calendar::Iso && !d.in_range() {
        return vm.range_err(RANGE);
    }
    Ok((Date { y: 1972, ..d }, c))
}

/// What is known of the offset from UTC.
#[derive(Clone, Copy)]
pub enum Given {
    Nothing,
    Utc,
    Offset(i128),
}
impl Given {
    fn of(p: &Parsed) -> Given {
        if p.utc { Given::Utc } else { p.offset.map_or(Given::Nothing, |o| Given::Offset(o.ns)) }
    }
}
/// The moment of a time in a zone. Without the time: when the day begins. `loose`: the offset is to the minute.
pub fn moment_of(d: Date, time: Option<i128>, given: Given, z: &Zone, choice: Choice, offsets: Offsets, loose: bool) -> Option<i128> {
    let Some(time) = time else { return start_of_day(z, d) };
    let t = d.at(time);
    let ns = match given {
        Given::Nothing => None,
        Given::Utc => return Some(t.utc()),
        Given::Offset(_) if offsets == Offsets::Ignore => None,
        Given::Offset(ns) if offsets == Offsets::Use => return Some(t.utc() - ns),
        Given::Offset(ns) => Some(ns),
    };
    let Some(ns) = ns else {
        return Some(t).filter(|t| t.in_range()).and_then(|t| moment(z, t, choice));
    };
    if d.days().abs() > 100_000_000 {
        return None;
    }
    let all = z.moments(t);
    let fits = |at: &i128| {
        let off = t.utc() - at;
        off == ns || loose && round(off, Unit::Minute.len(), Round::HalfExpand) == ns
    };
    match all.iter().find(|m| fits(m)) {
        Some(at) => Some(*at),
        None if offsets == Offsets::Reject => None,
        None => pick(z, t, &all, choice),
    }
}
pub fn to_zoned(vm: &mut Vm, v: Value, opts: Value) -> Res<(i128, Zone, Calendar)> {
    let read = |vm: &mut Vm| -> Res<_> {
        let o = options(vm, opts)?;
        Ok((disambiguation(vm, o)?, offset_option(vm, o, Offsets::Reject)?, overflow(vm, o)?))
    };
    if let Some(Temporal::Zoned(at, z, c)) = slot(v) {
        read(vm)?;
        return Ok((*at, z.clone(), *c));
    }
    let (at, z, c) = if let Some(o) = v.to_obj() {
        let c = calendar_of(vm, o)?;
        let f = Fields::read(vm, o, c, DATE | CLOCK | OFFSET | ZONE | NEEDED, false)?;
        let (choice, offsets, reject) = read(vm)?;
        let t = f.date_time(vm, c, reject)?;
        let z = f.zone.unwrap();
        (moment_of(t.date, Some(t.time), f.offset.map_or(Given::Nothing, Given::Offset), &z, choice, offsets, false), z, c)
    } else {
        let p = parsed(vm, v, "time in a zone", |s| parse::date_time(s, true, false))?;
        let z = zone_named(vm, p.zone.as_ref().unwrap())?;
        let c = calendar_in(vm, &p)?;
        let (choice, offsets, _) = read(vm)?;
        (moment_of(p.date(), p.time, Given::of(&p), &z, choice, offsets, p.offset.is_some_and(|o| !o.fine)), z, c)
    };
    Ok((need(vm, at.filter(|n| n.abs() <= LAST), "There is no such time in this time zone")?, z, c))
}
pub(super) fn relative_to(vm: &mut Vm, o: Options) -> Res<Start> {
    let v = get(vm, o, "relativeTo")?;
    match slot(v) {
        Some(Temporal::Zoned(at, z, _)) => return Ok(Start::Zoned(*at, z.clone())),
        Some(Temporal::Date(d, _)) => return Ok(Start::Date(*d)),
        Some(Temporal::DateTime(t, _)) => return Ok(Start::Date(t.date)),
        _ if v.is_undef() => return Ok(Start::None),
        _ => {}
    }
    let (d, time, given, z, loose) = if let Some(o) = v.to_obj() {
        let c = calendar_of(vm, o)?;
        let f = Fields::read(vm, o, c, DATE | CLOCK | OFFSET | ZONE, false)?;
        let t = f.date_time(vm, c, false)?;
        (t.date, Some(t.time), f.offset.map_or(Given::Nothing, Given::Offset), f.zone, false)
    } else {
        let p = parsed(vm, v, "date or a time in a zone", |s| parse::date_time(s, true, false).or_else(|| plain(s)))?;
        let z = match &p.zone {
            Some(z) => Some(zone_named(vm, z)?),
            None => None,
        };
        calendar_in(vm, &p)?;
        (p.date(), p.time, Given::of(&p), z, p.offset.is_some_and(|o| !o.fine))
    };
    let Some(z) = z else { return Ok(Start::Date(need(vm, Some(d).filter(|d| d.in_range()), RANGE)?)) };
    let at = moment_of(d, time, given, &z, Choice::Compatible, Offsets::Reject, loose);
    Ok(Start::Zoned(need(vm, at.filter(|n| n.abs() <= LAST), "There is no such time in this time zone")?, z))
}

pub fn read_duration(vm: &mut Vm, o: Gc<Obj>, old: Length) -> Res<Length> {
    let (mut l, mut any) = (old, false);
    for (name, i) in [("days", 3), ("hours", 4), ("microseconds", 8), ("milliseconds", 7), ("minutes", 5), ("months", 1), ("nanoseconds", 9), ("seconds", 6), ("weeks", 2), ("years", 0)] {
        let v = vm.get_name(o, name)?;
        if !v.is_undef() {
            l.0[i] = whole(vm, v)?;
            any = true;
        }
    }
    if !any {
        return vm.type_err("There are no parts of a duration");
    }
    need(vm, l.checked(), NO_DURATION)
}
pub fn to_duration(vm: &mut Vm, v: Value) -> Res<Length> {
    if let Some(Temporal::Duration(l)) = slot(v) {
        return Ok(*l);
    }
    if let Some(o) = v.to_obj() {
        return read_duration(vm, o, Length::ZERO);
    }
    if !v.is_str() {
        return vm.type_err("This is neither an object nor a string for a duration");
    }
    let s = v.as_str().to_string();
    need(vm, parse::duration(&s).and_then(|l| Length(l).checked()), &format!("{s} is not a duration"))
}
/// What `add` and `subtract` get: the duration, and whether the result has to have that very day.
pub fn added(vm: &mut Vm, args: Args, back: bool) -> Res<(Length, bool)> {
    let l = to_duration(vm, args.get(0))?;
    Ok((if back { l.negated() } else { l }, only_overflow(vm, args.get(1))?))
}
