// Streams (https://streams.spec.whatwg.org/), on top of what dom.js sets up.
(function (g) {
  'use strict';
  const put = (k, v) => Object.defineProperty(g, k, { value: v, writable: true, configurable: true, enumerable: false });
  const later = () => { const d = {}; d.promise = new Promise((yes, no) => { d.resolve = yes; d.reject = no; }); d.promise.catch(() => {}); return d; };
  const call = (o, k, ...args) => { try { const f = o[k]; return Promise.resolve(f === undefined ? undefined : f.apply(o, args)); } catch (e) { return Promise.reject(e); } };
  const check = (o) => { for (const k of ['start', 'pull', 'cancel', 'write', 'close', 'abort', 'transform', 'flush']) if (o[k] !== undefined && typeof o[k] !== 'function') throw new TypeError(k + ' is not a function'); return o; };
  const KEY = {};
  const secret = (k) => { if (k !== KEY) throw new TypeError('Illegal constructor'); };

  class CountQueuingStrategy { #high; constructor(init) { this.#high = +init.highWaterMark; } get highWaterMark() { return this.#high; } get size() { return countOne; } }
  class ByteLengthQueuingStrategy { #high; constructor(init) { this.#high = +init.highWaterMark; } get highWaterMark() { return this.#high; } get size() { return byteLength; } }
  const countOne = { size() { return 1; } }.size, byteLength = { size(chunk) { return chunk.byteLength; } }.size;
  const plan = (strategy, high) => {
    strategy = strategy || {};
    const mark = strategy.highWaterMark === undefined ? high : +strategy.highWaterMark;
    if (mark !== mark || mark < 0) throw new RangeError('highWaterMark is not a valid size');
    if (strategy.size !== undefined && typeof strategy.size !== 'function') throw new TypeError('size is not a function');
    return { mark, size: strategy.size };
  };
  // Chunks that wait, with their sizes.
  class Queue {
    constructor(p) { this.items = []; this.total = 0; this.mark = p.mark; this.size = p.size; }
    put(chunk) {
      const f = this.size, n = f === undefined ? 1 : +f(chunk);
      if (n !== n || n < 0 || n === Infinity) throw new RangeError('the size of a chunk is not valid');
      this.items.push([chunk, n]); this.total += n;
    }
    take() { const [chunk, n] = this.items.shift(); this.total = Math.max(0, this.total - n); return chunk; }
    clear() { this.items = []; this.total = 0; }
    get room() { return this.mark - this.total; }
  }

  // ---------------------------------------------------------------- reading
  // The inside of a stream: what the public objects share.
  const inside = new WeakMap();
  const of = (o, C) => { const s = inside.get(o); if (!s || !(o instanceof C)) throw new TypeError('Illegal invocation'); return s; };
  class Source {
    constructor(src, p, bytes) {
      this.src = src; this.queue = new Queue(p); this.bytes = bytes; this.state = 'readable'; this.error = undefined;
      this.reader = null; this.waiting = []; this.closing = false; this.started = false; this.pulling = false; this.again = false; this.touched = false;
      this.controller = new (bytes ? ReadableByteStreamController : ReadableStreamDefaultController)(KEY);
      inside.set(this.controller, this);
    }
    begin() {
      const r = this.src.start === undefined ? undefined : this.src.start(this.controller);
      Promise.resolve(r).then(() => { this.started = true; this.pull(); }, (e) => this.fail(e));
    }
    pull() {
      if (this.state !== 'readable' || this.closing || !this.started || !(this.waiting.length || this.queue.room > 0)) return;
      if (this.pulling) { this.again = true; return; }
      this.pulling = true;
      call(this.src, 'pull', this.controller).then(() => { this.pulling = false; if (this.again) { this.again = false; this.pull(); } }, (e) => this.fail(e));
    }
    enqueue(chunk) {
      if (this.closing || this.state !== 'readable') throw new TypeError('the stream is closed');
      if (this.waiting.length) this.waiting.shift().give(chunk);
      else { try { this.queue.put(chunk); } catch (e) { this.fail(e); throw e; } }
      this.pull();
    }
    close() {
      if (this.closing || this.state !== 'readable') throw new TypeError('the stream is closed');
      this.closing = true;
      if (!this.queue.items.length) this.finish();
    }
    finish() {
      this.state = 'closed';
      for (const w of this.waiting.splice(0)) w.end();
      if (this.reader) this.reader.done.resolve();
    }
    fail(e) {
      if (this.state !== 'readable') return;
      this.state = 'errored'; this.error = e; this.queue.clear();
      for (const w of this.waiting.splice(0)) w.fail(e);
      if (this.reader) this.reader.done.reject(e);
    }
    // `w`: give, end and fail, of which one is called.
    read(w) {
      this.touched = true;
      if (this.state === 'closed') return w.end();
      if (this.state === 'errored') return w.fail(this.error);
      if (!this.queue.items.length) { this.waiting.push(w); this.pull(); return; }
      const chunk = this.queue.take();
      if (this.closing && !this.queue.items.length) this.finish(); else this.pull();
      w.give(chunk);
    }
    next() { return new Promise((yes, no) => this.read({ give: (value) => yes({ value, done: false }), end: () => yes({ value: undefined, done: true }), fail: no })); }
    cancel(reason) {
      this.touched = true;
      if (this.state === 'closed') return Promise.resolve();
      if (this.state === 'errored') return Promise.reject(this.error);
      this.queue.clear(); this.finish();
      return call(this.src, 'cancel', reason).then(() => undefined);
    }
    lock(reader) { if (this.reader) throw new TypeError('the stream is locked to a reader'); this.reader = { reader, done: later() }; if (this.state === 'closed') this.reader.done.resolve(); if (this.state === 'errored') this.reader.done.reject(this.error); }
    release() {
      const e = new TypeError('the reader was released');
      for (const w of this.waiting.splice(0)) w.fail(e);
      if (this.state !== 'readable') this.reader.done = later();
      this.reader.done.reject(e);
      const done = this.reader.done; this.reader = null;
      return done;
    }
  }
  class ReadableStreamDefaultController {
    constructor(k) { secret(k); }
    get desiredSize() { const s = of(this, ReadableStreamDefaultController); return s.state === 'errored' ? null : s.state === 'closed' ? 0 : s.queue.room; }
    enqueue(chunk) { of(this, ReadableStreamDefaultController).enqueue(chunk); }
    close() { of(this, ReadableStreamDefaultController).close(); }
    error(e) { of(this, ReadableStreamDefaultController).fail(e); }
  }
  class ReadableByteStreamController {
    constructor(k) { secret(k); }
    get byobRequest() { of(this, ReadableByteStreamController); return null; }
    get desiredSize() { const s = of(this, ReadableByteStreamController); return s.state === 'errored' ? null : s.state === 'closed' ? 0 : s.queue.room; }
    enqueue(chunk) {
      const s = of(this, ReadableByteStreamController);
      if (!ArrayBuffer.isView(chunk)) throw new TypeError('a stream of bytes takes only views');
      if (!chunk.byteLength) throw new TypeError('the chunk is empty');
      s.enqueue(new Uint8Array(chunk.buffer, chunk.byteOffset, chunk.byteLength));
    }
    close() { of(this, ReadableByteStreamController).close(); }
    error(e) { of(this, ReadableByteStreamController).fail(e); }
  }
  const readers = new WeakMap();
  const readerOf = (r) => { const h = readers.get(r); if (!h) throw new TypeError('Illegal invocation'); return h; };
  class Reader {
    get closed() { try { const h = readerOf(this); return (h.stream ? h.stream.reader.done : h.done).promise; } catch (e) { return Promise.reject(e); } }
    cancel(reason) { try { const h = readerOf(this); if (!h.stream) throw new TypeError('the reader was released'); return h.stream.cancel(reason); } catch (e) { return Promise.reject(e); } }
    releaseLock() { const h = readerOf(this); if (h.stream) { h.done = h.stream.release(); h.stream = null; } }
  }
  const take = (reader, stream) => { const s = of(stream, ReadableStream); s.lock(reader); readers.set(reader, { stream: s, done: null }); return s; };
  class ReadableStreamDefaultReader extends Reader {
    constructor(stream) { super(); take(this, stream); }
    read() { try { const h = readerOf(this); if (!h.stream) throw new TypeError('the reader was released'); return h.stream.next(); } catch (e) { return Promise.reject(e); } }
  }
  class ReadableStreamBYOBReader extends Reader {
    constructor(stream) { super(); if (!of(stream, ReadableStream).bytes) throw new TypeError('the stream is not one of bytes'); take(this, stream); }
    read(view) {
      try {
        const h = readerOf(this), s = h.stream;
        if (!s) throw new TypeError('the reader was released');
        if (!ArrayBuffer.isView(view)) throw new TypeError('not a view');
        if (!view.byteLength) throw new TypeError('the view is empty');
        const unit = view.BYTES_PER_ELEMENT || 1, C = view.constructor;
        // What was in the buffer goes to the reader; the caller's own is of no more use.
        const { buffer, byteOffset, byteLength: room } = view, own = buffer.transfer ? buffer.transfer() : buffer;
        return new Promise((yes, no) => s.read({
          give: (chunk) => {
            const n = Math.min(room, chunk.byteLength);
            new Uint8Array(own, byteOffset, n).set(chunk.subarray(0, n));
            if (n < chunk.byteLength) {
              const rest = chunk.subarray(n), over = !s.queue.items.length && s.state === 'closed';
              s.queue.items.unshift([rest, rest.byteLength]); s.queue.total += rest.byteLength;
              if (over) s.state = 'readable';
            }
            yes({ value: new C(own, byteOffset, Math.floor(n / unit)), done: false });
          },
          end: () => yes({ value: new C(own, byteOffset, 0), done: true }), fail: no,
        }));
      } catch (e) { return Promise.reject(e); }
    }
  }
  const EACH = Object.create(Object.getPrototypeOf(Object.getPrototypeOf(async function* () {}.prototype)), {
    next: { value() { return this._next(); }, enumerable: true, writable: true, configurable: true },
    return: { value(v) { return this._end(v); }, enumerable: true, writable: true, configurable: true },
  });
  class ReadableStream {
    constructor(src, strategy) {
      if (src === null) throw new TypeError('the source is not an object');
      if (src === KEY) { inside.set(this, strategy); return; }
      src = src === undefined ? {} : check(src);
      const bytes = src.type !== undefined;
      if (bytes && String(src.type) !== 'bytes') throw new TypeError('not a type of stream: ' + src.type);
      if (bytes && strategy && strategy.size !== undefined) throw new RangeError('a stream of bytes has sizes of its own');
      const p = plan(strategy, bytes ? 0 : 1);
      if (bytes) p.size = byteLength;
      const s = new Source(src, p, bytes);
      inside.set(this, s);
      s.begin();
    }
    static from(list) {
      let it;
      const make = list[Symbol.asyncIterator] || list[Symbol.iterator];
      if (typeof make !== 'function') throw new TypeError('the value cannot be gone through');
      it = make.call(list);
      return new ReadableStream({
        async pull(c) { const r = await it.next(); if (Object(r) !== r) throw new TypeError('not a result'); if (r.done) c.close(); else c.enqueue(await r.value); },
        async cancel(reason) { if (it.return !== undefined) await it.return(reason); },
      }, { highWaterMark: 0 });
    }
    get locked() { return !!of(this, ReadableStream).reader; }
    cancel(reason) { try { const s = of(this, ReadableStream); if (s.reader) throw new TypeError('the stream is locked to a reader'); return s.cancel(reason); } catch (e) { return Promise.reject(e); } }
    getReader(opts) {
      of(this, ReadableStream);
      const mode = opts === undefined || opts === null ? undefined : opts.mode;
      if (mode === undefined) return new ReadableStreamDefaultReader(this);
      if (String(mode) !== 'byob') throw new TypeError('not a mode: ' + mode);
      return new ReadableStreamBYOBReader(this);
    }
    pipeThrough(pair, opts) {
      const { readable, writable } = pair;
      if (!(readable instanceof ReadableStream) || !(writable instanceof WritableStream)) throw new TypeError('not a pair of streams');
      if (this.locked || writable.locked) throw new TypeError('the stream is locked');
      this.pipeTo(writable, opts).catch(() => {});
      return readable;
    }
    pipeTo(to, opts) {
      try {
        of(this, ReadableStream); sinkOf(to, WritableStream);
        if (this.locked || to.locked) throw new TypeError('the stream is locked');
      } catch (e) { return Promise.reject(e); }
      const { preventClose, preventAbort, preventCancel, signal } = opts || {};
      const reader = this.getReader(), writer = to.getWriter(), out = sinkOf(to, WritableStream), from = of(this, ReadableStream);
      const end = later();
      let over = false, last = Promise.resolve();
      const stop = (work, failed, e) => {
        if (over) return; over = true;
        if (signal) signal.removeEventListener('abort', aborted);
        last.catch(() => {}).then(work).then(() => { writer.releaseLock(); reader.releaseLock(); if (failed) end.reject(e); else end.resolve(); }, (x) => { writer.releaseLock(); reader.releaseLock(); end.reject(x); });
      };
      const aborted = () => { const why = signal.reason; stop(() => Promise.all([preventAbort ? 0 : out.abort(why), preventCancel ? 0 : from.cancel(why)]), true, why); };
      if (signal) { if (signal.aborted) { aborted(); return end.promise; } signal.addEventListener('abort', aborted); }
      writer.closed.then(() => stop(() => preventCancel ? 0 : from.cancel(new TypeError('the stream written to is closed')), true, new TypeError('the stream written to is closed')),
        (e) => stop(() => preventCancel ? 0 : from.cancel(e), true, e));
      const step = () => {
        if (over) return;
        writer.ready.then(() => {
          if (over) return;
          from.read({
            give: (chunk) => { last = writer.write(chunk); last.catch(() => {}); step(); },
            end: () => stop(() => preventClose ? 0 : out.state === 'closing' || out.state === 'closed' ? 0 : writer.close(), false),
            fail: (e) => stop(() => preventAbort ? 0 : out.abort(e), true, e),
          });
        }, () => {});
      };
      step();
      return end.promise;
    }
    tee() {
      const from = of(this, ReadableStream), reader = this.getReader(), done = later(), why = [undefined, undefined], gone = [false, false];
      const ends = [];
      let busy = false;
      const pull = () => {
        if (busy) return;
        busy = true;
        from.read({
          give: (chunk) => { busy = false; ends.forEach((s, i) => { if (!gone[i]) s.enqueue(from.bytes && i ? chunk.slice() : chunk); }); },
          end: () => { busy = false; ends.forEach((s, i) => { if (!gone[i] && !s.closing) s.close(); }); done.resolve(); },
          fail: (e) => { ends.forEach((s) => s.fail(e)); done.resolve(); },
        });
      };
      const branch = (i) => {
        const s = new Source({ pull, cancel(r) { gone[i] = true; why[i] = r; if (gone[0] && gone[1]) from.cancel(why).then(done.resolve, done.reject); return done.promise; } }, { mark: from.bytes ? 0 : 1, size: undefined }, from.bytes);
        ends.push(s);
        return new ReadableStream(KEY, s);
      };
      const both = [branch(0), branch(1)];
      reader.closed.catch((e) => ends.forEach((s) => s.fail(e)));
      ends.forEach((s) => s.begin());
      return both;
    }
    values(opts) {
      const s = of(this, ReadableStream), reader = this.getReader(), keep = !!(opts && opts.preventCancel);
      let over = false, last = Promise.resolve();
      const it = Object.create(EACH);
      Object.defineProperty(it, '_next', { value: () => last = last.catch(() => {}).then(() => over ? { value: undefined, done: true } : s.next().then((r) => { if (r.done) { over = true; reader.releaseLock(); } return r; }, (e) => { over = true; reader.releaseLock(); throw e; })) });
      Object.defineProperty(it, '_end', { value: (value) => last = last.catch(() => {}).then(async () => { if (!over) { over = true; const c = keep ? undefined : s.cancel(value); reader.releaseLock(); await c; } return { value, done: true }; }) });
      return it;
    }
  }
  Object.defineProperty(ReadableStream.prototype, Symbol.asyncIterator, { value: ReadableStream.prototype.values, writable: true, configurable: true });

  // ---------------------------------------------------------------- writing
  const sinks = new WeakMap();
  const sinkOf = (o, C) => { const s = sinks.get(o); if (!s || !(o instanceof C)) throw new TypeError('Illegal invocation'); return s; };
  class Sink {
    constructor(sink, p) {
      this.sink = sink; this.queue = new Queue(p); this.state = 'writable'; this.error = undefined; this.writer = null; this.started = false; this.busy = false;
      this.wrote = []; this.closer = null; this.aborting = null;
      this.done = later(); this.stop = new AbortController();
      this.controller = new WritableStreamDefaultController(KEY); sinks.set(this.controller, this);
      this.ready = later(); this.free = true; this.ready.resolve();
      this.pressure();
    }
    begin() {
      const r = this.sink.start === undefined ? undefined : this.sink.start(this.controller);
      Promise.resolve(r).then(() => { this.started = true; this.go(); }, (e) => { this.started = true; this.fail(e); });
    }
    // Whoever writes should wait while the queue is full.
    pressure() {
      const free = this.state !== 'writable' || this.queue.room > 0;
      if (free === this.free) return;
      this.free = free;
      if (free) this.ready.resolve(); else this.ready = later();
    }
    write(chunk) {
      if (this.state === 'errored' || this.state === 'erroring') return Promise.reject(this.error);
      if (this.state !== 'writable') return Promise.reject(new TypeError('the stream is closing'));
      const d = later();
      try { this.queue.put(chunk); } catch (e) { this.fail(e); return Promise.reject(e); }
      this.wrote.push(d);
      this.pressure(); this.go();
      return d.promise;
    }
    close() {
      if (this.state !== 'writable') return Promise.reject(new TypeError('the stream cannot be closed'));
      this.state = 'closing'; this.closer = later();
      this.pressure(); this.go();
      return this.closer.promise;
    }
    go() {
      if (!this.started || this.busy) return;
      if (this.state === 'erroring') return this.broken();
      if (this.queue.items.length) {
        this.busy = true;
        const chunk = this.queue.items[0][0], d = this.wrote[0];
        call(this.sink, 'write', chunk, this.controller).then(() => { this.busy = false; this.wrote.shift(); if (this.queue.items.length) this.queue.take(); d.resolve(); this.pressure(); this.go(); },
          (e) => { this.busy = false; this.wrote.shift(); d.reject(e); this.fail(e); this.go(); });
      } else if (this.state === 'closing') {
        this.busy = true;
        call(this.sink, 'close').then(() => { this.busy = false; this.state = 'closed'; this.closer.resolve(); this.done.resolve(); if (this.aborting) this.aborting.resolve(); },
          (e) => { this.busy = false; this.closer.reject(e); this.fail(e); this.go(); });
      }
    }
    fail(e) {
      if (this.state !== 'writable' && this.state !== 'closing') return;
      this.state = 'erroring'; this.error = e;
      if (this.free) this.ready = later();
      this.ready.reject(e); this.free = true;
      if (this.started && !this.busy) this.broken();
    }
    broken() {
      this.state = 'errored'; this.queue.clear();
      for (const d of this.wrote.splice(0)) d.reject(this.error);
      if (this.closer) this.closer.reject(this.error);
      const a = this.aborting;
      if (a) call(this.sink, 'abort', a.reason).then(() => a.resolve(), a.reject).then(() => this.done.reject(this.error));
      else this.done.reject(this.error);
    }
    abort(reason) {
      if (this.state === 'closed' || this.state === 'errored') return Promise.resolve();
      if (this.aborting) return this.aborting.promise;
      this.stop.abort(reason);
      this.aborting = later(); this.aborting.reason = reason;
      const p = this.aborting.promise;
      this.fail(reason);
      return p;
    }
    get wanted() { return this.state === 'errored' || this.state === 'erroring' ? null : this.state === 'closed' ? 0 : this.queue.room; }
  }
  class WritableStreamDefaultController {
    constructor(k) { secret(k); }
    get signal() { return sinkOf(this, WritableStreamDefaultController).stop.signal; }
    error(e) { sinkOf(this, WritableStreamDefaultController).fail(e); }
  }
  class WritableStream {
    constructor(sink, strategy) {
      if (sink === null) throw new TypeError('the sink is not an object');
      sink = sink === undefined ? {} : check(sink);
      if (sink.type !== undefined) throw new RangeError('not a type of stream: ' + sink.type);
      const s = new Sink(sink, plan(strategy, 1));
      sinks.set(this, s);
      s.begin();
    }
    get locked() { return !!sinkOf(this, WritableStream).writer; }
    abort(reason) { try { const s = sinkOf(this, WritableStream); if (s.writer) throw new TypeError('the stream is locked to a writer'); return s.abort(reason); } catch (e) { return Promise.reject(e); } }
    close() { try { const s = sinkOf(this, WritableStream); if (s.writer) throw new TypeError('the stream is locked to a writer'); return s.close(); } catch (e) { return Promise.reject(e); } }
    getWriter() { return new WritableStreamDefaultWriter(this); }
  }
  class WritableStreamDefaultWriter {
    #s; #gone = null;
    constructor(stream) { const s = sinkOf(stream, WritableStream); if (s.writer) throw new TypeError('the stream is locked to a writer'); s.writer = this; this.#s = s; }
    #mine() { if (this.#gone) throw this.#gone; return this.#s; }
    get closed() { return this.#gone ? this.#refuse() : this.#s.done.promise; }
    get ready() { return this.#gone ? this.#refuse() : this.#s.ready.promise; }
    get desiredSize() { return this.#mine().wanted; }
    #refuse() { const p = Promise.reject(this.#gone); p.catch(() => {}); return p; }
    write(chunk) { return this.#gone ? this.#refuse() : this.#s.write(chunk); }
    close() { return this.#gone ? this.#refuse() : this.#s.close(); }
    abort(reason) { return this.#gone ? this.#refuse() : this.#s.abort(reason); }
    releaseLock() { if (this.#gone) return; this.#s.writer = null; this.#gone = new TypeError('the writer was released'); }
  }

  // ---------------------------------------------------------------- transforming
  const changers = new WeakMap();
  class TransformStreamDefaultController {
    constructor(k) { secret(k); }
    get desiredSize() { return changers.get(this).out.desiredSize; }
    enqueue(chunk) { changers.get(this).out.enqueue(chunk); }
    error(e) { changers.get(this).fail(e); }
    terminate() { const t = changers.get(this); if (inside.get(t.out).state === 'readable' && !inside.get(t.out).closing) t.out.close(); t.sink().fail(new TypeError('the stream was ended')); }
  }
  class TransformStream {
    #in; #out;
    constructor(how, inPlan, outPlan) {
      how = how === undefined || how === null ? {} : check(how);
      if (how.readableType !== undefined || how.writableType !== undefined) throw new RangeError('streams of a type are not supported');
      const c = new TransformStreamDefaultController(KEY);
      let wanted = later(), out;
      const start = later();
      const t = { out: null, sink: () => sinks.get(this.#in), fail: (e) => { out.error(e); t.sink().fail(e); wanted.resolve(); } };
      changers.set(c, t);
      this.#out = new ReadableStream({
        start(o) { out = t.out = o; return start.promise; },
        pull() { wanted.resolve(); },
        cancel: (reason) => call(how, 'cancel', reason).then(() => { t.sink().fail(reason); wanted.resolve(); }, (e) => { t.sink().fail(e); wanted.resolve(); throw e; }),
      }, { highWaterMark: plan(outPlan, 0).mark, size: outPlan ? outPlan.size : undefined });
      this.#in = new WritableStream({
        start: () => start.promise,
        // Nothing is made before somebody wants it.
        write: async (chunk) => {
          if (out.desiredSize <= 0 && !inside.get(out).waiting.length) { wanted = later(); await wanted.promise; }
          const s = t.sink(); if (s.state === 'erroring') throw s.error;
          try { if (how.transform === undefined) out.enqueue(chunk); else await how.transform(chunk, c); } catch (e) { t.fail(e); throw e; }
        },
        close: async () => {
          try { if (how.flush !== undefined) await how.flush(c); } catch (e) { t.fail(e); throw e; }
          const o = inside.get(out);
          if (o.state === 'errored') throw o.error;
          if (o.state === 'readable' && !o.closing) out.close();
        },
        abort: async (reason) => { try { if (how.cancel !== undefined) await how.cancel(reason); } finally { out.error(reason); } },
      }, { highWaterMark: plan(inPlan, 1).mark, size: inPlan ? inPlan.size : undefined });
      start.resolve(how.start === undefined ? undefined : how.start(c));
    }
    get readable() { return this.#out; }
    get writable() { return this.#in; }
  }
  // A transformer as a class of its own, such as TextDecoderStream.
  class Pair { #t; constructor(how) { this.#t = new TransformStream(how); } get readable() { return this.#t.readable; } get writable() { return this.#t.writable; } }
  class TextDecoderStream extends Pair {
    #d;
    constructor(label, opts) {
      const d = new TextDecoder(label, opts);
      super({ transform(chunk, c) { const s = d.decode(chunk, { stream: true }); if (s) c.enqueue(s); }, flush(c) { const s = d.decode(); if (s) c.enqueue(s); } });
      this.#d = d;
    }
    get encoding() { return this.#d.encoding; } get fatal() { return this.#d.fatal; } get ignoreBOM() { return this.#d.ignoreBOM; }
  }
  class TextEncoderStream extends Pair {
    constructor() {
      const e = new TextEncoder();
      // Half of a pair of surrogates waits for the other.
      let half = '';
      super({
        transform(chunk, c) { let s = half + String(chunk); half = ''; if (/[\uD800-\uDBFF]$/.test(s)) { half = s.slice(-1); s = s.slice(0, -1); } if (s) c.enqueue(e.encode(s)); },
        flush(c) { if (half) c.enqueue(e.encode('\uFFFD')); },
      });
    }
    get encoding() { return 'utf-8'; }
  }

  // The work is done when all is there: what comes out is the same.
  const pack = g.__streams.pack;
  const packer = (back) => (format) => {
    format = String(format);
    if (!/^(gzip|deflate|deflate-raw)$/.test(format)) throw new TypeError('not a known format: ' + format);
    const parts = [];
    let n = 0;
    return {
      transform(chunk) {
        const b = chunk instanceof ArrayBuffer ? new Uint8Array(chunk) : ArrayBuffer.isView(chunk) ? new Uint8Array(chunk.buffer, chunk.byteOffset, chunk.byteLength) : null;
        if (!b) throw new TypeError('the chunk is not made of bytes');
        parts.push(b.slice()); n += b.length;
      },
      flush(c) {
        const all = new Uint8Array(n);
        n = 0;
        for (const p of parts.splice(0)) { all.set(p, n); n += p.length; }
        const out = pack(all.buffer, 0, n, format, back);
        if (out === null) throw new TypeError('the data is not ' + format);
        for (let at = 0; at < out.byteLength; at += PIECE) c.enqueue(new Uint8Array(out.slice(at, at + PIECE)));
      },
    };
  };
  const squeeze = packer(false), swell = packer(true);
  class CompressionStream extends Pair { constructor(format) { super(squeeze(format)); } }
  class DecompressionStream extends Pair { constructor(format) { super(swell(format)); } }

  // ---------------------------------------------------------------- bodies
  const PIECE = 65536;
  const ofBytes = (bytes, touched) => {
    let at = 0;
    return new ReadableStream({
      type: 'bytes',
      pull(c) { if (touched) touched(); if (at < bytes.length) { c.enqueue(bytes.slice(at, at + PIECE)); at += PIECE; } if (at >= bytes.length) c.close(); },
    });
  };
  g.__streams.collect = async (stream) => {
    const parts = [];
    let n = 0;
    for await (const chunk of stream) { if (!(chunk instanceof Uint8Array)) throw new TypeError('the body holds something other than bytes'); parts.push(chunk); n += chunk.length; }
    const all = new Uint8Array(n);
    n = 0;
    for (const p of parts) { all.set(p, n); n += p.length; }
    return all;
  };
  g.__streams.ofBytes = ofBytes;
  g.__streams.touched = (stream) => inside.get(stream).touched;
  Object.defineProperty(g.Blob.prototype, 'stream', { value: { stream() { return ofBytes(this._bytes); } }.stream, writable: true, configurable: true });

  const all = { CountQueuingStrategy, ByteLengthQueuingStrategy, ReadableStream, ReadableStreamDefaultReader, ReadableStreamBYOBReader, ReadableStreamDefaultController, ReadableByteStreamController,
    WritableStream, WritableStreamDefaultWriter, WritableStreamDefaultController, TransformStream, TransformStreamDefaultController, TextDecoderStream, TextEncoderStream,
    CompressionStream, DecompressionStream };
  for (const k in all) { put(k, all[k]); Object.defineProperty(all[k].prototype, Symbol.toStringTag, { value: k, configurable: true }); }
  delete g.__streams;
})(globalThis);
