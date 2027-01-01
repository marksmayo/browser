//! `Temporal`: dates, times, time zones and durations. It is made when a script first asks for it.
//! Of the calendars there are those with the months of ISO 8601: see `iso::Calendar`.

mod iso;
mod parse;
mod read;
mod span;
mod zone;

use crate::bigint::BigInt;
use crate::realm::{P, Realm};
use crate::value::*;
use crate::vm::Vm;
use iso::*;
use read::*;
use span::*;
use zone::Zone;

/// What the objects are about. All of them never change. A month has its first day, and a day of no
/// certain year has one of 1972, though scripts may ask for others.
pub enum Temporal {
    /// In nanoseconds since 1970.
    Instant(i128),
    Zoned(i128, Zone, Calendar),
    DateTime(DateTime, Calendar),
    Date(Date, Calendar),
    /// In nanoseconds since midnight.
    Time(i128),
    YearMonth(Date, Calendar),
    MonthDay(Date, Calendar),
    Duration(Length),
}

impl Temporal {
    fn proto(&self) -> P {
        match self {
            Temporal::Instant(_) => P::Instant,
            Temporal::Zoned(..) => P::ZonedDateTime,
            Temporal::DateTime(..) => P::PlainDateTime,
            Temporal::Date(..) => P::PlainDate,
            Temporal::Time(_) => P::PlainTime,
            Temporal::YearMonth(..) => P::PlainYearMonth,
            Temporal::MonthDay(..) => P::PlainMonthDay,
            Temporal::Duration(_) => P::Duration,
        }
    }
    fn calendar(&self) -> Option<Calendar> {
        match self {
            Temporal::Zoned(_, _, c) | Temporal::DateTime(_, c) | Temporal::Date(_, c) | Temporal::YearMonth(_, c) | Temporal::MonthDay(_, c) => Some(*c),
            _ => None,
        }
    }
}

fn slot(v: Value) -> Option<&'static Temporal> {
    // The object stays where it is, and what is in it is never replaced.
    match v.to_obj().map(|o| unsafe { &(*o.0).data }) {
        Some(Data::Temporal(t)) => Some(unsafe { &*(&**t as *const Temporal) }),
        _ => None,
    }
}

const RANGE: &str = "The result is out of range";

fn need<T>(vm: &mut Vm, v: Option<T>, or: &str) -> Res<T> {
    match v {
        Some(v) => Ok(v),
        None => vm.range_err(or),
    }
}

/// An object made by `new` on a function, or the usual way.
fn make_for(vm: &mut Vm, t: Temporal, new_target: Value) -> Res {
    let p = t.proto();
    if let Some(nt) = new_target.to_obj() {
        let r = vm.realm_of(nt)?;
        of_realm(vm, r);
    }
    vm.object_for(new_target, p, Class::Temporal, Data::Temporal(Box::new(t))).map(Value::obj)
}
fn make(vm: &mut Vm, t: Temporal) -> Res {
    let r = vm.realm;
    of_realm(vm, r);
    make_for(vm, t, UNDEFINED)
}

fn new_instant(vm: &mut Vm, ns: Option<i128>) -> Res {
    let ns = need(vm, ns.filter(|n| n.abs() <= LAST), RANGE)?;
    make(vm, Temporal::Instant(ns))
}
fn new_zoned(vm: &mut Vm, ns: Option<i128>, z: &Zone, c: Calendar) -> Res {
    let ns = need(vm, ns.filter(|n| n.abs() <= LAST), RANGE)?;
    make(vm, Temporal::Zoned(ns, z.clone(), c))
}
fn new_date_time(vm: &mut Vm, t: DateTime, c: Calendar) -> Res {
    let t = need(vm, Some(t).filter(|t| t.in_range()), RANGE)?;
    make(vm, Temporal::DateTime(t, c))
}
fn new_date(vm: &mut Vm, d: Option<Date>, c: Calendar) -> Res {
    let d = need(vm, d.filter(|d| d.in_range()), RANGE)?;
    make(vm, Temporal::Date(d, c))
}
fn new_month(vm: &mut Vm, d: Date, c: Calendar) -> Res {
    let d = need(vm, Some(d).filter(|d| d.month_in_range()), RANGE)?;
    make(vm, Temporal::YearMonth(d, c))
}
/// `back`: with the sign turned, as `since` has it.
fn new_length(vm: &mut Vm, l: Option<Length>, back: bool) -> Res {
    let l = need(vm, l, "The duration is out of range")?;
    make(vm, Temporal::Duration(if back { l.negated() } else { l }))
}
fn between_result(vm: &mut Vm, i: Option<Inner>, largest: Unit, back: bool) -> Res {
    new_length(vm, i.and_then(|i| Length::of(i, largest)), back)
}

macro_rules! receivers {
    ($($get:ident: $t:ty, $name:literal, $p:pat => $e:expr;)*) => {$(
        fn $get(vm: &mut Vm, this: Value) -> Res<$t> {
            match slot(this) {
                Some($p) => Ok($e),
                _ => vm.type_err(concat!("this is not a Temporal.", $name)),
            }
        }
    )*};
}
receivers! {
    instant: i128, "Instant", Temporal::Instant(n) => *n;
    zoned: (i128, &'static Zone, Calendar), "ZonedDateTime", Temporal::Zoned(n, z, c) => (*n, z, *c);
    date_time: (DateTime, Calendar), "PlainDateTime", Temporal::DateTime(t, c) => (*t, *c);
    date: (Date, Calendar), "PlainDate", Temporal::Date(d, c) => (*d, *c);
    time: i128, "PlainTime", Temporal::Time(t) => *t;
    year_month: (Date, Calendar), "PlainYearMonth", Temporal::YearMonth(d, c) => (*d, *c);
    month_day: (Date, Calendar), "PlainMonthDay", Temporal::MonthDay(d, c) => (*d, *c);
    duration: Length, "Duration", Temporal::Duration(l) => *l;
}
fn zoned_local(vm: &mut Vm, this: Value) -> Res<(DateTime, Calendar)> {
    let (at, z, c) = zoned(vm, this)?;
    Ok((z.local_time(at), c))
}
fn zoned_date(vm: &mut Vm, this: Value) -> Res<(Date, Calendar)> {
    zoned_local(vm, this).map(|t| (t.0.date, t.1))
}
fn date_time_date(vm: &mut Vm, this: Value) -> Res<(Date, Calendar)> {
    date_time(vm, this).map(|t| (t.0.date, t.1))
}
fn zoned_time(vm: &mut Vm, this: Value) -> Res<i128> {
    zoned_local(vm, this).map(|t| t.0.time)
}
fn date_time_time(vm: &mut Vm, this: Value) -> Res<i128> {
    date_time(vm, this).map(|t| t.0.time)
}

fn number(n: i64) -> Value {
    Value::num(n as f64)
}
fn big(vm: &mut Vm, n: i128) -> Value {
    let u = n.unsigned_abs();
    let b = BigInt::from_u64((u >> 64) as u64).shl(64).add(&BigInt::from_u64(u as u64));
    vm.big(if n < 0 { b.neg() } else { b })
}
/// Nanoseconds since 1970 as scripts give them.
fn epoch(vm: &mut Vm, v: Value) -> Res<i128> {
    let v = vm.to_big(v)?;
    let b = &v.as_big().n;
    let ns = (b.bits() < 100).then(|| {
        let u = if b.is_neg() { b.neg() } else { b.clone() };
        let n = (u.shr(64).to_u64() as i128) << 64 | u.to_u64() as i128;
        if b.is_neg() { -n } else { n }
    });
    need(vm, ns.filter(|n| n.abs() <= LAST), "The time is out of range")
}
fn ms(at: i128) -> Value {
    number(at.div_euclid(1_000_000) as i64)
}
fn order<T: Ord>(a: T, b: T) -> Res {
    Ok(Value::int(a.cmp(&b) as i32))
}

/// What a date has by some name.
fn part(vm: &mut Vm, name: &str, d: Date, c: Calendar) -> Value {
    let iso = c == Calendar::Iso;
    match name {
        "calendarId" => vm.str(c.id()),
        "era" => c.era(d).map_or(UNDEFINED, |e| vm.str(e.0)),
        "eraYear" => c.era(d).map_or(UNDEFINED, |e| number(e.1)),
        "year" => number(d.y + c.zero()),
        "month" => number(d.m),
        "monthCode" => vm.str(&format!("M{:02}", d.m)),
        "day" => number(d.d),
        "dayOfWeek" => number(d.weekday()),
        "dayOfYear" => number(d.day_of_year()),
        "weekOfYear" if iso => number(d.week().0),
        "yearOfWeek" if iso => number(d.week().1),
        "daysInWeek" => number(7),
        "daysInMonth" => number(month_len(d.y, d.m)),
        "daysInYear" => number(365 + leap(d.y) as i64),
        "monthsInYear" => number(12),
        "inLeapYear" => Value::bool(leap(d.y)),
        _ => UNDEFINED,
    }
}
macro_rules! parts {
    ($vm:ident, $p:ident, $get:ident, $($n:literal)*) => {
        $vm.getters_on($p, &[$(($n, |vm, this, _| {
            let (d, c) = $get(vm, this)?;
            Ok(part(vm, $n, d, c))
        })),*])
    };
}
macro_rules! whole_date {
    ($vm:ident, $p:ident, $get:ident) => {
        parts!($vm, $p, $get, "calendarId" "era" "eraYear" "year" "month" "monthCode" "day" "dayOfWeek" "dayOfYear" "weekOfYear" "yearOfWeek" "daysInWeek" "daysInMonth" "daysInYear" "monthsInYear" "inLeapYear")
    };
}
macro_rules! whole_time {
    ($vm:ident, $p:ident, $get:ident) => {
        whole_time!($vm, $p, $get, "hour" 0, "minute" 1, "second" 2, "millisecond" 3, "microsecond" 4, "nanosecond" 5)
    };
    ($vm:ident, $p:ident, $get:ident, $($n:literal $i:literal),*) => {
        $vm.getters_on($p, &[$(($n, |vm, this, _| Ok(number(clock($get(vm, this)?)[$i])))),*])
    };
}

/// The `Temporal` of a world, made if this is the first use.
fn of_realm(vm: &mut Vm, mut r: Gc<Realm>) -> Value {
    if r.temporal.is_undef() {
        let old = std::mem::replace(&mut vm.realm, r);
        let t = vm.object();
        r.temporal = Value::obj(t);
        setup(vm, t);
        vm.realm = old;
    }
    r.temporal
}
/// The global object is asked for a value that is not there yet, and `Temporal` is the only such.
pub fn for_global(vm: &mut Vm, mut global: Gc<Obj>) -> Value {
    let r = vm.realms.iter().copied().find(|r| r.global == global).unwrap_or(vm.realm);
    let t = of_realm(vm, r);
    let k = vm.core.intern_str("Temporal");
    if let Some((i, _)) = global.shape.find(k) {
        global.set_slot(i, t);
    }
    t
}
pub fn from_date(vm: &mut Vm, t: f64) -> Res {
    new_instant(vm, (!t.is_nan()).then(|| t as i128 * 1_000_000))
}

fn class(vm: &mut Vm, holder: Gc<Obj>, p: P, name: &str, len: u32, f: NativeFn) -> (Gc<Obj>, Gc<Obj>) {
    let proto = vm.proto_object(p, P::Object);
    vm.tag(proto, &format!("Temporal.{name}"));
    vm.method_on(proto, "valueOf", 0, |vm, _, _| vm.type_err("Objects of Temporal have no value: use compare() or equals()"));
    (vm.constructor_on(holder, p, name, len, f), proto)
}

fn setup(vm: &mut Vm, t: Gc<Obj>) {
    vm.tag(t, "Temporal");
    setup_instant(vm, t);
    setup_zoned(vm, t);
    setup_date_time(vm, t);
    setup_date(vm, t);
    setup_time(vm, t);
    setup_year_month(vm, t);
    setup_month_day(vm, t);
    setup_duration(vm, t);

    let now = vm.object();
    vm.tag(now, "Temporal.Now");
    vm.put_name(t, "Now", Value::obj(now), HIDDEN);
    fn moment() -> i128 {
        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        since.map_or_else(|e| -(e.duration().as_nanos() as i128), |d| d.as_nanos() as i128)
    }
    fn here(vm: &mut Vm, v: Value) -> Res<Zone> {
        if v.is_undef() { Ok(Zone::local()) } else { to_zone(vm, v) }
    }
    fn local(vm: &mut Vm, args: Args) -> Res<DateTime> {
        Ok(here(vm, args.get(0))?.local_time(moment()))
    }
    vm.methods_on(
        now,
        &[
            ("instant", 0, |vm, _, _| new_instant(vm, Some(moment()))),
            ("timeZoneId", 0, |vm, _, _| Ok(vm.str(&Zone::local().id()))),
            ("zonedDateTimeISO", 0, |vm, _, args| {
                let z = here(vm, args.get(0))?;
                new_zoned(vm, Some(moment()), &z, Calendar::Iso)
            }),
            ("plainDateTimeISO", 0, |vm, _, args| {
                let t = local(vm, args)?;
                new_date_time(vm, t, Calendar::Iso)
            }),
            ("plainDateISO", 0, |vm, _, args| {
                let t = local(vm, args)?;
                new_date(vm, Some(t.date), Calendar::Iso)
            }),
            ("plainTimeISO", 0, |vm, _, args| {
                let t = local(vm, args)?;
                make(vm, Temporal::Time(t.time))
            }),
        ],
    );
}

// Instant.

fn instant_text(at: i128, z: Option<&Zone>, p: Precision) -> String {
    let off = z.map_or(0, |z| z.offset(at));
    format!("{}{}", date_time_text(DateTime::of_utc(at + off), p), if z.is_some() { short_offset(off) } else { "Z".into() })
}
/// To the minute.
fn short_offset(ns: i128) -> String {
    offset_text(round(ns, Unit::Minute.len(), Round::HalfExpand))
}
fn date_time_text(t: DateTime, p: Precision) -> String {
    format!("{}T{}", date_text(t.date), time_text(t.time, p))
}
fn instant_add(vm: &mut Vm, this: Value, args: Args, back: bool) -> Res {
    let at = instant(vm, this)?;
    let l = to_duration(vm, args.get(0))?;
    if l.largest().is_date() {
        return vm.range_err("An instant takes no days or longer units");
    }
    let t = l.time(Unit::Hour);
    new_instant(vm, Some(if back { at - t } else { at + t }))
}
fn instant_diff(vm: &mut Vm, this: Value, args: Args, back: bool) -> Res {
    let at = instant(vm, this)?;
    let to = to_instant(vm, args.get(0))?;
    let r = settings(vm, args.get(1), back, TIMES, Unit::Nano, Unit::Second, &[])?;
    let time = round(to - at, r.smallest.len() * r.step, r.mode);
    between_result(vm, Some(Inner { time, ..Inner::default() }), r.largest, back)
}

fn setup_instant(vm: &mut Vm, t: Gc<Obj>) {
    let (c, p) = class(vm, t, P::Instant, "Instant", 1, |vm, _, args| {
        vm.need_new("Temporal.Instant")?;
        let nt = vm.new_target;
        let at = epoch(vm, args.get(0))?;
        make_for(vm, Temporal::Instant(at), nt)
    });
    vm.methods_on(
        c,
        &[
            ("from", 1, |vm, _, args| {
                let at = to_instant(vm, args.get(0))?;
                new_instant(vm, Some(at))
            }),
            ("fromEpochMilliseconds", 1, |vm, _, args| {
                let n = vm.to_num(args.get(0))?;
                new_instant(vm, (n.trunc() == n && n.abs() <= 8.64e15).then(|| n as i128 * 1_000_000))
            }),
            ("fromEpochNanoseconds", 1, |vm, _, args| {
                let at = epoch(vm, args.get(0))?;
                new_instant(vm, Some(at))
            }),
            ("compare", 2, |vm, _, args| {
                let a = to_instant(vm, args.get(0))?;
                order(a, to_instant(vm, args.get(1))?)
            }),
        ],
    );
    vm.getters_on(
        p,
        &[
            ("epochMilliseconds", |vm, this, _| instant(vm, this).map(ms)),
            ("epochNanoseconds", |vm, this, _| {
                let at = instant(vm, this)?;
                Ok(big(vm, at))
            }),
        ],
    );
    vm.methods_on(
        p,
        &[
            ("add", 1, |vm, this, args| instant_add(vm, this, args, false)),
            ("subtract", 1, |vm, this, args| instant_add(vm, this, args, true)),
            ("until", 1, |vm, this, args| instant_diff(vm, this, args, false)),
            ("since", 1, |vm, this, args| instant_diff(vm, this, args, true)),
            ("round", 1, |vm, this, args| {
                let at = instant(vm, this)?;
                let r = round_to(vm, args.get(0), Unit::Hour)?;
                check_step(vm, r.step, DAY / r.smallest.len(), true)?;
                new_instant(vm, Some(round_moment(at, r.smallest.len() * r.step, r.mode)))
            }),
            ("equals", 1, |vm, this, args| {
                let at = instant(vm, this)?;
                Ok(Value::bool(at == to_instant(vm, args.get(0))?))
            }),
            ("toString", 0, |vm, this, args| {
                let at = instant(vm, this)?;
                let o = options(vm, args.get(0))?;
                let (digits, mode, unit) = (digits(vm, o)?, rounding_mode(vm, o, Round::Trunc)?, unit(vm, o, "smallestUnit")?);
                let z = get(vm, o, "timeZone")?;
                let (p, step) = precision(vm, unit, digits)?;
                let z = if z.is_undef() { None } else { Some(to_zone(vm, z)?) };
                let at = need(vm, Some(round_moment(at, step, mode)).filter(|n| n.abs() <= LAST), RANGE)?;
                Ok(vm.str(&instant_text(at, z.as_ref(), p)))
            }),
            ("toLocaleString", 0, |vm, this, _| {
                let at = instant(vm, this)?;
                Ok(vm.str(&instant_text(at, None, Precision::Auto)))
            }),
            ("toJSON", 0, |vm, this, _| {
                let at = instant(vm, this)?;
                Ok(vm.str(&instant_text(at, None, Precision::Auto)))
            }),
            ("toZonedDateTimeISO", 1, |vm, this, args| {
                let at = instant(vm, this)?;
                let z = to_zone(vm, args.get(0))?;
                new_zoned(vm, Some(at), &z, Calendar::Iso)
            }),
        ],
    );
}

// ZonedDateTime.

/// What of a time in a zone to write besides the time.
struct Shown {
    calendar: Show,
    zone: Show,
    offset: bool,
}
fn zoned_text(at: i128, z: &Zone, c: Calendar, p: Precision, s: Shown) -> String {
    let mut out = date_time_text(z.local_time(at), p);
    if s.offset {
        out += &short_offset(z.offset(at));
    }
    match s.zone {
        Show::Never => {}
        Show::Critical => out += &format!("[!{}]", z.id()),
        _ => out += &format!("[{}]", z.id()),
    }
    out + &calendar_note(c, s.calendar)
}
fn zoned_plain_text(vm: &mut Vm, this: Value, _: Args) -> Res {
    let (at, z, c) = zoned(vm, this)?;
    Ok(vm.str(&zoned_text(at, z, c, Precision::Auto, Shown { calendar: Show::Auto, zone: Show::Auto, offset: true })))
}
fn zoned_add(vm: &mut Vm, this: Value, args: Args, back: bool) -> Res {
    let (at, z, c) = zoned(vm, this)?;
    let (l, reject) = added(vm, args, back)?;
    new_zoned(vm, add_zoned(at, z, l.inner(), reject), z, c)
}
fn zoned_diff(vm: &mut Vm, this: Value, args: Args, back: bool) -> Res {
    let (at, z, c) = zoned(vm, this)?;
    let (to, other, oc) = to_zoned(vm, args.get(0), UNDEFINED)?;
    same_calendar(vm, c, oc)?;
    let r = settings(vm, args.get(1), back, ALL_UNITS, Unit::Nano, Unit::Hour, &[])?;
    if r.largest.is_date() && !z.same(&other) {
        return vm.range_err("The time zones are not the same");
    }
    if at == to {
        return new_length(vm, Some(Length::ZERO), false);
    }
    between_result(vm, Ends::Zoned(at, to, z).rounded(r), r.largest.max(Unit::Hour), back)
}

fn setup_zoned(vm: &mut Vm, t: Gc<Obj>) {
    let (c, p) = class(vm, t, P::ZonedDateTime, "ZonedDateTime", 2, |vm, _, args| {
        vm.need_new("Temporal.ZonedDateTime")?;
        let nt = vm.new_target;
        let at = epoch(vm, args.get(0))?;
        let z = args.get(1);
        if !z.is_str() {
            return vm.type_err("The time zone is not a string");
        }
        let z = zone_named(vm, &z.as_str().to_string())?;
        let c = calendar_named(vm, args.get(2))?;
        make_for(vm, Temporal::Zoned(at, z, c), nt)
    });
    vm.methods_on(
        c,
        &[
            ("from", 1, |vm, _, args| {
                let (at, z, c) = to_zoned(vm, args.get(0), args.get(1))?;
                new_zoned(vm, Some(at), &z, c)
            }),
            ("compare", 2, |vm, _, args| {
                let a = to_zoned(vm, args.get(0), UNDEFINED)?.0;
                order(a, to_zoned(vm, args.get(1), UNDEFINED)?.0)
            }),
        ],
    );
    whole_date!(vm, p, zoned_date);
    whole_time!(vm, p, zoned_time);
    vm.getters_on(
        p,
        &[
            ("timeZoneId", |vm, this, _| {
                let z = zoned(vm, this)?.1;
                Ok(vm.str(&z.id()))
            }),
            ("epochMilliseconds", |vm, this, _| zoned(vm, this).map(|z| ms(z.0))),
            ("epochNanoseconds", |vm, this, _| {
                let at = zoned(vm, this)?.0;
                Ok(big(vm, at))
            }),
            ("offsetNanoseconds", |vm, this, _| zoned(vm, this).map(|(at, z, _)| number(z.offset(at) as i64))),
            ("offset", |vm, this, _| {
                let (at, z, _) = zoned(vm, this)?;
                Ok(vm.str(&offset_text(z.offset(at))))
            }),
            ("hoursInDay", |vm, this, _| {
                let (at, z, _) = zoned(vm, this)?;
                let d = z.local_time(at).date;
                let ends = start_of_day(z, d).zip(start_of_day(z, d.plus(1)));
                let (a, b) = need(vm, ends, RANGE)?;
                Ok(Value::num(ratio(b - a, Unit::Hour.len())))
            }),
        ],
    );
    vm.methods_on(
        p,
        &[
            ("with", 1, |vm, this, args| {
                let (at, z, c) = zoned(vm, this)?;
                let o = partial(vm, args.get(0))?;
                let (t, off) = (z.local_time(at), z.offset(at));
                let f = Fields::read(vm, o, c, DATE | CLOCK | OFFSET, true)?;
                let f = Fields { offset: Some(off), ..Fields::of(t.date, c) }.with_time(t.time).merged(f);
                let o = options(vm, args.get(1))?;
                let (choice, offsets, reject) = (disambiguation(vm, o)?, offset_option(vm, o, Offsets::Prefer)?, overflow(vm, o)?);
                let t = f.date_time(vm, c, reject)?;
                let at = moment_of(t.date, Some(t.time), Given::Offset(f.offset.unwrap()), z, choice, offsets, false);
                new_zoned(vm, at, z, c)
            }),
            ("withPlainTime", 0, |vm, this, args| {
                let (at, z, c) = zoned(vm, this)?;
                let d = z.local_time(at).date;
                let v = args.get(0);
                let at = if v.is_undef() { start_of_day(z, d) } else { moment(z, d.at(to_time(vm, v, UNDEFINED)?), Choice::Compatible) };
                new_zoned(vm, at, z, c)
            }),
            ("withTimeZone", 1, |vm, this, args| {
                let (at, _, c) = zoned(vm, this)?;
                let z = to_zone(vm, args.get(0))?;
                new_zoned(vm, Some(at), &z, c)
            }),
            ("withCalendar", 1, |vm, this, args| {
                let (at, z, _) = zoned(vm, this)?;
                let c = to_calendar(vm, args.get(0))?;
                new_zoned(vm, Some(at), z, c)
            }),
            ("add", 1, |vm, this, args| zoned_add(vm, this, args, false)),
            ("subtract", 1, |vm, this, args| zoned_add(vm, this, args, true)),
            ("until", 1, |vm, this, args| zoned_diff(vm, this, args, false)),
            ("since", 1, |vm, this, args| zoned_diff(vm, this, args, true)),
            ("round", 1, |vm, this, args| {
                let (at, z, c) = zoned(vm, this)?;
                let r = round_to(vm, args.get(0), Unit::Day)?;
                check_step(vm, r.step, r.smallest.most().unwrap_or(1), r.smallest == Unit::Day)?;
                let t = z.local_time(at);
                // A day can have a second piece, when the clocks are put back past midnight: that is its very end.
                let at = if r.smallest == Unit::Day {
                    start_of_day(z, t.date).zip(start_of_day(z, t.date.plus(1))).map(|(a, b)| a + round_moment((at - a).min(b - a - 1), b - a, r.mode))
                } else {
                    let to = t.rounded(r.smallest.len() * r.step, r.mode);
                    moment_of(to.date, Some(to.time), Given::Offset(z.offset(at)), z, Choice::Compatible, Offsets::Prefer, false)
                };
                new_zoned(vm, at, z, c)
            }),
            ("equals", 1, |vm, this, args| {
                let (at, z, c) = zoned(vm, this)?;
                let (to, other, oc) = to_zoned(vm, args.get(0), UNDEFINED)?;
                Ok(Value::bool(at == to && z.same(&other) && c == oc))
            }),
            ("toString", 0, |vm, this, args| {
                let (at, z, c) = zoned(vm, this)?;
                let o = options(vm, args.get(0))?;
                let (calendar, digits) = (show_calendar(vm, o)?, digits(vm, o)?);
                let offset = choose(vm, o, "offset", &[(true, "auto"), (false, "never")])?.unwrap_or(true);
                let (mode, unit) = (rounding_mode(vm, o, Round::Trunc)?, unit(vm, o, "smallestUnit")?);
                let zone = choose(vm, o, "timeZoneName", &[(Show::Auto, "auto"), (Show::Never, "never"), (Show::Critical, "critical")])?.unwrap_or(Show::Auto);
                let (p, step) = precision(vm, unit, digits)?;
                let at = need(vm, Some(round_moment(at, step, mode)).filter(|n| n.abs() <= LAST), RANGE)?;
                Ok(vm.str(&zoned_text(at, z, c, p, Shown { calendar, zone, offset })))
            }),
            ("toLocaleString", 0, zoned_plain_text),
            ("toJSON", 0, zoned_plain_text),
            ("startOfDay", 0, |vm, this, _| {
                let (at, z, c) = zoned(vm, this)?;
                new_zoned(vm, start_of_day(z, z.local_time(at).date), z, c)
            }),
            ("getTimeZoneTransition", 1, |vm, this, args| {
                let (at, z, c) = zoned(vm, this)?;
                let o = string_or_options(vm, args.get(0), "direction")?;
                let next = choose(vm, o, "direction", &[(true, "next"), (false, "previous")])?;
                let next = need(vm, next, "The direction is missing")?;
                match if next { z.next(at) } else { z.last(at) } {
                    Some(at) => new_zoned(vm, Some(at), z, c),
                    None => Ok(NULL),
                }
            }),
            ("toInstant", 0, |vm, this, _| {
                let at = zoned(vm, this)?.0;
                new_instant(vm, Some(at))
            }),
            ("toPlainDate", 0, |vm, this, _| {
                let (d, c) = zoned_date(vm, this)?;
                new_date(vm, Some(d), c)
            }),
            ("toPlainTime", 0, |vm, this, _| {
                let t = zoned_time(vm, this)?;
                make(vm, Temporal::Time(t))
            }),
            ("toPlainDateTime", 0, |vm, this, _| {
                let (t, c) = zoned_local(vm, this)?;
                new_date_time(vm, t, c)
            }),
        ],
    );
}

// PlainDateTime.

fn date_time_add(vm: &mut Vm, this: Value, args: Args, back: bool) -> Res {
    let (t, c) = date_time(vm, this)?;
    let (l, reject) = added(vm, args, back)?;
    let i = l.inner();
    let time = t.time + i.time;
    let days = Span { d: i.date.d + time.div_euclid(DAY) as i64, ..i.date };
    let d = need(vm, days.checked().and_then(|s| add(t.date, s, reject)), RANGE)?;
    new_date_time(vm, d.at(time.rem_euclid(DAY)), c)
}
fn date_time_diff(vm: &mut Vm, this: Value, args: Args, back: bool) -> Res {
    let (t, c) = date_time(vm, this)?;
    let (to, oc) = to_date_time(vm, args.get(0), UNDEFINED)?;
    same_calendar(vm, c, oc)?;
    let r = settings(vm, args.get(1), back, ALL_UNITS, Unit::Nano, Unit::Day, &[])?;
    between_result(vm, Ends::Plain(t, to).rounded(r), r.largest, back)
}
fn date_time_plain_text(vm: &mut Vm, this: Value, _: Args) -> Res {
    let (t, c) = date_time(vm, this)?;
    Ok(vm.str(&(date_time_text(t, Precision::Auto) + &calendar_note(c, Show::Auto))))
}

fn setup_date_time(vm: &mut Vm, t: Gc<Obj>) {
    let (c, p) = class(vm, t, P::PlainDateTime, "PlainDateTime", 3, |vm, _, args| {
        vm.need_new("Temporal.PlainDateTime")?;
        let nt = vm.new_target;
        let d = [int(vm, args.get(0))?, int(vm, args.get(1))?, int(vm, args.get(2))?];
        let t = clock_args(vm, args, 3)?;
        let c = calendar_named(vm, args.get(9))?;
        let t = Date::checked(d[0], d[1], d[2]).zip(time_of(t, true)).map(|(d, t)| d.at(t));
        let t = need(vm, t.filter(|t| t.in_range()), "There is no such date and time")?;
        make_for(vm, Temporal::DateTime(t, c), nt)
    });
    vm.methods_on(
        c,
        &[
            ("from", 1, |vm, _, args| {
                let (t, c) = to_date_time(vm, args.get(0), args.get(1))?;
                new_date_time(vm, t, c)
            }),
            ("compare", 2, |vm, _, args| {
                let a = to_date_time(vm, args.get(0), UNDEFINED)?.0;
                order(a, to_date_time(vm, args.get(1), UNDEFINED)?.0)
            }),
        ],
    );
    whole_date!(vm, p, date_time_date);
    whole_time!(vm, p, date_time_time);
    vm.methods_on(
        p,
        &[
            ("with", 1, |vm, this, args| {
                let (t, c) = date_time(vm, this)?;
                let o = partial(vm, args.get(0))?;
                let f = Fields::read(vm, o, c, DATE | CLOCK, true)?;
                let f = Fields::of(t.date, c).with_time(t.time).merged(f);
                let o = options(vm, args.get(1))?;
                let reject = overflow(vm, o)?;
                let t = f.date_time(vm, c, reject)?;
                new_date_time(vm, t, c)
            }),
            ("withPlainTime", 0, |vm, this, args| {
                let (t, c) = date_time(vm, this)?;
                let time = time_or_midnight(vm, args.get(0))?;
                new_date_time(vm, t.date.at(time), c)
            }),
            ("withCalendar", 1, |vm, this, args| {
                let (t, _) = date_time(vm, this)?;
                let c = to_calendar(vm, args.get(0))?;
                new_date_time(vm, t, c)
            }),
            ("add", 1, |vm, this, args| date_time_add(vm, this, args, false)),
            ("subtract", 1, |vm, this, args| date_time_add(vm, this, args, true)),
            ("until", 1, |vm, this, args| date_time_diff(vm, this, args, false)),
            ("since", 1, |vm, this, args| date_time_diff(vm, this, args, true)),
            ("round", 1, |vm, this, args| {
                let (t, c) = date_time(vm, this)?;
                let r = round_to(vm, args.get(0), Unit::Day)?;
                check_step(vm, r.step, r.smallest.most().unwrap_or(1), r.smallest == Unit::Day)?;
                new_date_time(vm, t.rounded(r.smallest.len() * r.step, r.mode), c)
            }),
            ("equals", 1, |vm, this, args| {
                let a = date_time(vm, this)?;
                Ok(Value::bool(a == to_date_time(vm, args.get(0), UNDEFINED)?))
            }),
            ("toString", 0, |vm, this, args| {
                let (t, c) = date_time(vm, this)?;
                let o = options(vm, args.get(0))?;
                let (calendar, digits, mode, unit) = (show_calendar(vm, o)?, digits(vm, o)?, rounding_mode(vm, o, Round::Trunc)?, unit(vm, o, "smallestUnit")?);
                let (p, step) = precision(vm, unit, digits)?;
                let t = need(vm, Some(t.rounded(step, mode)).filter(|t| t.in_range()), RANGE)?;
                Ok(vm.str(&(date_time_text(t, p) + &calendar_note(c, calendar))))
            }),
            ("toLocaleString", 0, date_time_plain_text),
            ("toJSON", 0, date_time_plain_text),
            ("toZonedDateTime", 1, |vm, this, args| {
                let (t, c) = date_time(vm, this)?;
                let z = to_zone(vm, args.get(0))?;
                let o = options(vm, args.get(1))?;
                let choice = disambiguation(vm, o)?;
                new_zoned(vm, moment(&z, t, choice), &z, c)
            }),
            ("toPlainDate", 0, |vm, this, _| {
                let (d, c) = date_time_date(vm, this)?;
                new_date(vm, Some(d), c)
            }),
            ("toPlainTime", 0, |vm, this, _| {
                let t = date_time_time(vm, this)?;
                make(vm, Temporal::Time(t))
            }),
        ],
    );
}

// PlainDate.

fn date_add(vm: &mut Vm, this: Value, args: Args, back: bool) -> Res {
    let (d, c) = date(vm, this)?;
    let (l, reject) = added(vm, args, back)?;
    let s = Span { d: (l.time(Unit::Day) / DAY) as i64, ..l.inner().date };
    new_date(vm, add(d, s, reject), c)
}
fn date_diff(vm: &mut Vm, this: Value, args: Args, back: bool) -> Res {
    let (d, c) = date(vm, this)?;
    let (to, oc) = to_date(vm, args.get(0), UNDEFINED)?;
    same_calendar(vm, c, oc)?;
    let r = settings(vm, args.get(1), back, DATES, Unit::Day, Unit::Day, &[])?;
    let s = until(d, to, r.largest);
    dates_result(vm, d, to, s, r, Unit::Day, back)
}
/// What lies between two dates, rounded if that changes anything.
fn dates_result(vm: &mut Vm, one: Date, two: Date, s: Span, r: Rounding, finest: Unit, back: bool) -> Res {
    let s = if one == two || r.smallest == finest && r.step == 1 { Some(s) } else { round_dates(one, two, s, r) };
    between_result(vm, s.map(|date| Inner { date, time: 0 }), Unit::Day, back)
}
fn date_plain_text(vm: &mut Vm, this: Value, _: Args) -> Res {
    let (d, c) = date(vm, this)?;
    Ok(vm.str(&(date_text(d) + &calendar_note(c, Show::Auto))))
}

fn setup_date(vm: &mut Vm, t: Gc<Obj>) {
    let (c, p) = class(vm, t, P::PlainDate, "PlainDate", 3, |vm, _, args| {
        vm.need_new("Temporal.PlainDate")?;
        let nt = vm.new_target;
        let d = [int(vm, args.get(0))?, int(vm, args.get(1))?, int(vm, args.get(2))?];
        let c = calendar_named(vm, args.get(3))?;
        let d = need(vm, Date::checked(d[0], d[1], d[2]).filter(|d| d.in_range()), NO_DATE)?;
        make_for(vm, Temporal::Date(d, c), nt)
    });
    vm.methods_on(
        c,
        &[
            ("from", 1, |vm, _, args| {
                let (d, c) = to_date(vm, args.get(0), args.get(1))?;
                new_date(vm, Some(d), c)
            }),
            ("compare", 2, |vm, _, args| {
                let a = to_date(vm, args.get(0), UNDEFINED)?.0;
                order(a, to_date(vm, args.get(1), UNDEFINED)?.0)
            }),
        ],
    );
    whole_date!(vm, p, date);
    vm.methods_on(
        p,
        &[
            ("with", 1, |vm, this, args| {
                let (d, c) = date(vm, this)?;
                let o = partial(vm, args.get(0))?;
                let f = Fields::read(vm, o, c, DATE, true)?;
                let f = Fields::of(d, c).merged(f);
                let o = options(vm, args.get(1))?;
                let reject = overflow(vm, o)?;
                let d = f.date(vm, c, Kind::Date, reject)?;
                new_date(vm, Some(d), c)
            }),
            ("withCalendar", 1, |vm, this, args| {
                let (d, _) = date(vm, this)?;
                let c = to_calendar(vm, args.get(0))?;
                new_date(vm, Some(d), c)
            }),
            ("add", 1, |vm, this, args| date_add(vm, this, args, false)),
            ("subtract", 1, |vm, this, args| date_add(vm, this, args, true)),
            ("until", 1, |vm, this, args| date_diff(vm, this, args, false)),
            ("since", 1, |vm, this, args| date_diff(vm, this, args, true)),
            ("equals", 1, |vm, this, args| {
                let a = date(vm, this)?;
                Ok(Value::bool(a == to_date(vm, args.get(0), UNDEFINED)?))
            }),
            ("toString", 0, |vm, this, args| {
                let (d, c) = date(vm, this)?;
                let o = options(vm, args.get(0))?;
                let show = show_calendar(vm, o)?;
                Ok(vm.str(&(date_text(d) + &calendar_note(c, show))))
            }),
            ("toLocaleString", 0, date_plain_text),
            ("toJSON", 0, date_plain_text),
            ("toPlainYearMonth", 0, |vm, this, _| {
                let (d, c) = date(vm, this)?;
                new_month(vm, Date { d: 1, ..d }, c)
            }),
            ("toPlainMonthDay", 0, |vm, this, _| {
                let (d, c) = date(vm, this)?;
                make(vm, Temporal::MonthDay(Date { y: 1972, ..d }, c))
            }),
            ("toPlainDateTime", 0, |vm, this, args| {
                let (d, c) = date(vm, this)?;
                let t = time_or_midnight(vm, args.get(0))?;
                new_date_time(vm, d.at(t), c)
            }),
            ("toZonedDateTime", 1, |vm, this, args| {
                let (d, c) = date(vm, this)?;
                let item = args.get(0);
                let (mut z, mut t) = (UNDEFINED, UNDEFINED);
                if let Some(o) = item.to_obj() {
                    z = vm.get_name(o, "timeZone")?;
                    if !z.is_undef() {
                        t = vm.get_name(o, "plainTime")?;
                    }
                }
                let z = to_zone(vm, if z.is_undef() { item } else { z })?;
                let at = if t.is_undef() {
                    start_of_day(&z, d)
                } else {
                    let t = d.at(to_time(vm, t, UNDEFINED)?);
                    Some(t).filter(|t| t.in_range()).and_then(|t| moment(&z, t, Choice::Compatible))
                };
                new_zoned(vm, at, &z, c)
            }),
        ],
    );
}

// PlainTime.

fn time_add(vm: &mut Vm, this: Value, args: Args, back: bool) -> Res {
    let t = time(vm, this)?;
    let l = to_duration(vm, args.get(0))?.time(Unit::Hour);
    make(vm, Temporal::Time((if back { t - l } else { t + l }).rem_euclid(DAY)))
}
fn time_diff(vm: &mut Vm, this: Value, args: Args, back: bool) -> Res {
    let t = time(vm, this)?;
    let to = to_time(vm, args.get(0), UNDEFINED)?;
    let r = settings(vm, args.get(1), back, TIMES, Unit::Nano, Unit::Hour, &[])?;
    let time = round(to - t, r.smallest.len() * r.step, r.mode);
    between_result(vm, Some(Inner { time, ..Inner::default() }), r.largest, back)
}
fn time_plain_text(vm: &mut Vm, this: Value, _: Args) -> Res {
    let t = time(vm, this)?;
    Ok(vm.str(&time_text(t, Precision::Auto)))
}

fn setup_time(vm: &mut Vm, t: Gc<Obj>) {
    let (c, p) = class(vm, t, P::PlainTime, "PlainTime", 0, |vm, _, args| {
        vm.need_new("Temporal.PlainTime")?;
        let nt = vm.new_target;
        let t = time_of(clock_args(vm, args, 0)?, true);
        let t = need(vm, t, "There is no such time")?;
        make_for(vm, Temporal::Time(t), nt)
    });
    vm.methods_on(
        c,
        &[
            ("from", 1, |vm, _, args| {
                let t = to_time(vm, args.get(0), args.get(1))?;
                make(vm, Temporal::Time(t))
            }),
            ("compare", 2, |vm, _, args| {
                let a = to_time(vm, args.get(0), UNDEFINED)?;
                order(a, to_time(vm, args.get(1), UNDEFINED)?)
            }),
        ],
    );
    whole_time!(vm, p, time);
    vm.methods_on(
        p,
        &[
            ("with", 1, |vm, this, args| {
                let t = time(vm, this)?;
                let o = partial(vm, args.get(0))?;
                let f = Fields::read(vm, o, Calendar::Iso, CLOCK, true)?;
                let f = Fields::default().with_time(t).merged(f);
                let o = options(vm, args.get(1))?;
                let reject = overflow(vm, o)?;
                let t = f.time(vm, reject)?;
                make(vm, Temporal::Time(t))
            }),
            ("add", 1, |vm, this, args| time_add(vm, this, args, false)),
            ("subtract", 1, |vm, this, args| time_add(vm, this, args, true)),
            ("until", 1, |vm, this, args| time_diff(vm, this, args, false)),
            ("since", 1, |vm, this, args| time_diff(vm, this, args, true)),
            ("round", 1, |vm, this, args| {
                let t = time(vm, this)?;
                let r = round_to(vm, args.get(0), Unit::Hour)?;
                check_step(vm, r.step, r.smallest.most().unwrap(), false)?;
                make(vm, Temporal::Time(round(t, r.smallest.len() * r.step, r.mode) % DAY))
            }),
            ("equals", 1, |vm, this, args| {
                let t = time(vm, this)?;
                Ok(Value::bool(t == to_time(vm, args.get(0), UNDEFINED)?))
            }),
            ("toString", 0, |vm, this, args| {
                let t = time(vm, this)?;
                let o = options(vm, args.get(0))?;
                let (digits, mode, unit) = (digits(vm, o)?, rounding_mode(vm, o, Round::Trunc)?, unit(vm, o, "smallestUnit")?);
                let (p, step) = precision(vm, unit, digits)?;
                Ok(vm.str(&time_text(round(t, step, mode) % DAY, p)))
            }),
            ("toLocaleString", 0, time_plain_text),
            ("toJSON", 0, time_plain_text),
        ],
    );
}

// PlainYearMonth.

fn month_add(vm: &mut Vm, this: Value, args: Args, back: bool) -> Res {
    let (d, c) = year_month(vm, this)?;
    let (l, reject) = added(vm, args, back)?;
    let i = l.inner();
    if i.date.w != 0 || i.date.d != 0 || i.time != 0 {
        return vm.range_err("A month takes no weeks or shorter units");
    }
    let to = Some(Date { d: 1, ..d }).filter(|d| d.in_range()).and_then(|d| add(d, i.date, reject));
    let to = need(vm, to, RANGE)?;
    new_month(vm, to, c)
}
fn month_diff(vm: &mut Vm, this: Value, args: Args, back: bool) -> Res {
    let (d, c) = year_month(vm, this)?;
    let (to, oc) = to_year_month(vm, args.get(0), UNDEFINED)?;
    same_calendar(vm, c, oc)?;
    let r = settings(vm, args.get(1), back, DATES, Unit::Month, Unit::Year, &[Unit::Week, Unit::Day])?;
    if d == to {
        return new_length(vm, Some(Length::ZERO), false);
    }
    let (d, to) = (Date { d: 1, ..d }, Date { d: 1, ..to });
    if !d.in_range() || !to.in_range() {
        return vm.range_err("The month has days that are out of range");
    }
    let s = until(d, to, r.largest);
    dates_result(vm, d, to, s, r, Unit::Month, back)
}
/// The ISO year or day goes along where another calendar could not do without it.
fn month_text(d: Date, c: Calendar, show: Show, of_year: bool) -> String {
    let all = date_text(d);
    let whole = c != Calendar::Iso || matches!(show, Show::Always | Show::Critical);
    let n = all.len();
    let text = match of_year {
        _ if whole => &all[..],
        true => &all[..n - 3],
        false => &all[n - 5..],
    };
    format!("{text}{}", calendar_note(c, show))
}
fn year_month_plain_text(vm: &mut Vm, this: Value, _: Args) -> Res {
    let (d, c) = year_month(vm, this)?;
    Ok(vm.str(&month_text(d, c, Show::Auto, true)))
}

fn setup_year_month(vm: &mut Vm, t: Gc<Obj>) {
    let (c, p) = class(vm, t, P::PlainYearMonth, "PlainYearMonth", 2, |vm, _, args| {
        vm.need_new("Temporal.PlainYearMonth")?;
        let nt = vm.new_target;
        let (y, m) = (int(vm, args.get(0))?, int(vm, args.get(1))?);
        let c = calendar_named(vm, args.get(2))?;
        let d = if args.get(3).is_undef() { 1.0 } else { int(vm, args.get(3))? };
        let d = need(vm, Date::checked(y, m, d).filter(|d| d.month_in_range()), "There is no such month")?;
        make_for(vm, Temporal::YearMonth(d, c), nt)
    });
    vm.methods_on(
        c,
        &[
            ("from", 1, |vm, _, args| {
                let (d, c) = to_year_month(vm, args.get(0), args.get(1))?;
                new_month(vm, d, c)
            }),
            ("compare", 2, |vm, _, args| {
                let a = to_year_month(vm, args.get(0), UNDEFINED)?.0;
                order(a, to_year_month(vm, args.get(1), UNDEFINED)?.0)
            }),
        ],
    );
    parts!(vm, p, year_month, "calendarId" "era" "eraYear" "year" "month" "monthCode" "daysInMonth" "daysInYear" "monthsInYear" "inLeapYear");
    vm.methods_on(
        p,
        &[
            ("with", 1, |vm, this, args| {
                let (d, c) = year_month(vm, this)?;
                let o = partial(vm, args.get(0))?;
                let f = Fields::read(vm, o, c, YEAR | MONTH, true)?;
                let f = Fields { day: None, ..Fields::of(d, c) }.merged(f);
                let o = options(vm, args.get(1))?;
                let reject = overflow(vm, o)?;
                let d = f.date(vm, c, Kind::YearMonth, reject)?;
                new_month(vm, d, c)
            }),
            ("add", 1, |vm, this, args| month_add(vm, this, args, false)),
            ("subtract", 1, |vm, this, args| month_add(vm, this, args, true)),
            ("until", 1, |vm, this, args| month_diff(vm, this, args, false)),
            ("since", 1, |vm, this, args| month_diff(vm, this, args, true)),
            ("equals", 1, |vm, this, args| {
                let a = year_month(vm, this)?;
                Ok(Value::bool(a == to_year_month(vm, args.get(0), UNDEFINED)?))
            }),
            ("toString", 0, |vm, this, args| {
                let (d, c) = year_month(vm, this)?;
                let o = options(vm, args.get(0))?;
                let show = show_calendar(vm, o)?;
                Ok(vm.str(&month_text(d, c, show, true)))
            }),
            ("toLocaleString", 0, year_month_plain_text),
            ("toJSON", 0, year_month_plain_text),
            ("toPlainDate", 1, |vm, this, args| {
                let (d, c) = year_month(vm, this)?;
                let Some(o) = args.get(0).to_obj() else { return vm.type_err("The day is missing") };
                let f = Fields::read(vm, o, c, DAY_OF_MONTH, false)?;
                let d = Fields { day: None, ..Fields::of(d, c) }.merged(f).date(vm, c, Kind::Date, false)?;
                new_date(vm, Some(d), c)
            }),
        ],
    );
}

// PlainMonthDay.

fn month_day_plain_text(vm: &mut Vm, this: Value, _: Args) -> Res {
    let (d, c) = month_day(vm, this)?;
    Ok(vm.str(&month_text(d, c, Show::Auto, false)))
}

fn setup_month_day(vm: &mut Vm, t: Gc<Obj>) {
    let (c, p) = class(vm, t, P::PlainMonthDay, "PlainMonthDay", 2, |vm, _, args| {
        vm.need_new("Temporal.PlainMonthDay")?;
        let nt = vm.new_target;
        let (m, d) = (int(vm, args.get(0))?, int(vm, args.get(1))?);
        let c = calendar_named(vm, args.get(2))?;
        let y = if args.get(3).is_undef() { 1972.0 } else { int(vm, args.get(3))? };
        let d = need(vm, Date::checked(y, m, d).filter(|d| d.in_range()), NO_DATE)?;
        make_for(vm, Temporal::MonthDay(d, c), nt)
    });
    vm.method_on(c, "from", 1, |vm, _, args| {
        let (d, c) = to_month_day(vm, args.get(0), args.get(1))?;
        make(vm, Temporal::MonthDay(d, c))
    });
    parts!(vm, p, month_day, "calendarId" "monthCode" "day");
    vm.methods_on(
        p,
        &[
            ("with", 1, |vm, this, args| {
                let (d, c) = month_day(vm, this)?;
                let o = partial(vm, args.get(0))?;
                let f = Fields::read(vm, o, c, DATE, true)?;
                let f = Fields { year: None, ..Fields::of(d, c) }.merged(f);
                let o = options(vm, args.get(1))?;
                let reject = overflow(vm, o)?;
                let d = f.date(vm, c, Kind::MonthDay, reject)?;
                make(vm, Temporal::MonthDay(d, c))
            }),
            ("equals", 1, |vm, this, args| {
                let a = month_day(vm, this)?;
                Ok(Value::bool(a == to_month_day(vm, args.get(0), UNDEFINED)?))
            }),
            ("toString", 0, |vm, this, args| {
                let (d, c) = month_day(vm, this)?;
                let o = options(vm, args.get(0))?;
                let show = show_calendar(vm, o)?;
                Ok(vm.str(&month_text(d, c, show, false)))
            }),
            ("toLocaleString", 0, month_day_plain_text),
            ("toJSON", 0, month_day_plain_text),
            ("toPlainDate", 1, |vm, this, args| {
                let (d, c) = month_day(vm, this)?;
                let Some(o) = args.get(0).to_obj() else { return vm.type_err("The year is missing") };
                let f = Fields::read(vm, o, c, YEAR, false)?;
                let d = Fields { year: None, ..Fields::of(d, c) }.merged(f).date(vm, c, Kind::Date, false)?;
                new_date(vm, Some(d), c)
            }),
        ],
    );
}

// Duration.

const NO_START: &str = "Years, months and weeks need a relativeTo to start from";

/// A moment in a zone, or a date, that a duration begins at.
enum Start {
    None,
    Zoned(i128, Zone),
    Date(Date),
}
impl Start {
    /// From there to the end of a duration. None if that is out of range.
    fn ends(&self, l: &Length) -> Option<Ends<'_>> {
        match self {
            Start::None => None,
            Start::Zoned(at, z) => Some(Ends::Zoned(*at, add_zoned(*at, z, l.inner(), false)?, z)),
            Start::Date(d) => {
                let i = l.inner_24();
                let days = Span { d: i.time.div_euclid(DAY) as i64, ..i.date };
                let to = add(*d, days, false)?;
                Some(Ends::Plain(d.at(0), to.at(i.time.rem_euclid(DAY))))
            }
        }
    }
}

fn duration_add(vm: &mut Vm, this: Value, args: Args, back: bool) -> Res {
    let a = duration(vm, this)?;
    let b = to_duration(vm, args.get(0))?;
    let largest = a.largest().min(b.largest());
    if largest.of_calendar() {
        return vm.range_err("Years, months and weeks cannot be added up");
    }
    let (a, b) = (a.time(Unit::Day), b.time(Unit::Day));
    let time = if back { a - b } else { a + b };
    between_result(vm, Some(Inner { time, ..Inner::default() }).filter(|i| i.time.abs() <= LONGEST), largest, false)
}
fn duration_plain_text(vm: &mut Vm, this: Value, _: Args) -> Res {
    let l = duration(vm, this)?;
    Ok(vm.str(&l.text(Precision::Auto)))
}

fn setup_duration(vm: &mut Vm, t: Gc<Obj>) {
    let (c, p) = class(vm, t, P::Duration, "Duration", 0, |vm, _, args| {
        vm.need_new("Temporal.Duration")?;
        let nt = vm.new_target;
        let mut n = [0.0; 10];
        for (i, n) in n.iter_mut().enumerate() {
            if !args.get(i).is_undef() {
                *n = whole(vm, args.get(i))?;
            }
        }
        let l = need(vm, Length(n).checked(), NO_DURATION)?;
        make_for(vm, Temporal::Duration(l), nt)
    });
    vm.methods_on(
        c,
        &[
            ("from", 1, |vm, _, args| {
                let l = to_duration(vm, args.get(0))?;
                new_length(vm, Some(l), false)
            }),
            ("compare", 2, |vm, _, args| {
                let a = to_duration(vm, args.get(0))?;
                let b = to_duration(vm, args.get(1))?;
                let o = options(vm, args.get(2))?;
                let start = relative_to(vm, o)?;
                if a == b {
                    return Ok(Value::int(0));
                }
                let largest = a.largest().min(b.largest());
                let length = |l: &Length| match &start {
                    Start::Zoned(at, z) if largest.is_date() => add_zoned(*at, z, l.inner(), false),
                    Start::Date(d) if largest.of_calendar() => {
                        let i = l.inner();
                        let days = (add(*d, i.date, false)?.days() - d.days()) as i128;
                        Some(days * DAY + i.time).filter(|t| t.abs() <= LONGEST)
                    }
                    _ if largest.of_calendar() => None,
                    _ => Some(l.time(Unit::Day)),
                };
                let (a, b) = (length(&a), length(&b));
                let or = if matches!(start, Start::None) { NO_START } else { RANGE };
                order(need(vm, a, or)?, need(vm, b, or)?)
            }),
        ],
    );
    macro_rules! units {
        ($($n:literal $i:literal),*) => {
            vm.getters_on(p, &[$(($n, |vm, this, _| duration(vm, this).map(|l| Value::num(l.0[$i])))),*])
        };
    }
    units!("years" 0, "months" 1, "weeks" 2, "days" 3, "hours" 4, "minutes" 5, "seconds" 6, "milliseconds" 7, "microseconds" 8, "nanoseconds" 9);
    vm.getters_on(
        p,
        &[
            ("sign", |vm, this, _| duration(vm, this).map(|l| number(l.sign()))),
            ("blank", |vm, this, _| duration(vm, this).map(|l| Value::bool(l.sign() == 0))),
        ],
    );
    vm.methods_on(
        p,
        &[
            ("with", 1, |vm, this, args| {
                let l = duration(vm, this)?;
                let Some(o) = args.get(0).to_obj() else { return vm.type_err("The parts are not an object") };
                let l = read_duration(vm, o, l)?;
                new_length(vm, Some(l), false)
            }),
            ("negated", 0, |vm, this, _| {
                let l = duration(vm, this)?;
                new_length(vm, Some(l), true)
            }),
            ("abs", 0, |vm, this, _| {
                let l = duration(vm, this)?;
                new_length(vm, Some(l), l.sign() < 0)
            }),
            ("add", 1, |vm, this, args| duration_add(vm, this, args, false)),
            ("subtract", 1, |vm, this, args| duration_add(vm, this, args, true)),
            ("round", 1, |vm, this, args| {
                let l = duration(vm, this)?;
                let o = string_or_options(vm, args.get(0), "smallestUnit")?;
                let largest = unit(vm, o, "largestUnit")?;
                let start = relative_to(vm, o)?;
                let (step, mode, smallest) = (increment(vm, o)?, rounding_mode(vm, o, Round::HalfExpand)?, unit(vm, o, "smallestUnit")?);
                let asked = in_group(vm, smallest, ALL_UNITS, "smallestUnit")?;
                let smallest = asked.unwrap_or(Unit::Nano);
                let now = l.largest();
                let largest = match largest {
                    None if asked.is_none() => return vm.range_err("Neither smallestUnit nor largestUnit is given"),
                    Some(Some(u)) => u,
                    _ => now.min(smallest),
                };
                if largest > smallest {
                    return vm.range_err(CROSSED);
                }
                if let Some(most) = smallest.most() {
                    check_step(vm, step, most, false)?;
                }
                if step > 1 && largest != smallest && smallest.is_date() {
                    return vm.range_err("Only the largest unit can be rounded to a multiple");
                }
                let r = Rounding { largest, smallest, step, mode };
                if !matches!(start, Start::None) {
                    let i = start.ends(&l).and_then(|e| e.rounded(r));
                    let largest = if matches!(start, Start::Zoned(..)) { largest.max(Unit::Hour) } else { largest };
                    return between_result(vm, i, largest, false);
                }
                if now.of_calendar() || largest.of_calendar() {
                    return vm.range_err(NO_START);
                }
                let time = round(l.time(Unit::Day), smallest.len() * step, mode);
                between_result(vm, Some(Inner { time, ..Inner::default() }), largest, false)
            }),
            ("total", 1, |vm, this, args| {
                let l = duration(vm, this)?;
                let o = string_or_options(vm, args.get(0), "unit")?;
                let start = relative_to(vm, o)?;
                let u = unit(vm, o, "unit")?;
                let u = in_group(vm, u, ALL_UNITS, "unit")?;
                let u = need(vm, u, "The unit is missing")?;
                if !matches!(start, Start::None) {
                    let n = start.ends(&l).and_then(|e| e.total(u));
                    return need(vm, n, RANGE).map(Value::num);
                }
                if l.largest().of_calendar() || u.of_calendar() {
                    return vm.range_err(NO_START);
                }
                Ok(Value::num(ratio(l.time(Unit::Day), u.len())))
            }),
            ("toString", 0, |vm, this, args| {
                let l = duration(vm, this)?;
                let o = options(vm, args.get(0))?;
                let (digits, mode, unit) = (digits(vm, o)?, rounding_mode(vm, o, Round::Trunc)?, unit(vm, o, "smallestUnit")?);
                let (p, step) = precision(vm, unit, digits)?;
                if p == Precision::Minute {
                    return vm.range_err("A duration is written to the second or finer");
                }
                let i = l.inner();
                let time = round(i.time, step, mode);
                let l = if step == 1 { Some(l) } else { Length::of(Inner { time, ..i }, l.largest().min(Unit::Second)) };
                let l = need(vm, l, NO_DURATION)?;
                Ok(vm.str(&l.text(p)))
            }),
            ("toLocaleString", 0, duration_plain_text),
            ("toJSON", 0, duration_plain_text),
        ],
    );
}
