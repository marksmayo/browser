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

// Text that a match has to hold is looked for many characters at a time, in narrow and in wide strings;
// and what a match gives has its properties in the usual order.
{
  const out = [];
  for (const pad of ['a', '\u0161']) {
    for (const n of [0, 1, 7, 15, 16, 17, 31, 32, 33, 100]) {
      const s = pad.repeat(n) + 'needle' + pad.repeat(n % 5) + 'need' + pad.repeat(3);
      out.push(/needle/.exec(s).index, /n(ee)dle/.exec(s)[1], /d[a\u0161]*$/.exec(s).index, /x/.test(s), /needles/.test(s), s.search(/le/), s.replace(/e/g, '').length, s.split(/n/).length, /\u0161need/.test(s), (s.match(/ee/g) || []).length, /q|needle/.exec(s).index, /(?:need){2}/.test(s));
    }
  }
  const long = 'xy'.repeat(5000) + 'Z' + 'xy'.repeat(10);
  const a2 = [/Z/.exec(long).index, /yZx/.exec(long).index, long.replace(/y/g, '').length, /Zxyq/.test(long), long.lastIndexOf('Z'), /\u00e9/.test('a'.repeat(40) + '\u00e9'), /\u00e9b/.exec('\u00e8'.repeat(33) + '\u00e9b').index];
  const m = /(b)(?<name>c)?/.exec('abd'), g = /(?<y>\d{4})-(?<mo>\d\d)/.exec('on 2026-12-31');
  const a3 = [Object.getOwnPropertyNames(m), Object.keys(m), m.index, m.input, m.groups.name === undefined, m.length, Array.isArray(m), JSON.stringify(m)];
  const a4 = [g.index, g.input, g.groups.y, g.groups.mo, Object.keys(g.groups), Object.getOwnPropertyDescriptor(g, 'index'), /a/.exec('a').groups === undefined, 'a'.match(/a/).index, [...'aXbX'.matchAll(/X/g)].map((x) => x.index)];
  m.index = 9; m.extra = 1; delete m.input; const a5 = [m.index, m.extra, m.input === undefined, Object.keys(m)];
  same(JSON.stringify([out, a2, a3, a4, a5]), "[[0,\"ee\",9,false,false,4,8,3,false,2,0,false,1,\"ee\",11,false,false,5,10,3,false,2,1,false,7,\"ee\",18,false,false,11,17,3,false,2,7,false,15,\"ee\",24,false,false,19,23,3,false,2,15,false,16,\"ee\",26,false,false,20,25,3,false,2,16,false,17,\"ee\",28,false,false,21,27,3,false,2,17,false,31,\"ee\",41,false,false,35,40,3,false,2,31,false,32,\"ee\",43,false,false,36,42,3,false,2,32,false,33,\"ee\",45,false,false,37,44,3,false,2,33,false,100,\"ee\",109,false,false,104,108,3,false,2,100,false,0,\"ee\",9,false,false,4,8,3,false,2,0,false,1,\"ee\",11,false,false,5,10,3,true,2,1,false,7,\"ee\",18,false,false,11,17,3,true,2,7,false,15,\"ee\",24,false,false,19,23,3,true,2,15,false,16,\"ee\",26,false,false,20,25,3,true,2,16,false,17,\"ee\",28,false,false,21,27,3,true,2,17,false,31,\"ee\",41,false,false,35,40,3,true,2,31,false,32,\"ee\",43,false,false,36,42,3,true,2,32,false,33,\"ee\",45,false,false,37,44,3,true,2,33,false,100,\"ee\",109,false,false,104,108,3,true,2,100,false],[10000,9999,5011,false,10000,true,33],[[\"0\",\"1\",\"2\",\"length\",\"index\",\"input\",\"groups\"],[\"0\",\"1\",\"2\",\"index\",\"input\",\"groups\"],1,\"abd\",true,3,true,\"[\\\"b\\\",\\\"b\\\",null]\"],[3,\"on 2026-12-31\",\"2026\",\"12\",[\"y\",\"mo\"],{\"value\":3,\"writable\":true,\"enumerable\":true,\"configurable\":true},true,0,[1,3]],[9,1,true,[\"0\",\"1\",\"2\",\"index\",\"groups\",\"extra\"]]]");
}
