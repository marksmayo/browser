// What happens later: promises, async functions and generators. `log` is looked at when all is done.
const log = [], say = x => { log.push(x); return x; };
var done = () => same(log, ['start', 'sync', 'end', 'a1', 'then', 'a2', 'caught bad', 'finally', 1, 2, 'returned', 'all 1,2', 'race 1', 'any 3', 'none of 2', 'rejected fulfilled', 'gen 0', 'gen 1', 'gen 2', 'closed', 'thenable', 'mixed 1x', 'try', 'reached']);
say('start');
(async () => {
  say('sync'); await null; say('a1'); await 0; say('a2');
  try { await Promise.reject(new Error('bad')); } catch (e) { say('caught ' + e.message); } finally { say('finally'); }
  async function* g() { try { yield 1; yield Promise.resolve(2); yield 3; } finally { say('returned'); } }
  for await (const v of g()) { if (v == 3) break; say(v); }
  say('all ' + await Promise.all([1, Promise.resolve(2)])); say('race ' + await Promise.race([1, new Promise(() => {})]));
  say('any ' + await Promise.any([Promise.reject(1), 3])); await Promise.any([Promise.reject(1), Promise.reject(2)]).catch(e => say('none of ' + e.errors.length));
  say((await Promise.allSettled([Promise.reject(1), 2])).map(x => x.status).join(' '));
  const it = { [Symbol.asyncIterator]() { let n = 0; return { next: async () => ({ value: n, done: n++ > 2 }), return: async () => { say('closed'); return {}; } }; } };
  for await (const v of it) { say('gen ' + v); if (v == 2) break; }
  say(await { then(ok) { ok('thenable'); } }); const { promise, resolve } = Promise.withResolvers(); resolve('mixed'); let s = await promise + ' '; for await (const c of [Promise.resolve(1), 'x']) s += c; say(s);
  same(await Promise.try(() => say('try')), 'try'); const f = async (a, b = await0()) => a + b; function await0() { return 1; } same(await f(1), 2);
  const q = g(); same([await q.next(), await q.return(5), await q.next()], [{ value: 1, done: false }, { value: 5, done: true }, { value: undefined, done: true }].map(x => x)); log.splice(log.lastIndexOf('returned'), 1);
  await (async () => { throw 1; })().then(() => say('never'), () => {}); const m = await import('./module.mjs'); same([m.default, m.live, Object.keys(m)], ['the default', 2, ['again', 'data', 'default', 'live', 'ns']]); same([m.data.k, m.ns.live, typeof m.again], [[1, 2], 2, 'function']);
  class F { go = async x => { const y = await x; return y + 1; }; #q = async (x) => await x; ask() { return this.#q(4); } } same([await new F().go(1), await new F().ask()], [2, 4]);
  let bad; try { await import('./missing.mjs'); } catch (e) { bad = e; } same(bad instanceof TypeError, true); say('reached');
})();
Promise.resolve().then(() => say('then')); say('end');
