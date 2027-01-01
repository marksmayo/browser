// What the functions of Temporal give, as text. An error is given by its name.
var T = Temporal;
var { Instant, ZonedDateTime, PlainDateTime, PlainDate, PlainTime, PlainYearMonth, PlainMonthDay, Duration } = T;
function result(f) {
  try { return String(f()); } catch (e) { return e.name; }
}
function table(list) {
  for (var i = 0; i < list.length; i += 2) {
    var got = result(list[i]);
    if (got !== list[i + 1]) throw new Error(list[i] + ': got ' + got + ', not ' + list[i + 1]);
    count++;
  }
}

// The objects.
same(Object.prototype.toString.call(T), '[object Temporal]');
same(Object.getOwnPropertyNames(T).sort(), ['Duration', 'Instant', 'Now', 'PlainDate', 'PlainDateTime', 'PlainMonthDay', 'PlainTime', 'PlainYearMonth', 'ZonedDateTime']);
same(Object.getOwnPropertyDescriptor(globalThis, 'Temporal').enumerable, false);
for (var c of [Instant, ZonedDateTime, PlainDateTime, PlainDate, PlainTime, PlainYearMonth, PlainMonthDay, Duration]) {
  same(Object.prototype.toString.call(c.prototype), '[object Temporal.' + c.name + ']');
  same(c.prototype.constructor === c, true);
  throws(TypeError, () => c());
  throws(TypeError, () => c.prototype.valueOf());
  throws(TypeError, () => c.prototype.toJSON.call({}));
  throws(TypeError, () => c.from(Symbol()));
  throws(TypeError, () => c.from());
}
class Mine extends PlainDate {}
same(new Mine(2020, 1, 2) instanceof Mine, true);
same(Object.getPrototypeOf(Mine.from('2020-01-02')) === PlainDate.prototype, true);

// Now.
for (var n of ['instant', 'zonedDateTimeISO', 'plainDateTimeISO', 'plainDateISO', 'plainTimeISO']) same(typeof T.Now[n]().toString(), 'string');
same(Math.abs(T.Now.instant().epochMilliseconds - Date.now()) < 5000, true);
same(T.Now.zonedDateTimeISO('UTC').timeZoneId, 'UTC');
same(T.Now.zonedDateTimeISO().timeZoneId, T.Now.timeZoneId());
same(new Date(1e12).toTemporalInstant().toString(), '2001-09-09T01:46:40Z');
throws(RangeError, () => new Date(NaN).toTemporalInstant());

table([
  // Instant.
  () => new Instant(-1n), '1969-12-31T23:59:59.999999999Z',
  () => new Instant(8640000000000000000001n), 'RangeError',
  () => new Instant(1), 'TypeError',
  () => Instant.from('2020-01-01T00:00+01:00[Europe/Paris]'), '2019-12-31T23:00:00Z',
  () => Instant.from('2020-01-01T00:00'), 'RangeError',
  () => Instant.from('-271821-04-19T23:59Z'), 'RangeError',
  () => Instant.fromEpochMilliseconds(-1).epochMilliseconds, '-1',
  () => Instant.fromEpochMilliseconds(1.5), 'RangeError',
  () => Instant.fromEpochNanoseconds(-18446744073709551617n).epochNanoseconds, '-18446744073709551617',
  () => Instant.compare('2020-01-01T00Z', '2020-01-01T00+01:00'), '1',
  () => new Instant(0n).add('PT1H0.5S'), '1970-01-01T01:00:00.5Z',
  () => new Instant(0n).subtract({ hours: 1 }), '1969-12-31T23:00:00Z',
  () => new Instant(0n).add('P1D'), 'RangeError',
  () => new Instant(0n).until('1970-01-02T01:01:01.001Z'), 'PT90061.001S',
  () => new Instant(0n).until('1970-01-02T01:01:01Z', { largestUnit: 'hours', smallestUnit: 'minute', roundingMode: 'ceil' }), 'PT25H2M',
  () => new Instant(0n).since('1970-01-02T01:01:01Z', { smallestUnit: 'minute', roundingMode: 'ceil' }), '-PT1501M',
  () => new Instant(0n).until(new Instant(1n), { largestUnit: 'day' }), 'RangeError',
  () => new Instant(-1_500_000_000n).round('second'), '1969-12-31T23:59:59Z',
  () => new Instant(50_000_000_000_000n).round({ smallestUnit: 'hour', roundingIncrement: 24 }), '1970-01-02T00:00:00Z',
  () => new Instant(0n).round({ smallestUnit: 'hour', roundingIncrement: 7 }), 'RangeError',
  () => new Instant(0n).round(), 'TypeError',
  () => new Instant(0n).round({}), 'RangeError',
  () => new Instant(0n).equals('1970-01-01T00Z'), 'true',
  () => new Instant(1n).toString({ fractionalSecondDigits: 3, roundingMode: 'ceil' }), '1970-01-01T00:00:00.001Z',
  () => new Instant(1n).toString({ fractionalSecondDigits: 10 }), 'RangeError',
  () => new Instant(1n).toString({ fractionalSecondDigits: 'auto' }), '1970-01-01T00:00:00.000000001Z',
  () => new Instant(0n).toString({ smallestUnit: 'minute', timeZone: '-01:30' }), '1969-12-31T22:30-01:30',
  () => new Instant(0n).toString({ smallestUnit: 'hour' }), 'RangeError',
  () => JSON.stringify({ a: new Instant(0n) }), '{"a":"1970-01-01T00:00:00Z"}',
  () => new Instant(0n).toLocaleString().length > 0, 'true',
  () => new Instant(0n).toZonedDateTimeISO('UTC'), '1970-01-01T00:00:00+00:00[UTC]',

  // PlainDate.
  () => new PlainDate(2020, 2, 30), 'RangeError',
  () => new PlainDate(2020.9, 2, 29), '2020-02-29',
  () => new PlainDate(275760, 9, 14), 'RangeError',
  () => new PlainDate(-271821, 4, 19), '-271821-04-19',
  () => new PlainDate(2020, 1, 1, 'nothing'), 'RangeError',
  () => new PlainDate(2020, 1, 1, 5), 'TypeError',
  () => PlainDate.from('2020-01-02T03:04[u-ca=gregory]'), '2020-01-02[u-ca=gregory]',
  () => PlainDate.from('2020-01-02Z'), 'RangeError',
  () => PlainDate.from({ year: 2021, month: 2, day: 31 }), '2021-02-28',
  () => PlainDate.from({ year: 2021, monthCode: 'M02', day: 31 }, { overflow: 'reject' }), 'RangeError',
  () => PlainDate.from({ year: 2021, month: 3, monthCode: 'M02', day: 1 }), 'RangeError',
  () => PlainDate.from({ year: 2021, monthCode: 'M13', day: 1 }), 'RangeError',
  () => PlainDate.from({ year: 2021, monthCode: 'M00', day: 1 }), 'RangeError',
  () => PlainDate.from({ year: 2021, monthCode: 'M05L', day: 1 }), 'RangeError',
  () => PlainDate.from({ year: 2021, monthCode: 5, day: 1 }), 'TypeError',
  () => PlainDate.from({ year: 2021, month: 0, day: 1 }), 'RangeError',
  () => PlainDate.from({ year: Infinity, month: 1, day: 1 }), 'RangeError',
  () => PlainDate.from({ year: 1e9, month: 1, day: 1 }), 'RangeError',
  () => PlainDate.from({ month: 1, day: 1 }), 'TypeError',
  () => PlainDate.from({ year: 2021, day: 1 }), 'TypeError',
  () => PlainDate.from({ year: 2021, month: 1 }), 'TypeError',
  () => PlainDate.from('2020-01-01', 5), 'TypeError',
  () => PlainDate.from('2020-01-01', { overflow: 'other' }), 'RangeError',
  () => PlainDate.from(new PlainDateTime(2020, 1, 2, 3)), '2020-01-02',
  () => PlainDate.from(new ZonedDateTime(0n, '-01:00')), '1969-12-31',
  () => PlainDate.compare('2020-01-01', '2020-01-02'), '-1',
  () => new PlainDate(2020, 1, 31).add('P1M'), '2020-02-29',
  () => new PlainDate(2020, 1, 31).add('P1M', { overflow: 'reject' }), 'RangeError',
  () => new PlainDate(2020, 1, 31).add('P1DT47H'), '2020-02-02',
  () => new PlainDate(2020, 3, 31).subtract('P1Y1M1W'), '2019-02-21',
  () => new PlainDate(2020, 1, 31).until('2021-03-01'), 'P395D',
  () => new PlainDate(2020, 1, 31).until('2021-03-01', { largestUnit: 'year' }), 'P1Y1M1D',
  () => new PlainDate(2021, 3, 1).until('2020-01-31', { largestUnit: 'auto', smallestUnit: 'week' }), '-P56W',
  () => new PlainDate(2020, 1, 31).since('2021-03-01', { largestUnit: 'month', smallestUnit: 'month', roundingIncrement: 5, roundingMode: 'expand' }), '-P15M',
  () => new PlainDate(2020, 1, 1).until('2020-01-01', { smallestUnit: 'year' }), 'PT0S',
  () => new PlainDate(2020, 1, 1).until('2020-01-01', { smallestUnit: 'hour' }), 'RangeError',
  () => new PlainDate(2020, 1, 1).until('2020-02-01', { largestUnit: 'day', smallestUnit: 'month' }), 'RangeError',
  () => new PlainDate(2020, 1, 1).until('2020-02-01[u-ca=gregory]'), 'RangeError',
  () => new PlainDate(2020, 2, 29).with({ year: 2021 }), '2021-02-28',
  () => new PlainDate(2020, 2, 29).with({ month: 1 }), '2020-01-29',
  () => new PlainDate(2020, 2, 29).with({}), 'TypeError',
  () => new PlainDate(2020, 2, 29).with({ year: 1, calendar: 'iso8601' }), 'TypeError',
  () => new PlainDate(2020, 2, 29).with({ year: 1, timeZone: 'UTC' }), 'TypeError',
  () => new PlainDate(2020, 2, 29).with(new PlainTime()), 'TypeError',
  () => new PlainDate(2020, 2, 29).with('2020'), 'TypeError',
  () => new PlainDate(2020, 2, 29).equals('2020-02-29'), 'true',
  () => new PlainDate(2020, 2, 29).toString({ calendarName: 'critical' }), '2020-02-29[!u-ca=iso8601]',
  () => new PlainDate(2020, 2, 29).toPlainYearMonth(), '2020-02',
  () => new PlainDate(2020, 2, 29).toPlainMonthDay(), '02-29',
  () => new PlainDate(2020, 2, 29).toPlainDateTime('12:30'), '2020-02-29T12:30:00',
  () => new PlainDate(2020, 2, 29).toPlainDateTime(), '2020-02-29T00:00:00',
  () => new PlainDate(2020, 2, 29).toZonedDateTime('UTC'), '2020-02-29T00:00:00+00:00[UTC]',
  () => new PlainDate(2020, 2, 29).toZonedDateTime({ timeZone: '+01', plainTime: '12:30' }), '2020-02-29T12:30:00+01:00[+01:00]',
  () => new PlainDate(2020, 2, 29).toZonedDateTime({}), 'TypeError',
  () => [new PlainDate(2020, 2, 29).toLocaleString().length > 0, new PlainDate(2020, 2, 29).toJSON()], 'true,2020-02-29',
  () => ['calendarId', 'era', 'eraYear', 'year', 'month', 'monthCode', 'day', 'dayOfWeek', 'dayOfYear', 'weekOfYear', 'yearOfWeek', 'daysInWeek', 'daysInMonth', 'daysInYear', 'monthsInYear', 'inLeapYear'].map(n => new PlainDate(2021, 1, 1)[n]),
  'iso8601,,,2021,1,M01,1,5,1,53,2020,7,31,365,12,false',

  // PlainDateTime.
  () => new PlainDateTime(2020, 1, 1, 24), 'RangeError',
  () => new PlainDateTime(-271821, 4, 19), 'RangeError',
  () => new PlainDateTime(-271821, 4, 19, 0, 0, 0, 0, 0, 1), '-271821-04-19T00:00:00.000000001',
  () => PlainDateTime.from('2020-01-01T23:59:60'), '2020-01-01T23:59:59',
  () => PlainDateTime.from({ year: 2020, month: 1, day: 1, hour: 30, nanosecond: 5 }), '2020-01-01T23:00:00.000000005',
  () => PlainDateTime.from({ year: 2020, month: 1, day: 1, hour: 30 }, { overflow: 'reject' }), 'RangeError',
  () => PlainDateTime.from(new PlainDate(2020, 1, 1)), '2020-01-01T00:00:00',
  () => PlainDateTime.from(new ZonedDateTime(0n, '+01:00')), '1970-01-01T01:00:00',
  () => PlainDateTime.compare('2020-01-01T01', '2020-01-01'), '1',
  () => new PlainDateTime(2020, 1, 31, 23).add('P1MT2H'), '2020-03-01T01:00:00',
  () => new PlainDateTime(2020, 1, 31).subtract('PT1S'), '2020-01-30T23:59:59',
  () => new PlainDateTime(2020, 1, 31, 12).until('2020-03-01T11'), 'P29DT23H',
  () => new PlainDateTime(2020, 1, 31, 12).since('2020-03-01T11', { largestUnit: 'months' }), '-P29DT23H',
  () => new PlainDateTime(2020, 1, 1, 12).until('2020-12-31T23', { largestUnit: 'years', smallestUnit: 'days', roundingMode: 'ceil' }), 'P1Y',
  () => new PlainDateTime(2020, 1, 1, 12).until('2020-01-03T23', { largestUnit: 'hour' }), 'PT59H',
  () => new PlainDateTime(2020, 1, 1, 12).round('day'), '2020-01-02T00:00:00',
  () => new PlainDateTime(2020, 1, 1, 12).round({ smallestUnit: 'day', roundingIncrement: 2 }), 'RangeError',
  () => new PlainDateTime(2020, 1, 1, 12, 44).round({ smallestUnit: 'minute', roundingIncrement: 30, roundingMode: 'halfEven' }), '2020-01-01T12:30:00',
  () => new PlainDateTime(2020, 1, 1, 12, 44).with({ minute: 5, day: 31 }), '2020-01-31T12:05:00',
  () => new PlainDateTime(2020, 1, 1, 12, 44).withPlainTime(), '2020-01-01T00:00:00',
  () => new PlainDateTime(2020, 1, 1, 12, 44).withPlainTime({ hour: 3 }), '2020-01-01T03:00:00',
  () => new PlainDateTime(2020, 1, 1, 12, 44).withCalendar('gregory'), '2020-01-01T12:44:00[u-ca=gregory]',
  () => new PlainDateTime(2020, 1, 1, 12, 44).equals('2020-01-01T12:44'), 'true',
  () => new PlainDateTime(2020, 1, 1, 12, 44, 59, 999).toString({ smallestUnit: 'second', roundingMode: 'halfExpand', calendarName: 'always' }), '2020-01-01T12:45:00[u-ca=iso8601]',
  () => new PlainDateTime(2020, 1, 1, 12, 44).toString({ smallestUnit: 'microseconds' }), '2020-01-01T12:44:00.000000',
  () => new PlainDateTime(2020, 1, 1, 12, 44).toZonedDateTime('+02:00', { disambiguation: 'reject' }), '2020-01-01T12:44:00+02:00[+02:00]',
  () => [new PlainDateTime(2020, 1, 1, 12).toPlainDate(), new PlainDateTime(2020, 1, 1, 12).toPlainTime(), new PlainDateTime(2020, 1, 1, 12).toLocaleString().length > 0], '2020-01-01,12:00:00,true',
  () => ['hour', 'minute', 'second', 'millisecond', 'microsecond', 'nanosecond', 'dayOfYear'].map(n => new PlainDateTime(2020, 12, 31, 1, 2, 3, 4, 5, 6)[n]), '1,2,3,4,5,6,366',

  // PlainTime.
  () => new PlainTime(1, 60), 'RangeError',
  () => new PlainTime(1, 2, 3, 4, 5, 6), '01:02:03.004005006',
  () => PlainTime.from('T1230'), '12:30:00',
  () => PlainTime.from('1230'), 'RangeError',
  () => PlainTime.from('2020-01-01'), 'RangeError',
  () => PlainTime.from('2020-01-01T10:30+01:00[UTC]'), '10:30:00',
  () => PlainTime.from({ minute: 99 }), '00:59:00',
  () => PlainTime.from({ minute: 99 }, { overflow: 'reject' }), 'RangeError',
  () => PlainTime.from({}), 'TypeError',
  () => PlainTime.from(new PlainDateTime(2020, 1, 1, 12)), '12:00:00',
  () => PlainTime.from(new ZonedDateTime(0n, '+05:30')), '05:30:00',
  () => PlainTime.compare('12:00', '11:59:59.999'), '1',
  () => new PlainTime(23).add('PT2H'), '01:00:00',
  () => new PlainTime(1).subtract('P1DT2H'), '23:00:00',
  () => new PlainTime(1).until('03:30:05'), 'PT2H30M5S',
  () => new PlainTime(1).since('03:30:05', { smallestUnit: 'hour', roundingMode: 'halfExpand' }), '-PT3H',
  () => new PlainTime(1).until('03:30:05', { smallestUnit: 'hour', roundingIncrement: 24 }), 'RangeError',
  () => new PlainTime(23, 59).round('hour'), '00:00:00',
  () => new PlainTime(23, 59).round('day'), 'RangeError',
  () => new PlainTime(23, 59).with({ hour: 1 }), '01:59:00',
  () => new PlainTime(23, 59).equals('23:59'), 'true',
  () => new PlainTime(23, 59, 59, 999).toString({ fractionalSecondDigits: 2, roundingMode: 'expand' }), '00:00:00.00',
  () => [new PlainTime(1).toLocaleString().length > 0, new PlainTime(1).toJSON()], 'true,01:00:00',

  // PlainYearMonth.
  () => new PlainYearMonth(2020, 13), 'RangeError',
  () => new PlainYearMonth(-271821, 4), '-271821-04',
  () => new PlainYearMonth(-271821, 3), 'RangeError',
  () => PlainYearMonth.from('2020-05-17'), '2020-05',
  () => PlainYearMonth.from('202005'), '2020-05',
  () => PlainYearMonth.from('2020-05[u-ca=gregory]'), 'RangeError',
  () => PlainYearMonth.from('2020-05-17[u-ca=gregory]'), '2020-05-01[u-ca=gregory]',
  () => PlainYearMonth.from({ year: 2020, month: 15 }), '2020-12',
  () => PlainYearMonth.from(new PlainYearMonth(2020, 5)), '2020-05',
  () => PlainYearMonth.compare('2020-05', '2020-06'), '-1',
  () => new PlainYearMonth(2020, 5).add('P1Y8M'), '2022-01',
  () => new PlainYearMonth(2020, 5).subtract({ months: 5 }), '2019-12',
  () => new PlainYearMonth(2020, 5).add('P1D'), 'RangeError',
  () => new PlainYearMonth(2020, 5).until('2022-04'), 'P1Y11M',
  () => new PlainYearMonth(2020, 5).since('2022-04', { largestUnit: 'month', smallestUnit: 'month', roundingIncrement: 10 }), '-P20M',
  () => new PlainYearMonth(2020, 5).until('2022-04', { smallestUnit: 'year', roundingMode: 'halfExpand' }), 'P2Y',
  () => new PlainYearMonth(2020, 5).until('2020-05'), 'PT0S',
  () => new PlainYearMonth(2020, 5).until('2020-06', { smallestUnit: 'day' }), 'RangeError',
  () => new PlainYearMonth(-271821, 4).until('2020-06'), 'RangeError',
  () => new PlainYearMonth(2020, 5).with({ month: 2 }), '2020-02',
  () => new PlainYearMonth(2020, 5).equals('2020-05'), 'true',
  () => new PlainYearMonth(2020, 5).toString({ calendarName: 'always' }), '2020-05-01[u-ca=iso8601]',
  () => new PlainYearMonth(2020, 2).toPlainDate({ day: 31 }), '2020-02-29',
  () => new PlainYearMonth(2020, 2).toPlainDate(31), 'TypeError',
  () => ['year', 'month', 'monthCode', 'daysInMonth', 'daysInYear', 'monthsInYear', 'inLeapYear', 'calendarId', 'era'].map(n => new PlainYearMonth(2020, 2)[n]), '2020,2,M02,29,366,12,true,iso8601,',
  () => [new PlainYearMonth(2020, 2).toLocaleString().length > 0, new PlainYearMonth(2020, 2).toJSON()], 'true,2020-02',

  // PlainMonthDay.
  () => new PlainMonthDay(2, 29), '02-29',
  () => new PlainMonthDay(2, 29, 'iso8601', 2021), 'RangeError',
  () => PlainMonthDay.from('--0229'), '02-29',
  () => PlainMonthDay.from('2020-02-29T10[u-ca=gregory]'), '1972-02-29[u-ca=gregory]',
  () => PlainMonthDay.from({ month: 2, day: 29, year: 2021 }), '02-28',
  () => PlainMonthDay.from({ month: 2, day: 29, year: 2021 }, { overflow: 'reject' }), 'RangeError',
  () => PlainMonthDay.from({ month: 2 }), 'TypeError',
  () => PlainMonthDay.from({ month: 2, day: 1, calendar: 'gregory' }), 'TypeError',
  () => PlainMonthDay.from({ monthCode: 'M02', day: 1, calendar: 'gregory' }), '1972-02-01[u-ca=gregory]',
  () => PlainMonthDay.from(new PlainMonthDay(1, 2)), '01-02',
  () => new PlainMonthDay(1, 31).with({ monthCode: 'M04' }), '04-30',
  () => new PlainMonthDay(1, 31).equals('01-31'), 'true',
  () => new PlainMonthDay(1, 31).toString({ calendarName: 'never' }), '01-31',
  () => new PlainMonthDay(2, 29).toPlainDate({ year: 2021 }), '2021-02-28',
  () => new PlainMonthDay(2, 29).toPlainDate(), 'TypeError',
  () => [new PlainMonthDay(2, 29).toLocaleString().length > 0, new PlainMonthDay(2, 29).toJSON(), new PlainMonthDay(2, 29).monthCode, new PlainMonthDay(2, 29).day], 'true,02-29,M02,29',

  // Duration.
  () => new Duration(1, 2, 3, 4, 5, 6, 7, 8, 9, 10), 'P1Y2M3W4DT5H6M7.00800901S',
  () => new Duration(1, -1), 'RangeError',
  () => new Duration(1.5), 'RangeError',
  () => new Duration(2 ** 32), 'RangeError',
  () => Duration.from('-PT1.5M'), '-PT1M30S',
  () => Duration.from('P1Y1.5D'), 'RangeError',
  () => Duration.from({ hours: 1, days: -0 }), 'PT1H',
  () => Duration.from({ hour: 1 }), 'TypeError',
  () => Duration.compare('PT24H', 'P1D'), '0',
  () => Duration.compare('P1M', 'P30D'), 'RangeError',
  () => Duration.compare('P1M', 'P30D', { relativeTo: '2021-02-01' }), '-1',
  () => Duration.compare('P1D', 'PT24H', { relativeTo: '2021-02-01T00Z[UTC]' }), '0',
  () => Duration.compare('P1M', 'P1M'), '0',
  () => Duration.from('P1DT1H').add('PT23H'), 'P2D',
  () => Duration.from('PT1H').subtract('PT90M'), '-PT30M',
  () => Duration.from('P1Y').add('P1D'), 'RangeError',
  () => Duration.from('-P1D').abs().negated().negated(), 'P1D',
  () => Duration.from('P1D').abs(), 'P1D',
  () => [Duration.from('-P1D').sign, new Duration().sign, new Duration().blank, Object.is(new Duration().negated().years, 0)], '-1,0,true,true',
  () => Duration.from('P1D').with({ hours: 5 }), 'P1DT5H',
  () => Duration.from('P1D').with({ hours: -5 }), 'RangeError',
  () => Duration.from('P1D').with('P1D'), 'TypeError',
  () => Duration.from('PT130M').round('hour'), 'PT2H',
  () => Duration.from('PT130M').round({ largestUnit: 'hours' }), 'PT2H10M',
  () => Duration.from('PT130M').round({ largestUnit: 'auto', smallestUnit: 'minute', roundingIncrement: 20 }), 'PT140M',
  () => Duration.from('PT130M').round({ largestUnit: 'second', smallestUnit: 'minute' }), 'RangeError',
  () => Duration.from('PT130M').round({}), 'RangeError',
  () => Duration.from('PT130M').round({ smallestUnit: 'minute', roundingIncrement: 60 }), 'RangeError',
  () => Duration.from('P3D').round({ largestUnit: 'week', smallestUnit: 'day', roundingIncrement: 2, relativeTo: '2020-01-01' }), 'RangeError',
  () => Duration.from('P40D').round({ largestUnit: 'month' }), 'RangeError',
  () => Duration.from('P40D').round({ largestUnit: 'month', relativeTo: '2020-01-01' }), 'P1M9D',
  () => Duration.from('P40DT12H').round({ largestUnit: 'year', smallestUnit: 'day', relativeTo: { year: 2020, month: 1, day: 1 } }), 'P1M10D',
  () => Duration.from('P12M').round({ largestUnit: 'year', relativeTo: new PlainDateTime(2020, 1, 1, 5) }), 'P1Y',
  () => Duration.from('P14D').round({ largestUnit: 'week', relativeTo: '2020-01-01' }), 'P2W',
  () => Duration.from('PT49H').round({ largestUnit: 'day', relativeTo: '2020-01-01[+01:00]' }), 'P2DT1H',
  () => Duration.from('PT49H').round({ largestUnit: 'day', relativeTo: { year: 2020, month: 1, day: 1, timeZone: 'UTC', offset: '+01:00' } }), 'RangeError',
  () => Duration.from('PT49H').round({ largestUnit: 'day', relativeTo: 5 }), 'TypeError',
  () => Duration.from('PT36H').total('day'), '1.5',
  () => Duration.from('P1M').total('day'), 'RangeError',
  () => Duration.from('P1M').total({ unit: 'day', relativeTo: new PlainDate(2020, 2, 1) }), '29',
  () => Duration.from('P366D').total({ unit: 'year', relativeTo: '2020-01-01' }), '1',
  () => Duration.from('PT12H').total({ unit: 'day', relativeTo: new ZonedDateTime(0n, 'UTC') }), '0.5',
  () => Duration.from('PT12H').total({ unit: 'minutes', relativeTo: new ZonedDateTime(0n, 'UTC') }), '720',
  () => Duration.from('PT0S').total({ unit: 'week', relativeTo: '2020-01-01' }), '0',
  () => Duration.from('PT12H').total({}), 'RangeError',
  () => Duration.from('PT59.999S').toString({ fractionalSecondDigits: 1, roundingMode: 'ceil' }), 'PT60.0S',
  () => Duration.from('PT1H59.999S').toString({ smallestUnit: 'second', roundingMode: 'ceil' }), 'PT1H1M0S',
  () => Duration.from('PT1H').toString({ smallestUnit: 'minute' }), 'RangeError',
  () => [Duration.from('PT1H').toLocaleString().length > 0, Duration.from('PT1H').toJSON()], 'true,PT1H',
  () => ['years', 'months', 'weeks', 'days', 'hours', 'minutes', 'seconds', 'milliseconds', 'microseconds', 'nanoseconds'].map(n => new Duration(1, 2, 3, 4, 5, 6, 7, 8, 9, 10)[n]), '1,2,3,4,5,6,7,8,9,10',

  // ZonedDateTime, with offsets only.
  () => new ZonedDateTime(0n, 'utc'), '1970-01-01T00:00:00+00:00[UTC]',
  () => new ZonedDateTime(0n, '2020-01-01Z'), 'RangeError',
  () => new ZonedDateTime(0n), 'TypeError',
  () => new ZonedDateTime(0n, 'Nowhere/Special'), 'RangeError',
  () => ZonedDateTime.from('2020-01-01T00:00+01:00[UTC]'), 'RangeError',
  () => ZonedDateTime.from('2020-01-01T00:00+01:00[UTC]', { offset: 'use' }), '2019-12-31T23:00:00+00:00[UTC]',
  () => ZonedDateTime.from('2020-01-01T00:00+01:00[UTC]', { offset: 'ignore' }), '2020-01-01T00:00:00+00:00[UTC]',
  () => ZonedDateTime.from('2020-01-01T00:00+01:00[UTC]', { offset: 'prefer' }), '2020-01-01T00:00:00+00:00[UTC]',
  () => ZonedDateTime.from('2020-01-01T00:00Z[+01:00]'), '2020-01-01T01:00:00+01:00[+01:00]',
  () => ZonedDateTime.from('2020-01-01T00:00+01:00'), 'RangeError',
  () => ZonedDateTime.from({ year: 2020, month: 1, day: 1, timeZone: '+01:00', offset: '+01:00' }), '2020-01-01T00:00:00+01:00[+01:00]',
  () => ZonedDateTime.from({ year: 2020, month: 1, day: 1 }), 'TypeError',
  () => ZonedDateTime.from({ year: 2020, month: 1, day: 1, timeZone: '+01:00', offset: '1' }), 'RangeError',
  () => ZonedDateTime.compare('2020-01-01[UTC]', '2020-01-01[+01:00]'), '1',
  () => new ZonedDateTime(0n, 'UTC').add('P1MT1H'), '1970-02-01T01:00:00+00:00[UTC]',
  () => new ZonedDateTime(0n, 'UTC').subtract('PT1H'), '1969-12-31T23:00:00+00:00[UTC]',
  () => new ZonedDateTime(0n, 'UTC').until('1970-02-02T01[UTC]'), 'PT769H',
  () => new ZonedDateTime(0n, 'UTC').since('1970-02-02T01[UTC]', { largestUnit: 'month' }), '-P1M1DT1H',
  () => new ZonedDateTime(0n, 'UTC').until('1970-02-02T01[+01:00]', { largestUnit: 'month' }), 'RangeError',
  () => new ZonedDateTime(0n, 'UTC').round('day'), '1970-01-01T00:00:00+00:00[UTC]',
  () => new ZonedDateTime(45n * 10n ** 12n, 'UTC').round({ smallestUnit: 'hour', roundingIncrement: 6 }), '1970-01-01T12:00:00+00:00[UTC]',
  () => new ZonedDateTime(0n, 'UTC').with({ hour: 5, offset: '+01:00' }), '1970-01-01T05:00:00+00:00[UTC]',
  () => new ZonedDateTime(0n, 'UTC').with({ hour: 5, offset: '+01:00' }, { offset: 'use' }), '1970-01-01T04:00:00+00:00[UTC]',
  () => new ZonedDateTime(1n, 'UTC').withPlainTime(), '1970-01-01T00:00:00+00:00[UTC]',
  () => new ZonedDateTime(1n, 'UTC').withPlainTime('12:00'), '1970-01-01T12:00:00+00:00[UTC]',
  () => new ZonedDateTime(0n, 'UTC').withTimeZone('2020-01-01T00:00-02:00'), '1969-12-31T22:00:00-02:00[-02:00]',
  () => new ZonedDateTime(0n, 'UTC').withTimeZone('2020-01-01T00:00Z'), '1970-01-01T00:00:00+00:00[UTC]',
  () => new ZonedDateTime(0n, 'UTC').withTimeZone('2020-01-01T00:00'), 'RangeError',
  () => new ZonedDateTime(0n, 'UTC').withTimeZone(5), 'TypeError',
  () => new ZonedDateTime(0n, 'UTC').withCalendar('2020-01-01[u-ca=roc]'), '1970-01-01T00:00:00+00:00[UTC][u-ca=roc]',
  () => new ZonedDateTime(0n, 'UTC').equals('1970-01-01[UTC]'), 'true',
  () => new ZonedDateTime(0n, 'UTC').equals('1970-01-01[+00:00]'), 'false',
  () => new ZonedDateTime(1n, 'UTC').toString({ smallestUnit: 'minute', offset: 'never', timeZoneName: 'critical', calendarName: 'always' }), '1970-01-01T00:00[!UTC][u-ca=iso8601]',
  () => new ZonedDateTime(1n, 'UTC').toString({ timeZoneName: 'never' }), '1970-01-01T00:00:00.000000001+00:00',
  () => new ZonedDateTime(1n, 'UTC').startOfDay(), '1970-01-01T00:00:00+00:00[UTC]',
  () => new ZonedDateTime(1n, '+01:00').getTimeZoneTransition('next'), 'null',
  () => new ZonedDateTime(1n, '+01:00').getTimeZoneTransition({}), 'RangeError',
  () => new ZonedDateTime(1n, '+01:00').getTimeZoneTransition(), 'TypeError',
  () => [new ZonedDateTime(0n, '+01:00').toInstant(), new ZonedDateTime(0n, '+01:00').toPlainDate(), new ZonedDateTime(0n, '+01:00').toPlainTime(), new ZonedDateTime(0n, '+01:00').toPlainDateTime()], '1970-01-01T00:00:00Z,1970-01-01,01:00:00,1970-01-01T01:00:00',
  () => ['hoursInDay', 'offset', 'offsetNanoseconds', 'epochMilliseconds', 'epochNanoseconds', 'timeZoneId', 'hour', 'year'].map(n => new ZonedDateTime(0n, '-01:30')[n]), '24,-01:30,-5400000000000,0,0,-01:30,22,1969',
  () => [new ZonedDateTime(0n, 'UTC').toLocaleString().length > 0, new ZonedDateTime(0n, 'UTC').toJSON()], 'true,1970-01-01T00:00:00+00:00[UTC]',

  // Other calendars.
  () => ['era', 'eraYear', 'year', 'month', 'weekOfYear'].map(n => PlainDate.from('2019-05-01[u-ca=japanese]')[n]), 'reiwa,1,2019,5,',
  () => ['era', 'eraYear', 'year'].map(n => PlainDate.from('2019-05-01[u-ca=buddhist]')[n]), 'be,2562,2562',
  () => ['era', 'eraYear', 'year'].map(n => PlainDate.from('1911-05-01[u-ca=roc]')[n]), 'broc,1,0',
  () => PlainDate.from({ era: 'heisei', eraYear: 31, month: 4, day: 30, calendar: 'japanese' }), '2019-04-30[u-ca=japanese]',
  () => PlainDate.from({ era: 'bce', eraYear: 1, month: 4, day: 30, calendar: 'gregory' }), '0000-04-30[u-ca=gregory]',
  () => PlainDate.from({ era: 'bce', month: 4, day: 30, calendar: 'gregory' }), 'TypeError',
  () => PlainDate.from({ era: 'heisei', eraYear: 1, month: 4, day: 30, calendar: 'gregory' }), 'RangeError',
  () => PlainDate.from({ era: 'ce', eraYear: 1, year: 2, month: 4, day: 30, calendar: 'gregory' }), 'RangeError',
  () => PlainDate.from({ year: 2563, month: 2, day: 30, calendar: 'buddhist' }), '2020-02-29[u-ca=buddhist]',
  () => PlainDate.from('2020-02-29[u-ca=roc]').with({ year: 110 }), '2021-02-28[u-ca=roc]',
  () => PlainDate.from('2020-02-29[u-ca=gregory]').withCalendar('ISO8601'), '2020-02-29',
  () => PlainDate.from('2020-02-29[u-ca=gregory]').withCalendar(PlainDate.from('2020-01-01[u-ca=roc]')), '2020-02-29[u-ca=roc]',
  () => PlainDate.from('2020-02-29').withCalendar(5), 'TypeError',
]);

// Time zones with rules, where the system has any.
var has = result(() => new ZonedDateTime(0n, 'America/New_York')) !== 'RangeError';
if (has) table([
  () => ZonedDateTime.from('2024-03-10T02:30[America/New_York]'), '2024-03-10T03:30:00-04:00[America/New_York]',
  () => ZonedDateTime.from('2024-03-10T02:30[America/New_York]', { disambiguation: 'earlier' }), '2024-03-10T01:30:00-05:00[America/New_York]',
  () => ZonedDateTime.from('2024-03-10T02:30[America/New_York]', { disambiguation: 'reject' }), 'RangeError',
  () => ZonedDateTime.from('2024-11-03T01:30[America/New_York]'), '2024-11-03T01:30:00-04:00[America/New_York]',
  () => ZonedDateTime.from('2024-11-03T01:30[America/New_York]', { disambiguation: 'later' }), '2024-11-03T01:30:00-05:00[America/New_York]',
  () => ZonedDateTime.from('2024-11-03T01:30-05:00[America/New_York]'), '2024-11-03T01:30:00-05:00[America/New_York]',
  () => ZonedDateTime.from('2024-03-10T12[America/New_York]').hoursInDay, '23',
  () => ZonedDateTime.from('2024-03-09T12[America/New_York]').add('P1D'), '2024-03-10T12:00:00-04:00[America/New_York]',
  () => ZonedDateTime.from('2024-03-09T12[America/New_York]').add('PT24H'), '2024-03-10T13:00:00-04:00[America/New_York]',
  () => ZonedDateTime.from('2024-03-10[America/New_York]').until('2024-03-11[America/New_York]'), 'PT23H',
  () => ZonedDateTime.from('2024-03-10[America/New_York]').until('2024-03-11[America/New_York]', { largestUnit: 'day' }), 'P1D',
  () => ZonedDateTime.from('2024-03-10T13[America/New_York]').round('day'), '2024-03-11T00:00:00-04:00[America/New_York]',
  () => ZonedDateTime.from('2024-01-01[America/New_York]').getTimeZoneTransition('next'), '2024-03-10T03:00:00-04:00[America/New_York]',
  () => ZonedDateTime.from('2024-01-01[America/New_York]').getTimeZoneTransition({ direction: 'previous' }), '2023-11-05T01:00:00-05:00[America/New_York]',
  () => ZonedDateTime.from('2018-11-04T12[America/Sao_Paulo]').startOfDay(), '2018-11-04T01:00:00-02:00[America/Sao_Paulo]',
  () => Duration.from('PT23H').total({ unit: 'day', relativeTo: '2024-03-10[America/New_York]' }), '1',
  () => Duration.compare('P1D', 'PT24H', { relativeTo: '2024-03-10[America/New_York]' }), '-1',
]);

// The order in which properties are read, which a script can see.
var log = [];
function watch(o) {
  return new Proxy(o, { get: (t, k) => (log.push(String(k)), t[k]) });
}
PlainDateTime.from(watch({ year: 2020, month: 1, day: 1 }), watch({}));
same(log.join(), 'calendar,day,hour,microsecond,millisecond,minute,month,monthCode,nanosecond,second,year,overflow');
log = [];
new PlainDate(2020, 1, 1).until('2020-02-01', watch({}));
same(log.join(), 'largestUnit,roundingIncrement,roundingMode,smallestUnit');
log = [];
new Duration(1).round(watch({ relativeTo: '2020-01-01', largestUnit: 'day' }));
same(log.join(), 'largestUnit,relativeTo,roundingIncrement,roundingMode,smallestUnit');
