"""Random programs, run by the interpreter alone, with hot functions compiled, and with everything
compiled: all three must print the same.

    python brio/tools/fuzz.py path/to/brio [how many] [first seed] [folder for those that differ]

A program is made from its seed only, so a number is enough to get it back.
"""
import concurrent.futures, os, random, subprocess, sys, tempfile

VALUES = ['0', '-0', '1', '-1', '2', '3', '7', '31', '32', '255', '0.5', '-1.5', '1e10', '2147483647', '-2147483648',
          '4294967295', '1e308', 'NaN', 'Infinity', '-Infinity', 'null', 'undefined', 'true', 'false', '""', '"a"', '"12"',
          '"length"', '"xyz"', '[]', '[1, 2.5, , "q"]', '{}', '{ a: 1, b: 2 }', '{ b: "s", a: 0.1 }', '10n']
NUMBERS = VALUES[:20]
BINARY = ['+', '-', '*', '/', '%', '&', '|', '^', '<<', '>>', '>>>', '<', '<=', '>', '>=', '==', '!=', '===', '!==', '+', '-', '*', '|', '<']
NAMES = ['a', 'b', 'c', 'length', '0', '1']


class Maker:
    def __init__(self, seed):
        self.r = random.Random(seed)
        self.n = 0
        self.funcs = []

    def new(self, p):
        self.n += 1
        return f'{p}{self.n}'

    def pick(self, l):
        return self.r.choice(l)

    def expr(self, vars, d):
        r = self.r.random()
        if d <= 0 or r < 0.12:
            return self.pick(vars) if self.r.random() < 0.75 else '(' + self.pick(VALUES) + ')'
        e = lambda: self.expr(vars, d - 1)
        if r < 0.42:
            return f'({e()} {self.pick(BINARY)} {e()})'
        if r < 0.48:
            return f'({self.pick(["-", "+", "!", "~", "typeof ", "void "])}{e()})'
        if r < 0.54:
            return f'({e()} {self.pick(["&&", "||", "??"])} {e()})'
        if r < 0.58:
            return f'({e()} ? {e()} : {e()})'
        if r < 0.64:
            return f'arr[{e()} & 15]'
        if r < 0.67:
            return f'{self.pick(["ints", "bytes", "floats", "singles", "clamped"])}[{e()} & 15]'
        if r < 0.73:
            return f'obj.{self.pick(NAMES[:3])}'
        if r < 0.76:
            return f'({e()})?.{self.pick(NAMES[:4])}'
        if r < 0.79:
            return f'pick({self.pick(vars)}, {e()})'
        if r < 0.87 and self.funcs:
            f, n = self.pick(self.funcs)
            return f'{f}({", ".join(e() for _ in range(max(0, n + self.pick([-1, 0, 0, 0, 1]))))})'
        if r < 0.90:
            return f'new Point({e()}, {e()}).{self.pick(["sum()", "x", "both", "twice(2)"])}'
        if r < 0.93:
            return f'Math.{self.pick(["max", "min", "imul", "pow"])}({e()}, {e()})'
        if r < 0.96:
            return f'Math.{self.pick(["floor", "abs", "sqrt", "round", "ceil", "trunc", "fround", "clz32"])}({e()})'
        if r < 0.98:
            return f'`${{{self.pick(vars)}}}|${{{e()}}}`'
        return f'((x) => x {self.pick(BINARY)} {self.pick(vars)})({e()})'

    def assign(self, vars, own):
        r, e = self.r.random(), lambda d=2: self.expr(vars, d)
        op = self.pick(['=', '=', '+=', '-=', '*=', '|=', '&=', '^=', '>>=', '<<=', '>>>=', '%='])
        if r < 0.45:
            return f'{self.pick(own)} {op} {e(3)};'
        if r < 0.55:
            return f'{self.pick(own)}{self.pick(["++", "--"])};'
        if r < 0.70:
            return f'arr[{e(1)} & 15] {op} {e()};'
        if r < 0.80:
            return f'{self.pick(["ints", "bytes", "floats", "singles", "clamped"])}[{e(1)} & 15] {op} num({e()});'
        if r < 0.92:
            return f'obj.{self.pick(NAMES[:3])} {op} {e()};'
        if r < 0.95:
            return f'glob = {e()};'
        return f'note({e()});'

    def block(self, vars, own, d, loop=False):
        return ' '.join(self.stmt(vars, own, d, loop) for _ in range(self.r.randint(1, 4)))

    def stmt(self, vars, own, d, loop):
        r = self.r.random()
        if d <= 0 or r < 0.55:
            return self.assign(vars, own)
        inner = lambda l=loop: '{ ' + self.block(vars, own, d - 1, l) + ' }'
        if r < 0.70:
            return f'if ({self.expr(vars, 2)}) {inner()}' + (f' else {inner()}' if self.r.random() < 0.5 else '')
        if r < 0.82:
            i = self.new('i')
            body = self.block(vars + [i], own, d - 1, True)
            keep = f' keep.push(() => {i});' if self.r.random() < 0.15 else ''
            return f'for (let {i} = 0; {i} < {self.pick([3, 9, 40])}; {i}++) {{ if (--fuel < 0) break; {body}{keep} }}'
        if r < 0.85:
            i = self.new('v')
            return f'for (const {i} of {self.pick(["arr", "ints", "Object.keys(obj)", "gen(4)", "[1, 2, 3]"])}) {{ if (--fuel < 0) break; {self.block(vars + [i], own, d - 1, True)} }}'
        if r < 0.92:
            e = self.new('e')
            t = f'throw {self.expr(vars, 1)};' if self.r.random() < 0.5 else ''
            fin = f' finally {inner()}' if self.r.random() < 0.4 else ''
            return f'try {{ {self.block(vars, own, d - 1, loop)} {t} }} catch ({e}) {{ {self.pick(own)} = tell({e}); }}{fin}'
        if r < 0.96:
            cases = ' '.join(f'case {self.pick(NUMBERS[:10] + ["12", chr(34) + "a" + chr(34)])}: {self.block(vars, own, d - 1, loop)}{self.pick([" break;", ""])}' for _ in range(3))
            return f'switch ({self.expr(vars, 2)}) {{ {cases} default: {self.assign(vars, own)} }}'
        if loop:
            return f'if ({self.expr(vars, 1)}) {self.pick(["break", "continue"])};'
        return f'if ({self.expr(vars, 1)}) return {self.expr(vars, 2)};'

    def program(self):
        out = []
        for _ in range(self.r.randint(2, 5)):
            f, n = self.new('f'), self.r.randint(0, 3)
            params = [self.new('p') for _ in range(n)]
            own = [self.new('x') for _ in range(self.r.randint(1, 4))]
            decl = ' '.join(f'let {x} = {self.pick(VALUES)};' for x in own)
            strict = "'use strict'; " if self.r.random() < 0.3 else ''
            args = ' note(arguments.length); ' if self.r.random() < 0.1 else ''
            body = ' '.join(self.stmt(params + own, own + params, 3, False) for _ in range(self.r.randint(2, 6)))
            out.append(f'function {f}({", ".join(params)}) {{ {strict}if (--fuel < 0) return 0; {decl}{args} {body} return {self.expr(params + own, 2)}; }}')
            self.funcs.append((f, n))
        calls = []
        for f, n in self.funcs:
            args = ', '.join(f'some[(k * {self.pick([1, 3, 5, 7])} + {self.r.randint(0, 40)}) % some.length]' for _ in range(n))
            # First always numbers, and later anything: what was learned from the first must not be relied on.
            nums = ', '.join(f'k {self.pick(["+", "*", "-"])} {self.pick(["1", "0.5", "3"])}' for _ in range(n))
            calls.append(f'run(k => {f}({nums})); run(k => {f}({args}));')
        return PRELUDE + '\n'.join(out) + '\nconst some = [' + ', '.join(VALUES) + '];\n' + '\n'.join(calls) + '\nshow([arr, obj, ints, bytes, floats, singles, clamped, glob, keep.slice(0, 9).map(f => f())]);\n'


PRELUDE = r"""
let fuel = 0, said = 0, glob = 1;
const arr = [1, 2, 3.5, 'four', , 6], obj = { a: 1, b: 2.5, c: 'c' }, keep = [];
const ints = new Int32Array(12), bytes = new Uint8Array(16), floats = new Float64Array(9), singles = new Float32Array(16), clamped = new Uint8ClampedArray(16);
function text(v, d = 0) {
  if (typeof v === 'string') return JSON.stringify(v.length > 60 ? v.slice(0, 60) + v.length : v);
  if (typeof v === 'number') return Object.is(v, -0) ? '-0' : String(v);
  if (typeof v !== 'object' || v === null) return typeof v === 'function' ? 'function' : String(v);
  if (d > 2) return '...';
  if (Array.isArray(v) || ArrayBuffer.isView(v)) { const l = []; for (let i = 0; i < v.length && i < 20; i++) l.push(i in v ? text(v[i], d + 1) : 'hole'); return '[' + l + ']' + v.length; }
  return '{' + Object.keys(v).slice(0, 20).map(k => k + ':' + text(v[k], d + 1)) + '}';
}
function show(v) { print(text(v)); }
function note(v) { if (said++ < 200) show(v); }
function tell(e) { return e instanceof Error ? e.name + ': ' + e.message : e; }
function num(v) { return typeof v === 'bigint' || typeof v === 'object' ? 5 : v; }
function pick(o, k) { return o == null ? o : o[typeof k === 'object' ? 'a' : k]; }
function* gen(n) { for (let i = 0; i < n; i++) yield i * 1.5; }
class Base { constructor(x) { this.x = x; } sum() { return this.x; } }
class Point extends Base { constructor(x, y) { super(x); this.y = y; } sum() { return super.sum() + this.y; } get both() { return this.x === this.y; } twice(n) { return n > 0 ? this.twice(n - 1) : this.y; } }
function run(f) {
  let last = '';
  for (let k = 0; k < 120; k++) {
    fuel = 300;
    let r; try { r = text(f(k)); } catch (e) { r = 'threw ' + text(tell(e)); }
    if (r !== last && k % 7 < 3) print(k, r);
    last = r;
    if (k % 40 === 39) for (let i = 0; i < arr.length; i++) if (typeof arr[i] === 'string' && arr[i].length > 200) arr[i] = 's';
  }
  for (const k in obj) if (typeof obj[k] === 'string' && obj[k].length > 200) obj[k] = 3;
  if (typeof glob === 'string') glob = 1;
}
"""


def run(exe, mode, path):
    try:
        p = subprocess.run([exe, '--jit=' + mode, path], capture_output=True, timeout=60)
        return p.returncode, p.stdout, p.stderr
    except subprocess.TimeoutExpired:
        return 'too long', b'', b''


def one(exe, seed, folder, keep):
    path = os.path.join(folder, f'{seed}.js')
    with open(path, 'w', encoding='utf-8') as f:
        f.write(Maker(seed).program())
    got = [run(exe, m, path) for m in ('off', 'on', 'always')]
    os.remove(path)
    if all(g == got[0] for g in got):
        return seed, got[0][0], None
    if keep:
        with open(os.path.join(keep, f'{seed}.js'), 'w', encoding='utf-8') as f:
            f.write(Maker(seed).program())
    what = []
    for m, g in zip(('on', 'always'), got[1:]):
        if g != got[0]:
            a, b = got[0][1].splitlines(), g[1].splitlines()
            i = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
            what.append(f'{m}: exit {got[0][0]}/{g[0]}, line {i}: {a[i:i + 1]} / {b[i:i + 1]} {g[2][-200:]}')
    return seed, got[0][0], '; '.join(what)


def main():
    exe, many = os.path.abspath(sys.argv[1]), int(sys.argv[2]) if len(sys.argv) > 2 else 200
    first, keep = int(sys.argv[3]) if len(sys.argv) > 3 else 1, sys.argv[4] if len(sys.argv) > 4 else None
    differ = ended = 0
    with tempfile.TemporaryDirectory() as folder, concurrent.futures.ThreadPoolExecutor(4) as pool:
        for seed, code, what in pool.map(lambda s: one(exe, s, folder, keep), range(first, first + many)):
            ended += code == 0
            if what:
                differ += 1
                print(f'{seed}: {what}', flush=True)
    print(f'{many} programs, {ended} ran to their end, {differ} differ')
    return 1 if differ else 0


if __name__ == '__main__':
    sys.exit(main())
