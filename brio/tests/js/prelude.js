// Every script starts with this: `same` compares, `throws` expects an error.
function text(v, deep) {
  if (typeof v === 'string') return JSON.stringify(v);
  if (typeof v === 'bigint') return v + 'n';
  if (typeof v === 'symbol') return v.toString();
  if (typeof v === 'function') return 'function ' + v.name;
  if (v === null || typeof v !== 'object') return Object.is(v, -0) ? '-0' : String(v);
  if (deep > 4) return '...';
  deep = (deep || 0) + 1;
  if (Array.isArray(v) || ArrayBuffer.isView(v) && !(v instanceof DataView)) {
    var l = [];
    for (var i = 0; i < v.length; i++) l.push(i in v ? text(v[i], deep) : 'hole');
    return '[' + l.join(', ') + ']';
  }
  if (v instanceof Map) return 'Map' + text(Array.from(v), deep);
  if (v instanceof Set) return 'Set' + text(Array.from(v), deep);
  if (v instanceof RegExp || v instanceof Error) return String(v);
  if (v instanceof Date) return 'Date ' + v.getTime();
  return '{' + Reflect.ownKeys(v).map(function (k) { return String(k) + ': ' + text(v[k], deep); }).join(', ') + '}';
}
var count = 0;
function same(got, want) {
  count++;
  var g = text(got), w = text(want);
  if (g !== w) throw new Error('check ' + count + ': got ' + g + ', not ' + w);
}
function throws(kind, f) {
  count++;
  try { f(); } catch (e) {
    if (e instanceof kind) return e.message;
    throw new Error('check ' + count + ': threw ' + e);
  }
  throw new Error('check ' + count + ': threw nothing');
}
