const m = (r, s) => { const x = r.exec(s); return x && [...x]; };
same([m(/a+?b*/, 'aabb'), m(/(a|ab)(c|bcd)(d*)/, 'abcd'), m(/(?:x)?(y)?z/, 'z'), m(/^\s*(\w+)\s*=\s*(.*?)\s*$/, '  key = some value  ')], [['a'], ['abcd', 'a', 'bcd', ''], ['z', undefined], ['  key = some value  ', 'key', 'some value']]);
same([m(/(?=(a+))a*b\1/, 'baaabac'), m(/(?!foo)...$/, 'foobar'), m(/(?<=\$)\d+/, 'a$42'), m(/(?<!\$)\b\d+/, '$42 17'), m(/(?<a>.)\k<a>/, 'xyzz')], [['aba', 'a'], ['bar'], ['42'], ['17'], ['zz', 'z']]);
same([m(/[^\d\s]{2,3}/, '12 abcd'), m(/\x41\u0042\cJ?/, 'AB'), m(/[\b\]]/, ']'), m(/a{0}b{2}/, 'abbb'), m(/[a-c-e]+/, 'x-ace'), m(/\bfoo\B/, 'foobar'), m(/()*/, 'x'), m(/(z)((a+)?(b+)?(c))*/, 'zaacbbbcac')], [['abc'], ['AB'], [']'], ['bb'], ['-ace'], ['foo'], ['', undefined], ['zaacbbbcac', 'z', 'ac', 'a', undefined, 'c']]);
same([m(/HELLO/i, 'say hello'), m(/^b/m, 'a\nb'), m(/a.c/s, 'a\nc'), m(/a.c/, 'a\nc'), m(/[ſK]/iu, 'S'), m(/\u{1F600}/u, '😀'), m(/^.$/u, '😀'), m(/^.$/, '😀'), m(/ä/i, 'Ä')], [['hello'], ['b'], ['a\nc'], null, ['S'], ['😀'], ['😀'], null, ['Ä']]);
same([m(/\p{Lu}\p{Script=Greek}/u, 'aBΩ'), m(/\P{L}+/u, 'ab12c'), m(/[\p{L}--[a-z]]/v, 'aB'), m(/[\w&&\d]+/v, 'ab12'), m(/^\p{Emoji_Keycap_Sequence}$/v, '1️⃣'), m(/[^\p{ASCII}]/u, 'aé')], [['BΩ'], ['12'], ['B'], ['12'], ['1️⃣'], ['é']]);
{
  const r = /o/g; r.test('foo'); same([r.lastIndex, r.exec('foo').index, r.exec('foo'), r.lastIndex], [2, 2, null, 0]); const y = /a/y; same([y.test('ba'), (y.lastIndex = 1, y.test('ba')), y.lastIndex], [false, true, 2]);
  same([/a/gimsuyd.flags, String(/a\/b/g), RegExp('/').source, RegExp('').source, new RegExp(/x/g, 'i').flags, RegExp.prototype.toString.call({ source: 's', flags: 'f' }), /(?<q>b)/d.exec('ab').indices.groups.q], ['dgimsuy', '/a\\/b/g', '\\/', '(?:)', 'i', '/s/f', [1, 2]]);
  for (const bad of ['(', '[', '*', 'a{2,1}', '\\', '(?<a>)(?<a>)']) throws(SyntaxError, () => new RegExp(bad)); throws(SyntaxError, () => new RegExp('\\p{Nope}', 'u')); throws(SyntaxError, () => new RegExp('a', 'gg')); same([m(/a{,5}/, 'a{,5}'), m(/]/, ']'), m(/\1(a)/, 'a'), m(/\8/, '8'), m(/(?<a>x)|(?<a>y)/, 'y')], [['a{,5}'], [']'], ['a', 'a'], ['8'], ['y', undefined, 'y']]);
  same([m(/(?i:a)b/, 'Ab'), m(/(?i:a)b/, 'AB'), m(/(?-i:a)b/i, 'aB')], [['Ab'], null, ['aB']]); 'xay'.replace(/a/, ''); same([RegExp['$`'], RegExp["$'"], RegExp.lastMatch], ['x', 'y', 'a']);
}
same([m(/(?:a*)*b/, 'aaaaaaaaaaaaaaaaaaaac'), m(/(\w+)\s\1/, 'the the'), m(/x*y+$/, 'xxyy'), m(/(a?)*?c/, 'aac'), m(/[^]/, '\n'), m(/[]/, 'a')], [null, ['the the', 'the'], ['xxyy'], ['aac', 'a'], ['\n'], null]);
same(['aaa'.lastIndexOf('a'), 'one two  three'.split(/\s+/, 2), 'ab'.split(/(?:)/u), 'test'.replace(/t/g, (x, at) => at), 'abc'.replace(/(?<z>b)/, (...a) => a.at(-1).z.toUpperCase())], [2, ['one', 'two'], ['a', 'b'], '0es3', 'aBc']);
same('x'.repeat(3000).replace(/x/g, 'yz').length, 6000); same(/^(?:.|\n)*$/.test('q'.repeat(20000)), true); same(RegExp.escape('a.b'), '\\x61\\.b');
class R extends RegExp { exec(s) { const r = super.exec(s); if (r) r[0] = r[0].toUpperCase(); return r; } } same('abc'.replace(new R('b'), '[$&]'), 'a[B]c');
