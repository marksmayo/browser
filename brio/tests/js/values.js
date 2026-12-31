// Corners of arrays, strings, numbers, dates, objects, proxies and iterators. Every failed check is told at the end.
var failed = [];
same = function (got, want) { count++; var g = text(got), w = text(want); if (g !== w) failed.push('check ' + count + ': got ' + g + ', not ' + w); };
throws = function (kind, f) { count++; try { f(); } catch (e) { if (!(e instanceof kind)) failed.push('check ' + count + ': threw ' + e); return; } failed.push('check ' + count + ': threw nothing'); };
var done = function () { if (failed.length) throw new Error(failed.join('\n')); };

// Arrays: lengths, holes and the methods that copy.
var a = [1, 2, 3]; a.length = 1; a[3] = 4;
same([a, a.length, 1 in a, Object.keys(a), a.indexOf(undefined), a.includes(undefined), a.findIndex(function (v) { return v === undefined; })], [[1, , , 4], 4, false, ['0', '3'], -1, true, 1]);
throws(RangeError, function () { [].length = -1; });
throws(RangeError, function () { new Array(1.5); });
same([new Array(3).length, new Array('3'), new Array(1, 2), Array(2).length, Array.of(3), Array.from({ length: 2 }, function (_, i) { return i * 2; }), Array.from('ab', function (c) { return c + c; }), Array.from(new Map([[1, 2]]))], [3, ['3'], [1, 2], 2, [3], [0, 2], ['aa', 'bb'], [[1, 2]]]);
same([[3, 1, 2].toSorted(), [1, 2, 3].toReversed(), [1, 2, 3].toSpliced(1, 1, 'a', 'b'), [1, 2, 3].with(-1, 9), [1, , 3].toSorted(), [, 1].toReversed(), [1, , 3].with(0, 0)], [[1, 2, 3], [3, 2, 1], [1, 'a', 'b', 3], [1, 2, 9], [1, 3, undefined], [1, undefined], [0, undefined, 3]]);
throws(RangeError, function () { [1].with(1, 0); });
same([[1, [2, [3, [4]]]].flat(), [1, [2, [3, [4]]]].flat(Infinity), [1, [2, [3]]].flat(0), [[1], , [2]].flat(), [1, 2].flatMap(function (v) { return [v, [v]]; }), [1, 2].flatMap(function (v) { return v; })], [[1, 2, [3, [4]]], [1, 2, 3, 4], [1, [2, [3]]], [1, 2], [1, [1], 2, [2]], [1, 2]]);
// Sorting: by text unless told how; steady; undefined and holes at the end.
same([[10, 9, 1, 100].sort(), ['b', undefined, 'a', , 'c'].sort(), [3, 1, 2].sort(function (x, y) { return y - x; }), [{ k: 1, v: 'a' }, { k: 0, v: 'b' }, { k: 1, v: 'c' }, { k: 0, v: 'd' }].sort(function (x, y) { return x.k - y.k; }).map(function (x) { return x.v; }).join('')], [[1, 10, 100, 9], ['a', 'b', 'c', undefined, , ], [3, 2, 1], 'bdac']);
throws(TypeError, function () { [].sort(null); });
same([[1, 2, 3, 4, 5].copyWithin(0, 3), [1, 2, 3].fill(0, 1), [1, 2, 3].fill(0, -1), Array(3).fill().length, [1, 2, 3, 4].splice(1, 2), [1, 2, 3].splice(-1), [1, 2, 3].splice(), [1, 2, 3].splice(1)], [[4, 5, 3, 4, 5], [1, 0, 0], [1, 2, 0], 3, [2, 3], [3], [], [2, 3]]);
var sp = [1, 2, 3]; sp.splice(1, 0, 'a', 'b'); var un = [3]; same([sp, un.unshift(1, 2), un, un.shift(), un.pop(), un.push(7, 8), un, [].pop(), [].shift()], [[1, 'a', 'b', 2, 3], 3, [2, 7, 8], 1, 3, 3, [2, 7, 8], undefined, undefined]);
same([[1, 2, 3].at(-1), [1, 2, 3].at(3), [1, 2, 1].lastIndexOf(1), [1, 2, 1].lastIndexOf(1, -2), [1, 2, 1].indexOf(1, 1), [NaN].indexOf(NaN), [NaN].includes(NaN), [1, 2, 3].findLast(function (v) { return v < 3; }), [1, 2, 3].findLastIndex(function (v) { return v > 5; })], [3, undefined, 2, 0, 2, -1, true, 2, -1]);
same([[1, [2, 3]].join(';'), [null, undefined, 1].join(), [1, 2].concat(3, [4, [5]]), [[]].concat([[]]).length, String([1, [2, [3]]]), [1, 2, 3].reduceRight(function (x, y) { return x + '-' + y; }), [].concat({ length: 1, 0: 'x', [Symbol.isConcatSpreadable]: true })], ['1;2,3', ',,1', [1, 2, 3, 4, [5]], 2, '1,2,3', '3-2-1', ['x']]);
throws(TypeError, function () { [].reduce(function () {}); });
// The methods work on anything shaped like an array.
same([Array.prototype.map.call('abc', function (c) { return c.toUpperCase(); }), Array.prototype.join.call({ length: 2, 0: 'x', 1: 'y' }, '+'), Array.prototype.push.call({ length: 1 }, 5), Array.prototype.slice.call({ length: 2, 1: 'b' }), Array.prototype.includes.call({ length: 1, 0: 2 }, 2)], [['A', 'B', 'C'], 'x+y', 2, [, 'b'], true]);
class Stack extends Array { top() { return this[this.length - 1]; } }
var st = Stack.from([1, 2, 3]);
same([st.top(), st.map(function (v) { return v * 2; }) instanceof Stack, st.filter(Boolean).top(), st.length, Array.isArray(st), st.slice(1).constructor === Stack, st.concat([4]).top(), Stack.of(1).top()], [3, true, 3, 3, true, true, 4, 1]);
same([Array.isArray(new Proxy([], {})), Array.isArray({ length: 0 }), Array.prototype.length, Array.isArray(Array.prototype), [,].length, [, ,].length, 0 in [,]], [true, false, 0, true, 1, 2, false]);

// Strings.
same(['abc'.at(-1), 'abc'.at(5), 'abc'.charAt(5), 'abc'.charCodeAt(5), 'a\u{1F600}b'.length, 'a\u{1F600}b'.codePointAt(1), 'a\u{1F600}b'.codePointAt(2), Array.from('a\u{1F600}b').length, String.fromCodePoint(0x1F600).length, String.fromCharCode(0x10041)], ['c', undefined, '', NaN, 4, 0x1F600, 0xDE00, 3, 2, 'A']);
throws(RangeError, function () { String.fromCodePoint(0x110000); });
throws(RangeError, function () { String.fromCodePoint(1.5); });
throws(RangeError, function () { 'a'.repeat(-1); });
throws(RangeError, function () { 'a'.repeat(Infinity); });
same(['abc'.padStart(6, '12'), 'abc'.padEnd(6, '12'), 'abc'.padStart(2), 'abc'.padEnd(5) + '|', 'abc'.padStart(5, ''), 'ab'.repeat(3), ''.repeat(5), 'a'.repeat(0)], ['121abc', 'abc121', 'abc', 'abc  |', 'abc', 'ababab', '', '']);
same(['abcdef'.slice(-3, -1), 'abcdef'.substring(4, 1), 'abcdef'.substring(-1, 2), 'abcdef'.substr(-3, 2), 'abcdef'.substr(2), 'abcdef'.slice(4, 1), 'abc'.substring(NaN, 1)], ['de', 'bcd', 'ab', 'de', 'cdef', '', 'a']);
same(['a-b-c'.split('-'), 'a-b-c'.split('-', 2), 'abc'.split(''), 'abc'.split(), ''.split(''), ''.split('x'), 'a1b2c'.split(/\d/), 'a1b2c'.split(/(\d)/), 'abc'.split('', 0), 'A<B>C'.split(/<(\/)?([^<>]+)>/)], [['a', 'b', 'c'], ['a', 'b'], ['a', 'b', 'c'], ['abc'], [], [''], ['a', 'b', 'c'], ['a', '1', 'b', '2', 'c'], [], ['A', undefined, 'B', 'C']]);
same(['aaa'.replace('a', 'b'), 'aaa'.replaceAll('a', 'b'), 'abc'.replace('b', '[$&$`$\'$$]'), 'abc'.replace(/(b)/, '$1$1$2'), 'abc'.replace(/(?<x>b)/, '<$<x>>'), 'abc'.replace('b', function (m, i, all) { return m + i + all; }), 'aXbX'.replaceAll('X', function (m, i) { return i; }), 'abc'.replaceAll('', '-')], ['baa', 'bbb', 'a[bac$]c', 'abb$2c', 'a<b>c', 'ab1abcc', 'a1b3', '-a-b-c-']);
throws(TypeError, function () { 'a'.replaceAll(/a/, 'b'); });
throws(TypeError, function () { 'a'.startsWith(/a/); });
throws(TypeError, function () { 'a'.includes(/a/); });
same(['abc'.startsWith('bc', 1), 'abc'.endsWith('ab', 2), 'abc'.includes('c', 3), 'abc'.indexOf('', 9), 'abc'.lastIndexOf('c', -5), 'abc'.lastIndexOf(''), 'aXa'.search(/X/), 'abc'.search('z'), 'abc'.localeCompare('abd') < 0, 'a'.localeCompare('a')], [true, true, false, 3, -1, 3, 1, -1, true, 0]);
same(['  \t\n\u00a0\ufeffx\u2028 '.trim(), ' x '.trimStart(), ' x '.trimEnd(), '\u180ex'.trim().length, 'İ'.toLowerCase().length, 'ß'.toUpperCase(), 'ΑΣ'.toLowerCase(), 'ǆ'.toUpperCase(), '\u1e9e'.toLowerCase()], ['x', 'x ', ' x', 2, 2, 'SS', 'ας', 'Ǆ', 'ß']);
same(['\u0041\u030a'.normalize(), '\u00c5'.normalize('NFD').length, '\ufb01'.normalize('NFKC'), 'a\ud800'.isWellFormed(), 'a\ud800b'.toWellFormed(), 'ab'.isWellFormed()], ['\u00c5', 2, 'fi', false, 'a\ufffdb', true]);
throws(RangeError, function () { 'a'.normalize('NFX'); });
same([String.raw`a\n${1}b`, String.raw({ raw: ['x', 'y', 'z'] }, 1, 2, 3), String(Symbol('d')), String(null), String(-0), `${[1, 2]}`, 'abc'[1], 'abc'[5], Object('ab').length, Object.keys('ab'), 'x'.anchor('a"b'), 'x'.bold()], ['a\\n1b', 'x1y2z', 'Symbol(d)', 'null', '0', '1,2', 'b', undefined, 2, ['0', '1'], '<a name="a&quot;b">x</a>', '<b>x</b>']);
throws(TypeError, function () { '' + Symbol(); });
throws(TypeError, function () { String.prototype.trim.call(null); });
same([Array.from('ab'.matchAll(/./g)).map(function (m) { return m[0] + m.index; }), 'a1b22'.match(/\d+/g), 'abc'.match(/z/g), 'abc'.match(/(?<first>a)(b)?/).groups.first, 'abc'.match(/b/).index, 'abc'.match(/b/).input], [['a0', 'b1'], ['1', '22'], null, 'a', 1, 'abc']);
throws(TypeError, function () { 'a'.matchAll(/a/); });

// Numbers as text and back.
same([(255).toString(16), (-255).toString(2), (0.5).toString(2), (1e21).toString(), (1e-7).toString(), (123.456).toFixed(1), (0.000001).toFixed(7), (1.005).toFixed(2), (1e21).toFixed(2), (-1.5).toFixed(0), (0).toFixed(2), (2.5).toFixed(0), (1.45).toFixed(1)], ['ff', '-11111111', '0.1', '1e+21', '1e-7', '123.5', '0.0000010', '1.00', '1e+21', '-2', '0.00', '3', '1.4']);
same([(123.456).toPrecision(4), (0.00001).toPrecision(1), (123456).toPrecision(2), (1.5).toPrecision(), (123.456).toExponential(2), (0).toExponential(), (1e21).toPrecision(3), (-1.25).toExponential(1), (35).toString(36), (0.1).toString(3).slice(0, 8)], ['123.5', '0.00001', '1.2e+5', '1.5', '1.23e+2', '0e+0', '1.00e+21', '-1.3e+0', 'z', '0.002200']);
throws(RangeError, function () { (1).toString(1); });
throws(RangeError, function () { (1).toString(37); });
throws(RangeError, function () { (1).toFixed(101); });
throws(RangeError, function () { (1).toPrecision(0); });
throws(TypeError, function () { Number.prototype.toString.call('1'); });
same([parseInt('0x1f'), parseInt('1f', 16), parseInt('  -42px'), parseInt(''), parseInt('z', 36), parseInt('10', 2), parseInt('10', 1), parseInt('10', 37), parseInt('0b11'), parseInt('9', 8), parseInt('1e3'), parseInt(null, 36), parseInt('-0')], [31, 31, -42, NaN, 35, 2, NaN, NaN, 0, NaN, 1, 1112745, -0]);
same([parseFloat('3.14abc'), parseFloat('.5'), parseFloat('-.5e-2x'), parseFloat('Infinityx'), parseFloat('0x10'), parseFloat('e5'), parseFloat('1e'), parseFloat('  +1.'), parseFloat('-0')], [3.14, 0.5, -0.005, Infinity, 0, NaN, 1, 1, -0]);
same([Number(''), Number(' 12 '), Number('1_0'), Number('0b101'), Number('0o17'), Number('0x1F'), Number('-0x1'), Number('1e3'), Number('.'), Number('Infinity'), Number('infinity'), Number(null), Number(undefined), Number([5]), Number([1, 2]), Number({}), Number(true), Number('1n'), Number(10n), Number(new Date(5))], [0, 12, NaN, 5, 15, 31, NaN, 1000, NaN, Infinity, NaN, 0, NaN, 5, NaN, NaN, 1, NaN, 10, 5]);
same([Number.isInteger(5.0), Number.isInteger('5'), Number.isSafeInteger(2 ** 53), Number.isSafeInteger(2 ** 53 - 1), Number.isNaN('x'), isNaN('x'), Number.isFinite('1'), isFinite('1'), Number.EPSILON === 2 ** -52, Number.MAX_SAFE_INTEGER, Number.MIN_VALUE > 0, 0.1 + 0.2 === 0.3, 9007199254740993 === 9007199254740992], [true, false, false, true, false, true, false, true, true, 9007199254740991, true, false, true]);
same([Math.round(2.5), Math.round(-2.5), Math.round(-0.4), Math.round(0.49999999999999994), Math.max(), Math.min(), Math.max(1, NaN), Math.max(-0, 0), Math.min(0, -0), Math.sign(-3), Math.sign(-0), Math.trunc(-1.9), Math.hypot(3, 4), Math.hypot(), Math.cbrt(-8), Math.clz32(1), Math.imul(0xffffffff, 5), Math.fround(5.5), Math.log2(8), Math.expm1(0), Math.atan2(0, -0) === Math.PI, 2 ** -1, (-2) ** 2, 7 % -3, -7 % 3, 5 / 0, -5 % 5], [3, -2, -0, 0, -Infinity, Infinity, NaN, 0, -0, -1, -0, -1, 5, 0, -2, 31, -5, 5.5, 3, 0, true, 0.5, 4, 1, -1, Infinity, -0]);
same([10n ** 20n, 7n / 2n, -7n / 2n, -7n % 3n, 2n ** 64n - 1n === 0xffffffffffffffffn, BigInt(2 ** 53) + 1n, BigInt('0x10'), BigInt(' 12 '), BigInt.asIntN(8, 255n), BigInt.asUintN(8, -1n), typeof 1n, 1n < 2, 2n == 2, 2n === 2, 1n + BigInt(true), (255n).toString(16), -(-5n), 5n >> 1n, -5n >> 1n, 1n << 70n, ~5n, 6n & 3n, 6n | 3n, 6n ^ 3n, 0n ? 1 : 2, BigInt.asIntN(64, 2n ** 63n)], [100000000000000000000n, 3n, -3n, -1n, true, 9007199254740993n, 16n, 12n, -1n, 255n, 'bigint', true, true, false, 2n, 'ff', 5n, 2n, -3n, 1180591620717411303424n, -6n, 2n, 7n, 5n, 2, -(2n ** 63n)]);
throws(TypeError, function () { 1n + 1; });
throws(TypeError, function () { +1n; });
throws(RangeError, function () { 1n / 0n; });
throws(RangeError, function () { BigInt(1.5); });
throws(SyntaxError, function () { BigInt('1.5'); });
throws(RangeError, function () { 2n ** -1n; });
throws(TypeError, function () { 1n >>> 0n; });
throws(TypeError, function () { Math.max(1n); });

// Dates, in the time everyone shares.
var d = new Date(Date.UTC(2024, 1, 29, 12, 30, 45, 123));
same([d.getTime(), d.toISOString(), d.toJSON(), d.getUTCDay(), d.getUTCFullYear(), d.getUTCMonth(), d.getUTCDate(), d.getUTCHours(), d.getUTCMinutes(), d.getUTCSeconds(), d.getUTCMilliseconds(), d.valueOf() === +d, d.toUTCString()], [1709209845123, '2024-02-29T12:30:45.123Z', '2024-02-29T12:30:45.123Z', 4, 2024, 1, 29, 12, 30, 45, 123, true, 'Thu, 29 Feb 2024 12:30:45 GMT']);
same([Date.UTC(1970, 0), Date.UTC(1970, 0, 1, 0, 0, 0, 1), Date.UTC(99, 0), Date.UTC(2024, 12), Date.UTC(2024, 0, 0), Date.UTC(2024, 1, 30), Date.UTC(2024), Date.UTC(), Date.UTC(2024, 0, 1, 24), Date.UTC(-1, 0) < Date.UTC(0, 0)], [0, 1, 915148800000, 1735689600000, 1703980800000, 1709251200000, 1704067200000, NaN, 1704153600000, true]);
same([Date.parse('2024-02-29'), Date.parse('2024-02-29T12:30:45Z'), Date.parse('2024-02-29T12:30:45.5+02:00'), Date.parse('2024'), Date.parse('2024-02'), Date.parse('2024-02-32T00:00:00Z'), Date.parse('2024-13-01'), Date.parse('nonsense'), Date.parse('+002024-02-29T00:00:00Z'), Date.parse('-000001-01-01T00:00:00Z'), Date.parse('Thu, 29 Feb 2024 12:30:45 GMT'), Date.parse('2024-02-29T24:00:00Z')], [1709164800000, 1709209845000, 1709202645500, 1704067200000, 1706745600000, NaN, NaN, NaN, 1709164800000, -62198755200000, 1709209845000, 1709251200000]);
var u = new Date(0);
same([u.setUTCFullYear(2000), u.setUTCMonth(11, 31), u.setUTCDate(32), u.toISOString(), u.setUTCHours(25, 61, 61, 1001), u.toISOString(), u.setUTCMinutes(0, 0, 0), u.setUTCSeconds(-1), u.setUTCMilliseconds(1000), u.toISOString(), u.setTime(8.64e15), u.setTime(8.64e15 + 1), u.getUTCFullYear(), u.setUTCFullYear(2000), u.toISOString()], [946684800000, 978220800000, 978307200000, '2001-01-01T00:00:00.000Z', 978400922001, '2001-01-02T02:02:02.001Z', 978400800000, 978400799000, 978400800000, '2001-01-02T02:00:00.000Z', 8.64e15, NaN, NaN, 946684800000, '2000-01-01T00:00:00.000Z']);
throws(RangeError, function () { new Date(NaN).toISOString(); });
same([new Date(NaN).getTime(), String(new Date(NaN)), new Date(NaN).toJSON(), new Date(8.64e15).toISOString(), new Date(-1).toISOString(), new Date(-62198755200000).toISOString(), new Date(253402300800000).toISOString(), new Date('2024-02-29T12:00:00Z').getTime(), new Date(new Date(5)).getTime(), new Date(2024, 0).getMonth(), new Date(99, 0).getFullYear(), new Date(1.9).getTime(), new Date(-1.9).getTime(), typeof Date(), typeof Date.now(), new Date(2020, 5, 15, 10).getHours(), new Date(true).getTime(), new Date(null).getTime(), new Date(undefined).getTime(), new Date('5').getTime() === new Date(5).getTime()], [NaN, 'Invalid Date', null, '+275760-09-13T00:00:00.000Z', '1969-12-31T23:59:59.999Z', '-000001-01-01T00:00:00.000Z', '+010000-01-01T00:00:00.000Z', 1709208000000, 5, 0, 1999, 1, -1, 'string', 'number', 10, 1, 0, NaN, false]);
// A date's local parts go with its offset from the shared time, and its text can be read back.
var loc = new Date(2024, 6, 4, 5, 6, 7, 8);
same([loc.getFullYear(), loc.getMonth(), loc.getDate(), loc.getDay(), loc.getHours(), loc.getMinutes(), loc.getSeconds(), loc.getMilliseconds(), loc.getTime() - Date.UTC(2024, 6, 4, 5, 6, 7, 8) === loc.getTimezoneOffset() * 60000, Date.parse(loc.toString()) === loc.getTime() - 8, Date.parse(loc.toUTCString()) === loc.getTime() - 8, Date.parse(loc.toISOString()) === loc.getTime(), /^Thu Jul 04 2024 05:06:07 GMT[+-]\d{4}/.test(loc.toString()), loc.toDateString(), /^05:06:07 GMT[+-]\d{4}/.test(loc.toTimeString())], [2024, 6, 4, 4, 5, 6, 7, 8, true, true, true, true, true, 'Thu Jul 04 2024', true]);
same([loc.setFullYear(2025, 0, 31) && loc.getMonth(), (loc.setMonth(1), loc.getMonth()), loc.getDate(), (loc.setDate(0), loc.getDate()), loc.getMonth(), (loc.setHours(0, 0, 0, 0), loc.getHours()), loc.getYear(), (loc.setYear(99), loc.getFullYear())], [0, 2, 3, 28, 1, 0, 125, 1999]);
same([new Date(5)[Symbol.toPrimitive]('number'), new Date(5)[Symbol.toPrimitive]('default') === new Date(5).toString(), new Date(5) + 1 === new Date(5).toString() + '1', new Date(5) - 1, new Date(5) < new Date(6), JSON.stringify({ d: new Date(0) }), Object.prototype.toString.call(new Date())], [5, true, true, 4, true, '{"d":"1970-01-01T00:00:00.000Z"}', '[object Date]']);
throws(TypeError, function () { Date.prototype.getTime.call({}); });
throws(TypeError, function () { new Date(5)[Symbol.toPrimitive]('other'); });

// Objects and their properties.
var o = Object.defineProperties({}, { hidden: { value: 1 }, shown: { value: 2, enumerable: true, writable: true, configurable: true }, got: { get: function () { return 3; }, enumerable: true, configurable: true } });
same([Object.keys(o), Object.getOwnPropertyNames(o), Object.entries(o), JSON.stringify(o), Object.getOwnPropertyDescriptor(o, 'hidden'), typeof Object.getOwnPropertyDescriptor(o, 'got').get, Object.getOwnPropertyDescriptor(o, 'got').set, Object.getOwnPropertyDescriptor(o, 'none')], [['shown', 'got'], ['hidden', 'shown', 'got'], [['shown', 2], ['got', 3]], '{"shown":2,"got":3}', { value: 1, writable: false, enumerable: false, configurable: false }, 'function', undefined, undefined]);
o.hidden = 5; o.got = 5; same([o.hidden, o.got, delete o.hidden, delete o.shown, 'shown' in o, (function () { 'use strict'; try { o.hidden = 5; } catch (e) { return e instanceof TypeError; } })(), (function () { 'use strict'; try { delete o.hidden; } catch (e) { return e instanceof TypeError; } })(), (function () { 'use strict'; try { o.got = 1; } catch (e) { return e instanceof TypeError; } })()], [1, 3, false, true, false, true, true, true]);
throws(TypeError, function () { Object.defineProperty(o, 'hidden', { value: 2 }); });
throws(TypeError, function () { Object.defineProperty(o, 'hidden', { enumerable: true }); });
throws(TypeError, function () { Object.defineProperty({}, 'x', { get: function () {}, value: 1 }); });
throws(TypeError, function () { Object.defineProperty({}, 'x', { get: 5 }); });
throws(TypeError, function () { Object.defineProperty(1, 'x', {}); });
same([Object.defineProperty(o, 'hidden', { value: 1 }) === o, Reflect.defineProperty(o, 'hidden', { value: 2 }), Reflect.defineProperty(o, 'hidden', { writable: false })], [true, false, true]);
// Keys come whole numbers first in rising order, then names as they were made, then symbols.
// (Not checked here: whole numbers from 2^31 to 2^32 - 2 are array indices too, and are wrongly kept among the names.)
var sym = Symbol('s'), k = { b: 1, 2: 1, a: 1, 1: 1, [sym]: 1, '-1': 1, '01': 1, 4294967295: 1, 2147483647: 1 };
same([Reflect.ownKeys(k), Object.keys(k).length, Object.getOwnPropertySymbols(k), Object.assign({}, k)[sym], JSON.stringify({ b: 1, 1: 2 }), Object.entries({ b: 1, 1: 2 })[0]], [['1', '2', '2147483647', 'b', 'a', '-1', '01', '4294967295', sym], 8, [sym], 1, '{"1":2,"b":1}', ['1', 2]]);
var fr = Object.freeze({ a: 1, in: { b: 1 } }), se = Object.seal({ a: 1 }), pe = Object.preventExtensions({ a: 1 });
fr.a = 2; fr.c = 3; fr.in.b = 2; delete fr.a; se.a = 2; se.b = 3; delete se.a; pe.a = 2; pe.b = 3; delete pe.a;
same([fr, se, pe, Object.isFrozen(fr), Object.isSealed(fr), Object.isExtensible(fr), Object.isFrozen(se), Object.isSealed(se), Object.isSealed(pe), Object.isExtensible(pe), Object.isFrozen(1), Object.isFrozen({}), Object.isFrozen(Object.preventExtensions({})), Object.freeze(1), Reflect.preventExtensions(fr), Reflect.setPrototypeOf(fr, {}), Reflect.setPrototypeOf(fr, Object.prototype)], [{ a: 1, in: { b: 2 } }, { a: 2 }, {}, true, true, false, false, true, true, false, true, false, true, 1, true, false, true]);
throws(TypeError, function () { Object.setPrototypeOf(fr, {}); });
throws(TypeError, function () { Object.defineProperty(fr, 'z', { value: 1 }); });
throws(TypeError, function () { var x = {}, y = Object.create(x); Object.setPrototypeOf(x, y); });
throws(TypeError, function () { Object.setPrototypeOf(undefined, {}); });
throws(TypeError, function () { Object.create(1); });
throws(TypeError, function () { Object.fromEntries([1]); });
same([Object.getPrototypeOf(Object.create(null)), Object.setPrototypeOf(1, null), Object.getPrototypeOf('x') === String.prototype, Object.create({ a: 1 }, { b: { value: 2, enumerable: true } }), Object.fromEntries(new Map([['a', 1]])), Object.fromEntries([['a', 1], ['a', 2]]), Object.assign({ a: 1 }, null, 'xy', { a: 2 }, [9]), Object.entries('ab'), Object.values({ a: 1, b: 2 }), Object.hasOwn({ a: 1 }, 'a'), Object.hasOwn({}, 'toString'), ({}).hasOwnProperty.call('ab', 'length'), Object.is(NaN, NaN), Object.is(0, -0), Object.keys(1), Object.getOwnPropertyNames('ab')], [null, 1, true, { b: 2 }, { a: 1 }, { a: 2 }, { 0: 9, 1: 'y', a: 2 }, [['0', 'a'], ['1', 'b']], [1, 2], true, false, true, true, false, [], ['0', '1', 'length']]);
// Assigning calls setters on the way; an inherited one that cannot be written stops it.
var hits = [], base = { set x(v) { hits.push(v); }, get y() { return 1; } }, kid = Object.create(base); kid.x = 5; kid.y = 6;
var ro = Object.create(Object.freeze({ z: 1 })); ro.z = 2;
same([hits, Object.keys(kid), kid.y, ro.z, Object.keys(ro), Object.assign(Object.create(base), { x: 7 }) && hits, { __proto__: base }.y, Object.keys({ __proto__: null, a: 1 }), { ['__proto__']: 1 }.__proto__, Object.getPrototypeOf({ __proto__: 5 }) === Object.prototype], [[5, 7], [], 1, 1, [], [5, 7], 1, ['a'], 1, true]);
same([Object.prototype.toString.call(null), Object.prototype.toString.call(undefined), Object.prototype.toString.call([]), Object.prototype.toString.call(function () {}), Object.prototype.toString.call(1), Object.prototype.toString.call(/x/), Object.prototype.toString.call(new Error()), Object.prototype.toString.call((function () { return arguments; })()), Object.prototype.toString.call({ [Symbol.toStringTag]: 'Mine' }), Object.prototype.toString.call(Symbol()), Object.prototype.toString.call(1n), Object.prototype.toString.call(JSON), Object.prototype.toString.call(Math), Object.prototype.toString.call(function* () {}), Object.prototype.toString.call(Promise.resolve())], ['[object Null]', '[object Undefined]', '[object Array]', '[object Function]', '[object Number]', '[object RegExp]', '[object Error]', '[object Arguments]', '[object Mine]', '[object Symbol]', '[object BigInt]', '[object JSON]', '[object Math]', '[object GeneratorFunction]', '[object Promise]']);
// Turning objects into plain values.
var prim = { valueOf: function () { return 2; }, toString: function () { return 'two'; } }, only = { toString: function () { return '7'; } }, hint = { [Symbol.toPrimitive]: function (h) { return h; } };
same([prim + 1, `${prim}`, prim * 2, prim == 2, prim == 'two', only * 2, only + 1, +hint, `${hint}`, hint + '', [prim] + '', [] + {}, [] + [], [1] == 1, null == 0, null >= 0, undefined == null, NaN != NaN, '1' == 1, true == '1', '' == 0, [] == false, ({}) == '[object Object]', null + 1, undefined + 1, '5' - 2, '5' + 2, true + true, [2] * [3]], [3, 'two', 4, true, false, 14, '71', NaN, 'string', 'default', 'two', '[object Object]', '', true, false, true, true, true, true, true, true, true, true, 1, NaN, 3, '52', 2, 6]);
throws(TypeError, function () { ({ valueOf: function () { return {}; }, toString: function () { return {}; } }) + 1; });
throws(TypeError, function () { ({ [Symbol.toPrimitive]: function () { return {}; } }) + 1; });
throws(TypeError, function () { Symbol() + 1; });
// Symbols.
same([Symbol('a').toString(), Symbol('a').description, Symbol().description, Symbol.for('k') === Symbol.for('k'), Symbol('k') === Symbol('k'), Symbol.keyFor(Symbol.for('k')), Symbol.keyFor(Symbol('k')), typeof Symbol.iterator, Symbol.iterator.description, Object(Symbol.iterator) == Symbol.iterator, typeof Object(Symbol()), Symbol.keyFor(Symbol.iterator)], ['Symbol(a)', 'a', undefined, true, false, 'k', undefined, 'symbol', 'Symbol.iterator', true, 'object', undefined]);
throws(TypeError, function () { new Symbol(); });
throws(TypeError, function () { Symbol.keyFor('x'); });

// Proxies: every trap, and the rules a trap may not break.
var log = [], target = { a: 1 }, all = {};
['get', 'set', 'has', 'deleteProperty', 'ownKeys', 'getOwnPropertyDescriptor', 'defineProperty', 'getPrototypeOf', 'setPrototypeOf', 'isExtensible', 'preventExtensions'].forEach(function (n) { all[n] = function () { log.push(n); return Reflect[n].apply(null, arguments); }; });
var p = new Proxy(target, all);
p.a; p.b = 2; 'a' in p; delete p.b; Object.keys(p); Object.getOwnPropertyDescriptor(p, 'a'); Object.defineProperty(p, 'c', { value: 1 }); Object.getPrototypeOf(p); Object.setPrototypeOf(p, null); Object.isExtensible(p); Object.preventExtensions(p);
same(log, ['get', 'set', 'getOwnPropertyDescriptor', 'defineProperty', 'has', 'deleteProperty', 'ownKeys', 'getOwnPropertyDescriptor', 'getOwnPropertyDescriptor', 'defineProperty', 'getPrototypeOf', 'setPrototypeOf', 'isExtensible', 'preventExtensions']);
var fp = new Proxy(function (a, b) { return a + b; }, { apply: function (t, self, args) { return t.apply(self, args) * 10; }, construct: function (t, args) { return { made: args.length }; } });
same([fp(1, 2), new fp(1, 2, 3), typeof fp, typeof new Proxy({}, {}), fp.call(null, 2, 2), Reflect.apply(fp, null, [1, 1]), Reflect.construct(fp, [1])], [30, { made: 3 }, 'function', 'object', 40, 20, { made: 1 }]);
throws(TypeError, function () { new Proxy({}, {})(); });
throws(TypeError, function () { new Proxy(1, {}); });
throws(TypeError, function () { new Proxy({}, 1); });
throws(TypeError, function () { Proxy({}, {}); });
throws(TypeError, function () { new (new Proxy(function () {}, { construct: function () { return 1; } }))(); });
var fixed = Object.freeze({ a: 1 }), sealed = Object.preventExtensions({ a: 1 });
throws(TypeError, function () { new Proxy(fixed, { get: function () { return 2; } }).a; });
throws(TypeError, function () { new Proxy(fixed, { has: function () { return false; } }).hasOwnProperty; 'a' in new Proxy(fixed, { has: function () { return false; } }); });
throws(TypeError, function () { delete new Proxy(fixed, { deleteProperty: function () { return true; } }).a; });
throws(TypeError, function () { Object.keys(new Proxy(sealed, { ownKeys: function () { return ['a', 'b']; } })); });
throws(TypeError, function () { Object.keys(new Proxy(sealed, { ownKeys: function () { return []; } })); });
throws(TypeError, function () { Object.keys(new Proxy({}, { ownKeys: function () { return ['a', 'a']; } })); });
throws(TypeError, function () { Object.keys(new Proxy({}, { ownKeys: function () { return [1]; } })); });
throws(TypeError, function () { Object.getPrototypeOf(new Proxy(sealed, { getPrototypeOf: function () { return null; } })); });
throws(TypeError, function () { Object.isExtensible(new Proxy({}, { isExtensible: function () { return false; } })); });
throws(TypeError, function () { Object.preventExtensions(new Proxy({}, { preventExtensions: function () { return true; } })); });
throws(TypeError, function () { Object.getOwnPropertyDescriptor(new Proxy(fixed, { getOwnPropertyDescriptor: function () { return undefined; } }), 'a'); });
throws(TypeError, function () { Object.defineProperty(new Proxy(sealed, { defineProperty: function () { return true; } }), 'n', { value: 1 }); });
throws(TypeError, function () { 'use strict'; new Proxy({}, { set: function () { return false; } }).x = 1; });
throws(TypeError, function () { new Proxy(fixed, { set: function () { return true; } }).a = 2; });
var rv = Proxy.revocable({ a: 1 }, {}); same([rv.proxy.a, rv.revoke(), rv.revoke(), typeof rv.proxy], [1, undefined, undefined, 'object']);
throws(TypeError, function () { rv.proxy.a; });
throws(TypeError, function () { Object.keys(rv.proxy); });
throws(TypeError, function () { new Proxy({}, { get: 5 }).a; });
// Without traps a proxy is its target, and what the target inherits from a proxy asks the proxy.
var plain = new Proxy([1, 2], {}); plain.push(3);
var asks = [], heir = Object.create(new Proxy({}, { get: function (t, k, r) { asks.push(k); return r === heir; }, has: function (t, k) { asks.push('has ' + String(k)); return k === 'yes'; }, set: function (t, k, v, r) { asks.push('set ' + k); return Reflect.set(t, k, v, r); } }));
same([plain.length, JSON.stringify(plain), Array.isArray(plain), heir.q, 'yes' in heir, 'no' in heir, (heir.w = 1, Object.keys(heir)), asks, JSON.stringify(new Proxy({ a: [1] }, {})), Object.keys(new Proxy({ b: 1, a: 2 }, { ownKeys: function () { return ['a', 'b', 'c']; } }))], [3, '[1,2,3]', true, true, true, false, ['w'], ['q', 'has yes', 'has no', 'set w'], '{"a":[1]}', ['a', 'b']]);
same([Reflect.has({ a: 1 }, 'a'), Reflect.ownKeys([1]), Reflect.get({ get x() { 'use strict'; return this; } }, 'x', 5), Reflect.set({}, 'x', 1, Object.freeze({})), Reflect.getOwnPropertyDescriptor({ a: 1 }, 'a').value, Reflect.isExtensible({}), Reflect.construct(function () { return new.target; }, [], Array) === Array, Reflect.construct(Date, [5]).getTime(), Reflect.apply(Math.max, null, [1, 3]), Reflect.getPrototypeOf([]) === Array.prototype, Reflect[Symbol.toStringTag]], [true, ['0', 'length'], 5, false, 1, true, true, 5, 3, true, 'Reflect']);
throws(TypeError, function () { Reflect.has(1, 'a'); });
throws(TypeError, function () { Reflect.construct(function () {}, [], 1); });
throws(TypeError, function () { Reflect.apply(1); });
throws(TypeError, function () { Reflect.construct(Math.max, []); });

// Iterators and their helpers.
function* upto(n) { for (var i = 1; i <= n; i++) yield i; }
same([upto(5).map(function (v) { return v * 2; }).toArray(), upto(5).filter(function (v) { return v % 2; }).toArray(), upto(5).take(2).toArray(), upto(5).drop(3).toArray(), upto(3).flatMap(function (v) { return [v, v]; }).toArray(), upto(4).reduce(function (x, y) { return x + y; }), upto(4).reduce(function (x, y) { return x + y; }, 10), upto(3).some(function (v) { return v > 2; }), upto(3).every(function (v) { return v > 2; }), upto(5).find(function (v) { return v > 3; }), upto(0).find(Boolean), upto(0).toArray()], [[2, 4, 6, 8, 10], [1, 3, 5], [1, 2], [4, 5], [1, 1, 2, 2, 3, 3], 10, 20, true, false, 4, undefined, []]);
var each = []; upto(2).forEach(function (v, i) { each.push(v + ':' + i); }); same(each, ['1:0', '2:1']);
same([upto(3).map(function (v, i) { return i; }).toArray(), upto(9).filter(function (v) { return v % 3 == 0; }).map(String).take(2).toArray(), upto(3).drop(5).toArray(), upto(3).take(0).toArray(), typeof Iterator, upto(1) instanceof Iterator, [][Symbol.iterator]() instanceof Iterator, Iterator.prototype[Symbol.iterator].call(5), Object.prototype.toString.call(upto(1).map(String)), Iterator.prototype[Symbol.toStringTag]], [[0, 1, 2], ['3', '6'], [], [], 'function', true, true, 5, '[object Iterator Helper]', 'Iterator']);
throws(TypeError, function () { upto(0).reduce(function () {}); });
throws(RangeError, function () { upto(1).take(-1); });
throws(RangeError, function () { upto(1).drop(NaN); });
throws(TypeError, function () { upto(1).map(1); });
throws(TypeError, function () { upto(1).flatMap(function (v) { return v; }).toArray(); });
throws(TypeError, function () { new Iterator(); });
// They take only what they need, and tell the source when they stop early.
var pulled = 0, shut = 0, source = { next: function () { pulled++; return { value: pulled, done: false }; }, return: function () { shut++; return {}; }, __proto__: Iterator.prototype };
same([source.take(2).toArray(), pulled, shut, source.find(function (v) { return v == 5; }), pulled, shut, source.some(function (v) { return v > 0; }), shut, source.map(String).return(), shut], [[1, 2], 2, 1, 5, 5, 2, true, 3, { value: undefined, done: true }, 4]);
var lazy = source.map(function (v) { return -v; }); pulled = 0; same([pulled, lazy.next(), pulled, lazy.return(), shut, lazy.next()], [0, { value: -1, done: false }, 1, { value: undefined, done: true }, 5, { value: undefined, done: true }]);
same([Iterator.from([1, 2]).toArray(), Iterator.from({ next: function () { return { done: true }; } }).toArray(), Iterator.from('ab').map(function (c) { return c + c; }).toArray(), Iterator.from(upto(2)).toArray(), typeof Iterator.from({ next: function () {} }).map], [[1, 2], [], ['aa', 'bb'], [1, 2], 'function']);
throws(TypeError, function () { Iterator.from(5); });
class Evens extends Iterator { constructor() { super(); this.n = 0; } next() { this.n += 2; return { value: this.n, done: false }; } }
same([new Evens().take(3).toArray(), new Evens().drop(1).map(function (v) { return v / 2; }).take(2).toArray(), [...new Evens().take(2)]], [[2, 4, 6], [2, 3], [2, 4]]);
// Generators, taken by hand.
function* talk() { try { var x = yield 1; var y = yield x + 1; return x + y; } finally { each.push('closed'); } }
var g = talk(); same([g.next('lost'), g.next(10), g.next(5), g.next(), each.pop()], [{ value: 1, done: false }, { value: 11, done: false }, { value: 15, done: true }, { value: undefined, done: true }, 'closed']);
g = talk(); same([g.next(), g.return(7), g.next(), each.pop(), talk().return(3), each.length], [{ value: 1, done: false }, { value: 7, done: true }, { value: undefined, done: true }, 'closed', { value: 3, done: true }, 2]);
g = talk(); g.next(); throws(RangeError, function () { g.throw(new RangeError('out')); }); same([g.next(), each.pop()], [{ value: undefined, done: true }, 'closed']);
function* inner() { try { yield 'a'; yield 'b'; } finally { yield 'cleanup'; } }
function* outer() { var r = yield* inner(); yield 'after ' + r; yield* [1, 2]; return yield* (function* () { return 'r'; })(); }
// When the inner one yields while being closed, the next step goes on inside it, and what it then returns is the value of the yield*.
g = outer(); same([g.next().value, g.return('early'), g.next(), g.next()], ['a', { value: 'cleanup', done: false }, { value: 'after early', done: false }, { value: 1, done: false }]);
same([[...outer()], Array.from(outer()).length], [['a', 'b', 'cleanup', 'after undefined', 1, 2], 6]);
function* self() { yield g2.next; } var g2 = self(); g2 = (function* () { try { g2.next(); } catch (e) { yield e instanceof TypeError; } })(); same(g2.next().value, true);
// Taking values apart closes what was not finished.
var ends = 0, some = { [Symbol.iterator]: function () { var n = 0; return { next: function () { return { value: n++, done: false }; }, return: function () { ends++; return {}; } }; } };
var [p0, p1] = some; var [, , p2, ...none] = [1, 2, 3]; for (var q of some) { if (q == 2) break; }
same([p0, p1, p2, none, ends, (function () { for (var q of some) return q; })(), ends, (function () { try { for (var q of some) throw 1; } catch (e) { return e; } })(), ends, Math.max(...upto(4)), [...'ab', ...upto(2)], Array.from(some[Symbol.iterator]().constructor === Object ? [] : [])], [0, 1, 3, [], 2, 0, 3, 1, 4, 4, ['a', 'b', 1, 2], []]);
throws(TypeError, function () { var [x] = {}; });
throws(TypeError, function () { var [x] = null; });
throws(TypeError, function () { for (var x of { [Symbol.iterator]: function () { return 1; } }) ; });
throws(TypeError, function () { for (var x of { [Symbol.iterator]: function () { return { next: function () { return 1; } }; } }) ; });
