//! The machine: its stack, calls from Rust, errors, jobs and the collector's roots.

use crate::ast::*;
use crate::atoms::*;
use crate::builtins::promise::Job;
use crate::code::*;
use crate::heap::*;
use crate::parser::{Options, parse};
use crate::realm::{P, Realm};
use crate::value::*;
use std::collections::VecDeque;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

/// How many values the stack holds, and how many calls deep it may get.
const STACK: usize = 2 << 20;
pub(crate) const DEPTH: usize = 12_000;

pub const ENTRY: u8 = 1;
pub const NEW: u8 = 2;
/// The frame of an async function: what it returns becomes a promise.
pub const ASYNC: u8 = 4;

/// A call in progress of a function written in JavaScript.
pub struct Frame {
    pub func: Gc<Obj>,
    pub code: *const Code,
    pub body: *const Body,
    pub ip: *const Op,
    pub regs: *mut Value,
    pub env: Value,
    pub new_target: Value,
    pub realm: Gc<Realm>,
    /// Where the caller wants the result.
    pub ret: R,
    pub flags: u8,
    /// All arguments, if the function asks for them.
    pub args: Option<Box<[Value]>>,
    /// What this is a continuation of.
    pub coro: Option<Gc<Obj>>,
    /// Where its machine code goes on when the function that it called returns, or `Jit::stub` if
    /// the interpreter is to go on with it.
    pub native: *const u8,
}

/// Why the interpreter came back.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Signal {
    Return,
    Yield,
    Await,
}

/// What the program around the engine takes care of.
pub trait Host {
    /// The full name of the module that code at the address `from`, in the given world, calls `name`.
    fn resolve(&mut self, name: &str, from: &str, realm: Gc<Realm>) -> Result<String, String> {
        let _ = (from, realm);
        Err(format!("Cannot find module '{name}'"))
    }
    /// The source of a module of which the full name is known: where it was found, and its text.
    fn load(&mut self, full: &str) -> Result<(String, Vec<u16>), String> {
        Err(format!("Cannot find module '{full}'"))
    }
}

struct NoHost;
impl Host for NoHost {}

pub struct Vm {
    pub core: Core,
    stack: *mut Value,
    /// Registers may not reach beyond this place on the stack.
    pub(crate) limit: *mut Value,
    /// The first place on the stack that nothing uses.
    pub top: *mut Value,
    pub frames: Vec<Frame>,
    pub realm: Gc<Realm>,
    pub realms: Vec<Gc<Realm>>,
    /// Goes up when an object that others inherit from changes.
    pub epoch: u32,
    pub roots: QuickMap<usize, Gc<Shape>>,
    pub jobs: VecDeque<Job>,
    /// For functions written in Rust: `new.target`, and the function itself.
    pub new_target: Value,
    pub callee: Value,
    pub signal: Signal,
    /// Values that the program around the engine holds on to.
    kept: Vec<Value>,
    spare: Vec<u32>,
    pub modules: QuickMap<u32, Gc<Obj>>,
    pub module_list: Vec<Rc<crate::module::Module>>,
    pub chars: Vec<Gc<Str>>,
    pub empty: Gc<Str>,
    /// Addresses of the machine stack: where to stop calling, and its other end.
    low: usize,
    high: usize,
    pub host: Box<dyn Host>,
    /// Whatever the program around the engine wants to find again in its functions.
    pub own: Option<Box<dyn std::any::Any>>,
    /// What was thrown with nobody to catch it: the promise that was rejected, or undefined, and
    /// the reason. The program around the engine takes these when the jobs are done.
    pub uncaught: Vec<(Value, Value)>,
    /// Jobs are being done.
    at_jobs: bool,
    /// Counts down in loops; at zero `interrupt` is asked whether to go on.
    pub fuel: u32,
    pub interrupt: Option<Box<dyn FnMut() -> bool>>,
    /// Where scripts were found to be, when somebody wants to know what takes them long.
    pub sampler: Option<Box<Sampler>>,
    /// Set while a script is being stopped, which no `catch` may prevent.
    pub stopping: bool,
    pub symbols: QuickMap<Key, Value>,
    pub rng: u64,
    pub regexes: crate::atoms::QuickMap<(Vec<u16>, String), Rc<crate::regex::Program>>,
    pub joining: Vec<Gc<Obj>>,
    /// The last match of a regular expression: `RegExp.$1` and the like.
    pub last_match: (Value, Vec<u32>),
    /// Where properties were found that no site in the code remembers.
    pub found: Box<[Found; FOUND]>,
    pub jit: crate::jit::Jit,
}

/// Counts where scripts are, now and then: `due` is set by a clock, and looked at when a script
/// goes round a loop or passes between the engine and what is around it.
#[derive(Default)]
pub struct Sampler {
    pub due: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// The innermost functions, and how often they were found there.
    pub seen: std::collections::HashMap<String, u32>,
}

pub const FOUND: usize = 1024;

/// A property looked up: for objects of a shape, the object that has it (none: the object itself)
/// and the slot there.
#[derive(Clone, Copy)]
pub struct Found {
    pub shape: *mut Shape,
    pub holder: *mut Obj,
    pub key: Key,
    pub epoch: u32,
    pub slot: u32,
}

impl Found {
    pub const NONE: Found = Found { shape: std::ptr::null_mut(), holder: std::ptr::null_mut(), key: Key::NONE, epoch: 0, slot: 0 };
}

impl Deref for Vm {
    type Target = Core;
    #[inline(always)]
    fn deref(&self) -> &Core {
        &self.core
    }
}
impl DerefMut for Vm {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut Core {
        &mut self.core
    }
}

impl Drop for Vm {
    fn drop(&mut self) {
        unsafe { std::alloc::dealloc(self.stack as *mut u8, std::alloc::Layout::array::<Value>(STACK).unwrap()) }
    }
}

/// Lowest and highest address of the stack of this thread.
#[cfg(windows)]
fn stack_bounds() -> (usize, usize) {
    unsafe extern "system" {
        fn GetCurrentThreadStackLimits(low: *mut usize, high: *mut usize);
    }
    let (mut l, mut h) = (0, 0);
    unsafe { GetCurrentThreadStackLimits(&mut l, &mut h) };
    (l, h)
}
#[cfg(target_os = "macos")]
fn stack_bounds() -> (usize, usize) {
    unsafe extern "C" {
        fn pthread_self() -> usize;
        fn pthread_get_stackaddr_np(t: usize) -> usize;
        fn pthread_get_stacksize_np(t: usize) -> usize;
    }
    unsafe {
        let t = pthread_self();
        let h = pthread_get_stackaddr_np(t);
        (h - pthread_get_stacksize_np(t), h)
    }
}
#[cfg(all(unix, not(target_os = "macos")))]
fn stack_bounds() -> (usize, usize) {
    unsafe extern "C" {
        fn pthread_self() -> usize;
        fn pthread_getattr_np(t: usize, attr: *mut u64) -> i32;
        fn pthread_attr_getstack(attr: *const u64, addr: *mut usize, size: *mut usize) -> i32;
        fn pthread_attr_destroy(attr: *mut u64) -> i32;
    }
    unsafe {
        let mut attr = [0u64; 16];
        let (mut a, mut n) = (0, 0);
        if pthread_getattr_np(pthread_self(), attr.as_mut_ptr()) == 0 {
            pthread_attr_getstack(attr.as_ptr(), &mut a, &mut n);
            pthread_attr_destroy(attr.as_mut_ptr());
        }
        (a, a + n)
    }
}

fn here() -> usize {
    let x = 0u8;
    std::hint::black_box(&x) as *const u8 as usize
}

impl Vm {
    pub fn new() -> Vm {
        let mut core = Core::new();
        let (low, high) = stack_bounds();
        let stack = unsafe { std::alloc::alloc_zeroed(std::alloc::Layout::array::<Value>(STACK).unwrap()) as *mut Value };
        assert!(!stack.is_null(), "out of memory");
        let chars = (0..256u16).map(|c| core.heap.str(Text::One([c as u8].into()), 1)).collect();
        let empty = core.atoms.list[a::EMPTY.0 as usize].as_str();
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64) | 1;
        let mut vm = Vm {
            core,
            stack,
            limit: unsafe { stack.add(STACK - 64) },
            top: stack,
            frames: Vec::with_capacity(DEPTH + 8),
            realm: Gc(std::ptr::null_mut()),
            realms: Vec::new(),
            epoch: 0,
            roots: QuickMap::default(),
            jobs: VecDeque::new(),
            new_target: UNDEFINED,
            callee: UNDEFINED,
            signal: Signal::Return,
            kept: Vec::new(),
            spare: Vec::new(),
            modules: QuickMap::default(),
            module_list: Vec::new(),
            chars,
            empty,
            low: low + (high - low) / 8 + (96 << 10),
            high,
            host: Box::new(NoHost),
            own: None,
            uncaught: Vec::new(),
            at_jobs: false,
            fuel: 1 << 14,
            interrupt: None,
            sampler: None,
            stopping: false,
            symbols: QuickMap::default(),
            rng: seed,
            regexes: Default::default(),
            joining: Vec::new(),
            last_match: (UNDEFINED, Vec::new()),
            found: Box::new([Found::NONE; FOUND]),
            jit: crate::jit::Jit::new(),
        };
        // Nothing may be collected while the first objects refer to a realm that is not there yet.
        let realm = vm.new_realm();
        vm.realm = realm;
        vm
    }

    // Holding on to values from outside.

    pub fn keep(&mut self, v: Value) -> u32 {
        match self.spare.pop() {
            Some(i) => {
                self.kept[i as usize] = v;
                i
            }
            None => {
                self.kept.push(v);
                self.kept.len() as u32 - 1
            }
        }
    }
    pub fn kept(&self, i: u32) -> Value {
        self.kept[i as usize]
    }
    pub fn release(&mut self, i: u32) {
        self.kept[i as usize] = UNDEFINED;
        self.spare.push(i);
    }

    // Collecting garbage.

    #[inline(always)]
    pub fn safepoint(&mut self) {
        if self.core.heap.since > self.core.heap.limit {
            self.collect();
        }
    }

    #[inline(never)]
    pub fn collect(&mut self) {
        let h = &mut self.core.heap;
        h.settle();
        self.core.atoms.list.iter().for_each(|&v| h.mark(v));
        self.kept.iter().for_each(|&v| h.mark(v));
        self.uncaught.iter().for_each(|&(p, v)| {
            h.mark(p);
            h.mark(v);
        });
        self.chars.iter().for_each(|&s| h.mark(Value::str(s)));
        self.symbols.values().for_each(|&v| h.mark(v));
        self.realms.iter().for_each(|&r| h.mark_realm(r));
        h.mark(self.new_target);
        h.mark(self.callee);
        h.mark(self.last_match.0);
        self.jobs.iter().for_each(|j| j.trace(h));
        self.modules.values().for_each(|&m| h.mark_obj(m));
        self.module_list.iter().for_each(|m| m.trace(h));
        self.joining.iter().for_each(|&o| h.mark_obj(o));
        for f in &self.frames {
            h.mark_obj(f.func);
            h.mark(f.env);
            h.mark(f.new_target);
            h.mark_realm(f.realm);
            f.args.iter().flatten().for_each(|&v| h.mark(v));
            if let Some(c) = f.coro {
                h.mark_obj(c);
            }
        }
        h.mark_lists();
        // Old values may lie about on the stack, so it is looked at with the same doubt.
        let used = unsafe { std::slice::from_raw_parts(self.stack, self.top.offset_from(self.stack) as usize) };
        used.iter().for_each(|v| h.mark_word(v.0));
        h.mark_stack(self.high);
        let due = h.finish();
        self.roots.retain(|_, s| s.mark & BLACK_ != 0);
        self.found.fill(Found::NONE);
        self.core.heap.sweep();
        for (f, held) in due {
            self.jobs.push_back(Job::Call(f, held));
        }
    }

    // Strings.

    pub fn str(&mut self, s: &str) -> Value {
        Value::str(self.core.text(s))
    }
    pub fn ustr(&mut self, u: &[u16]) -> Value {
        match u {
            [] => Value::str(self.empty),
            [c] => self.char(*c),
            _ => Value::str(self.core.units(u)),
        }
    }
    #[inline]
    pub fn char(&mut self, c: u16) -> Value {
        if c < 256 { Value::str(self.chars[c as usize]) } else { Value::str(self.core.heap.str(Text::Two([c].into()), 1)) }
    }
    pub fn slice(&mut self, s: Gc<Str>, from: usize, to: usize) -> Value {
        if from >= to {
            return Value::str(self.empty);
        }
        if from == 0 && to == s.len() {
            return Value::str(s);
        }
        let c = s.chars().slice(from, to);
        if to - from == 1 {
            return self.char(c.at(0));
        }
        match c {
            Chars::One(b) => Value::str(self.core.heap.str(Text::One(b.into()), b.len())),
            Chars::Two(u) => Value::str(self.core.units(u)),
        }
    }
    pub fn concat(&mut self, x: Gc<Str>, y: Gc<Str>) -> Res {
        if x.is_empty() {
            return Ok(Value::str(y));
        }
        if y.is_empty() {
            return Ok(Value::str(x));
        }
        let n = x.len() + y.len();
        if n > (1 << 29) {
            return self.range_err("Invalid string length");
        }
        if n < 24 {
            if let (Chars::One(p), Chars::One(q)) = (x.chars(), y.chars()) {
                let mut v = Vec::with_capacity(n);
                v.extend_from_slice(p);
                v.extend_from_slice(q);
                return Ok(Value::str(self.core.heap.str(Text::One(v.into()), n)));
            }
            let u: Vec<u16> = x.chars().iter().chain(y.chars().iter()).collect();
            return Ok(Value::str(self.core.heap.str(Text::Two(u.into()), n)));
        }
        Ok(Value::str(self.core.heap.str(Text::Rope(x, y), n)))
    }

    // Errors.

    pub fn error(&mut self, kind: P, msg: &str) -> Value {
        let proto = self.realm.proto(kind);
        let o = self.object_of(Class::Error, Some(proto), Data::None);
        let m = self.str(msg);
        self.capture_stack(o, Some(msg));
        self.put(o, a::MESSAGE, m, HIDDEN);
        Value::obj(o)
    }
    /// Give an error its `stack`.
    /// Note where the script is, if it is time to.
    #[cold]
    pub fn sample(&mut self) {
        let Some(s) = &self.sampler else { return };
        if !s.due.swap(false, std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let at = self.trace();
        let at = at.split('\n').skip(1).take(5).map(|l| l.trim_start().trim_start_matches("at ")).collect::<Vec<_>>().join(" < ");
        let Some(s) = &mut self.sampler else { return };
        *s.seen.entry(at).or_insert(0) += 1;
    }

    pub fn capture_stack(&mut self, o: Gc<Obj>, msg: Option<&str>) {
        let name = match self.get(o, a::NAME) {
            Ok(v) if v.is_str() => v.as_str().to_string(),
            _ => "Error".into(),
        };
        let mut s = match msg {
            Some(m) if !m.is_empty() => format!("{name}: {m}"),
            _ => name,
        };
        s.push_str(&self.trace());
        let v = self.str(&s);
        self.put(o, a::STACK, v, HIDDEN);
    }
    /// Where the machine is, a line for each call.
    pub fn trace(&self) -> String {
        let mut s = String::new();
        for f in self.frames.iter().rev().take(10) {
            let (code, body) = unsafe { (&*f.code, &*f.body) };
            let at = unsafe { f.ip.offset_from(body.ops.as_ptr()) } as u32;
            let i = body.places.partition_point(|p| p.0 < at);
            let pos = if i > 0 { body.places[i - 1].1 } else { code.func.start };
            let (l, c) = code.program.source.place(pos.min(code.program.source.text.len() as u32));
            let file = &code.program.source.name;
            let name = if code.name.get() == Key::NONE { String::new() } else { self.core.text_of(code.name.get()) };
            if name.is_empty() {
                s.push_str(&format!("\n    at {file}:{l}:{c}"));
            } else {
                s.push_str(&format!("\n    at {name} ({file}:{l}:{c})"));
            }
        }
        s
    }
    #[cold]
    pub fn type_err<T>(&mut self, msg: &str) -> Res<T> {
        Err(self.error(P::TypeError, msg))
    }
    #[cold]
    pub fn range_err<T>(&mut self, msg: &str) -> Res<T> {
        Err(self.error(P::RangeError, msg))
    }
    #[cold]
    pub fn ref_err<T>(&mut self, msg: &str) -> Res<T> {
        Err(self.error(P::ReferenceError, msg))
    }
    #[cold]
    pub fn syntax_err<T>(&mut self, msg: &str) -> Res<T> {
        Err(self.error(P::SyntaxError, msg))
    }

    /// An error as text, for people.
    pub fn describe(&mut self, e: Value) -> String {
        if let Some(o) = e.to_obj() {
            if let Ok(s) = self.get(o, a::STACK) {
                if s.is_str() && o.class == Class::Error {
                    // The name or message may have been changed since.
                    let head = self.to_str(e).map(|s| s.to_string()).unwrap_or_default();
                    let s = s.as_str().to_string();
                    let lines = s.find("\n    at ").map_or("", |i| &s[i..]);
                    return head + lines;
                }
            }
        }
        if e.is_sym() {
            return self.core.text_of(e.as_sym().key);
        }
        match self.to_str(e) {
            Ok(s) => s.to_string(),
            Err(_) => "an object that cannot be turned into text".into(),
        }
    }

    // Calls.

    /// Is there room for this many registers?
    pub fn room(&self, n: usize) -> bool {
        unsafe { self.top.offset_from(self.stack) as usize + n + 64 < STACK }
    }

    /// Is there room on the machine stack for another call?
    #[inline]
    pub fn deeper(&mut self) -> Res<()> {
        if here() < self.low { self.overflow() } else { Ok(()) }
    }
    #[cold]
    pub fn overflow<T>(&mut self) -> Res<T> {
        // The error itself needs some room.
        let low = std::mem::replace(&mut self.low, 0);
        let e = self.range_err("Maximum call stack size exceeded");
        self.low = low;
        e
    }

    pub fn call(&mut self, f: Value, this: Value, args: &[Value]) -> Res {
        if !f.is_callable() {
            return self.not_callable(f);
        }
        self.enter(f, this, args, UNDEFINED)
    }
    #[cold]
    pub fn not_callable(&mut self, f: Value) -> Res {
        let s = self.show(f);
        self.type_err(&format!("{s} is not a function"))
    }
    /// A short text for a value in a message.
    pub fn show(&mut self, v: Value) -> String {
        if v.is_str() {
            let s = v.as_str().to_string();
            return if s.chars().count() > 60 { format!("\"{}...\"", s.chars().take(60).collect::<String>()) } else { format!("\"{s}\"") };
        }
        if v.is_callable() {
            return "function".into();
        }
        if v.is_obj() {
            return if v.as_obj().class == Class::Array { "[object Array]" } else { "#<Object>" }.into();
        }
        self.describe(v)
    }

    pub fn construct(&mut self, f: Value, args: &[Value], new_target: Value) -> Res {
        if !f.is_ctor() {
            let s = self.show(f);
            return self.type_err(&format!("{s} is not a constructor"));
        }
        self.enter(f, EMPTY, args, new_target)
    }
    pub fn make(&mut self, f: Value, args: &[Value]) -> Res {
        self.construct(f, args, f)
    }

    fn enter(&mut self, f: Value, this: Value, args: &[Value], new_target: Value) -> Res {
        if self.sampler.is_some() {
            self.sample();
        }
        self.deeper()?;
        let at = self.top;
        let used = unsafe { at.offset_from(self.stack) } as usize;
        if used + args.len() + 64 > STACK {
            return self.overflow();
        }
        unsafe {
            *at = f;
            *at.add(1) = this;
            // Few as they are, a call to copy them would take longer than this.
            for (i, v) in args.iter().enumerate() {
                *at.add(2 + i) = *v;
            }
            self.top = at.add(2 + args.len());
        }
        let realm = self.realm;
        let r = self.invoke(at, args.len(), new_target);
        self.top = at;
        self.realm = realm;
        r
    }

    /// Call what lies on the stack: the function, `this`, the arguments.
    fn invoke(&mut self, at: *mut Value, n: usize, new_target: Value) -> Res {
        let o = unsafe { *at }.as_obj();
        match unsafe { &(*o.0).data } {
            Data::Func(_) => {
                if let Some(v) = self.push_frame(at, n, new_target, 0, ENTRY)? {
                    return Ok(v);
                }
                self.run(None)
            }
            _ => self.call_native(at, n, new_target),
        }
    }

    /// Everything that can be called but is not written in JavaScript.
    pub fn call_native(&mut self, at: *mut Value, n: usize, new_target: Value) -> Res {
        let (f, this) = unsafe { (*at, *at.add(1)) };
        let args = Args { at: unsafe { at.add(2) }, n };
        let o = f.as_obj();
        match unsafe { &(*o.0).data } {
            Data::Native(nat) => {
                let nat: &Native = unsafe { &*(&**nat as *const Native) };
                self.deeper()?;
                let old = (self.new_target, self.callee, self.realm);
                (self.new_target, self.callee, self.realm) = (new_target, f, nat.realm);
                let r = match &nat.host {
                    None => (nat.f)(self, this, args),
                    Some(h) => h.clone()(self, this, args),
                };
                (self.new_target, self.callee, self.realm) = old;
                self.safepoint();
                r
            }
            Data::Bound(b) => {
                let list: Vec<Value> = b.args.iter().chain(args.all()).copied().collect();
                let list = List::from(list);
                let target = Value::obj(b.target);
                if new_target.is_undef() {
                    self.call(target, b.this, &list)
                } else {
                    let nt = if new_target == f { target } else { new_target };
                    self.construct(target, &list, nt)
                }
            }
            Data::Proxy(_) => self.proxy_call(o, this, args, new_target),
            _ => self.not_callable(f),
        }
    }

    /// Start a call of a function written in JavaScript. Gives a value if that was all.
    #[inline]
    pub fn push_frame(&mut self, at: *mut Value, n: usize, new_target: Value, ret: R, flags: u8) -> Res<Option<Value>> {
        let func = unsafe { *at }.as_obj();
        let Data::Func(c) = (unsafe { &(*func.0).data }) else { return Ok(None) };
        let code: &Code = unsafe { &*Rc::as_ptr(&c.code) };
        let regs = unsafe { at.add(1) };
        let mut flags = flags;
        if code.is_async {
            flags |= ASYNC;
        }
        if !new_target.is_undef() {
            flags |= NEW;
            if func.flags & DERIVED == 0 {
                let this = self.object_for(new_target, P::Object, Class::Object, Data::None)?;
                unsafe { *regs = Value::obj(this) };
                if !c.fields.is_undef() {
                    self.call(c.fields, Value::obj(this), &[])?;
                }
            }
            if code.func.scope == ScopeId::MAX {
                return self.default_ctor(func, Args { at: unsafe { regs.add(1) }, n }, new_target, unsafe { *regs }).map(Some);
            }
        } else if func.flags & CLASS_CTOR != 0 {
            let name = self.core.text_of(code.name.get());
            return self.type_err(&format!("Class constructor {name} cannot be invoked without 'new'"));
        }
        let body = match code.body.get() {
            Some(b) => b,
            None => {
                let b = crate::compiler::compile(&mut self.core, code);
                b.heat.set(self.jit.heat());
                code.body.get_or_init(|| b)
            }
        };
        let used = unsafe { regs.offset_from(self.stack) } as usize;
        if self.frames.len() >= DEPTH || used + body.nregs as usize + n + 64 > STACK {
            return self.overflow();
        }
        if body.coerce_this {
            let this = unsafe { *regs };
            if !this.is_obj() {
                // In the world of the function, not of who calls it.
                let was = std::mem::replace(&mut self.realm, c.realm);
                let o = if this.is_nullish() { Ok(c.realm.this) } else { self.to_object(this).map(Value::obj) };
                self.realm = was;
                unsafe { *regs = o? };
            }
        }
        let np = code.nparams as usize;
        let args = if body.keeps_args { unsafe { Self::keep_args(regs.add(1), n) } } else { None };
        for i in n..np {
            unsafe { *regs.add(1 + i) = UNDEFINED };
        }
        // Room was made for as many as there may be.
        debug_assert!(self.frames.len() < self.frames.capacity());
        let to = unsafe { self.frames.as_mut_ptr().add(self.frames.len()) };
        let frame = Frame {
            func,
            code,
            body,
            ip: body.ops.as_ptr(),
            regs,
            env: c.env,
            new_target,
            realm: c.realm,
            ret,
            flags,
            args,
            coro: None,
            native: self.jit.stub,
        };
        unsafe {
            to.write(frame);
            self.frames.set_len(self.frames.len() + 1);
        }
        self.realm = c.realm;
        self.top = unsafe { regs.add(body.nregs as usize) };
        self.safepoint();
        Ok(None)
    }

    /// Start a call of a function that needs nothing special: one that was run before, is not the
    /// constructor of a class, keeps no `arguments`, and has the `this` it wants. Gives its code,
    /// or nothing if `push_frame` has to see to the call.
    ///
    /// # Safety
    /// As for `push_frame`: `at` is a place on the stack of this machine where `func`, a function
    /// written in JavaScript of which `c` is the closure, `this` and `n` arguments lie. The frame is
    /// written past the length of `frames`, which has room for `DEPTH` of them and more.
    ///
    /// Not part of the loop of the interpreter: there it took registers of the processor from
    /// the instructions that do arithmetic, which then ran slower than the calls ran faster.
    #[inline(never)]
    pub unsafe fn quick_frame(&mut self, func: Gc<Obj>, c: &Closure, at: *mut Value, n: usize, ret: R) -> Option<&'static Body> {
        unsafe {
            let code: &'static Code = &*Rc::as_ptr(&c.code);
            let body = code.body.get()?;
            let regs = at.add(1);
            let depth = self.frames.len();
            if !body.quick || func.flags & CLASS_CTOR != 0 || (body.coerce_this && !(*regs).is_obj()) || depth >= DEPTH || regs.wrapping_add(body.nregs as usize + n) > self.limit {
                return None;
            }
            for i in n..code.nparams as usize {
                *regs.add(1 + i) = UNDEFINED;
            }
            let frame = Frame { func, code, body, ip: body.ops.as_ptr(), regs, env: c.env, new_target: UNDEFINED, realm: c.realm, ret, flags: 0, args: None, coro: None, native: self.jit.stub };
            self.frames.as_mut_ptr().add(depth).write(frame);
            self.frames.set_len(depth + 1);
            self.realm = c.realm;
            self.top = regs.add(body.nregs as usize);
            self.safepoint();
            Some(body)
        }
    }

    /// The arguments of a call as they are now, for a function that uses `arguments` or has a rest
    /// parameter.
    ///
    /// # Safety
    /// `n` arguments lie at `at`.
    #[inline(never)]
    unsafe fn keep_args(at: *const Value, n: usize) -> Option<Box<[Value]>> {
        Some(unsafe { std::slice::from_raw_parts(at, n) }.into())
    }

    /// Start `new f(..)` for a function that needs nothing special, and that made objects
    /// before, so that the shape they start with is known: `this` is a new object of that shape.
    /// Gives the code of the function, or nothing if `push_frame` has to see to it.
    ///
    /// # Safety
    /// As for `quick_frame`.
    #[inline(never)]
    pub unsafe fn quick_new(&mut self, func: Gc<Obj>, c: &Closure, at: *mut Value, n: usize, ret: R) -> Option<&'static Body> {
        unsafe {
            let code: &'static Code = &*Rc::as_ptr(&c.code);
            let body = code.body.get()?;
            let regs = at.add(1);
            let depth = self.frames.len();
            if func.flags & DERIVED != 0 || !c.fields.is_undef() || depth >= DEPTH || regs.wrapping_add(body.nregs as usize + n) > self.limit {
                return None;
            }
            // Its `prototype` is still the object that those it made inherit from?
            let shape = c.made?;
            let e = &self.found[(func.shape.0 as usize >> 4 ^ a::PROTOTYPE.0 as usize) % FOUND];
            if e.shape != func.shape.0 || e.key != a::PROTOTYPE || e.epoch != self.epoch || !e.holder.is_null() || Some(func.slot(e.slot as usize)) != shape.proto.map(Value::obj) {
                return None;
            }
            let this = self.core.heap.obj(Class::Object, shape, Data::None);
            *regs = Value::obj(this);
            // Constructors that hand their `arguments` on are what older class libraries make. No
            // constructor is an async function, so nothing else of what `quick` tells matters.
            let args = if body.keeps_args { Self::keep_args(regs.add(1), n) } else { None };
            for i in n..code.nparams as usize {
                *regs.add(1 + i) = UNDEFINED;
            }
            let frame = Frame { func, code, body, ip: body.ops.as_ptr(), regs, env: c.env, new_target: Value::obj(func), realm: c.realm, ret, flags: NEW, args, coro: None, native: self.jit.stub };
            self.frames.as_mut_ptr().add(depth).write(frame);
            self.frames.set_len(depth + 1);
            self.realm = c.realm;
            self.top = regs.add(body.nregs as usize);
            self.safepoint();
            Some(body)
        }
    }

    /// The constructor of a class that has none written.
    fn default_ctor(&mut self, func: Gc<Obj>, args: Args, new_target: Value, this: Value) -> Res {
        if func.flags & DERIVED == 0 {
            return Ok(this);
        }
        self.top = unsafe { args.at.add(args.n) as *mut Value }.max(self.top);
        let parent = Value::or_null(func.proto());
        let o = self.construct(parent, args.all(), new_target)?;
        let fields = func.closure().map_or(UNDEFINED, |c| c.fields);
        if !fields.is_undef() {
            self.call(fields, o, &[])?;
        }
        Ok(o)
    }

    /// The frame of the function that runs, of which there is one.
    #[inline(always)]
    pub fn top_frame(&mut self) -> *mut Frame {
        debug_assert!(!self.frames.is_empty());
        unsafe { self.frames.as_mut_ptr().add(self.frames.len() - 1) }
    }

    /// Leave a function whose frame is of no more use.
    #[inline(always)]
    pub fn drop_frame(&mut self) {
        let n = self.frames.len() - 1;
        unsafe {
            self.frames.set_len(n);
            let f = self.frames.as_mut_ptr().add(n);
            if (*f).args.is_some() {
                (*f).args = None;
            }
            if n > 0 {
                let p = &*f.sub(1);
                self.realm = p.realm;
                self.top = p.regs.add((*p.body).nregs as usize);
            }
        }
    }

    pub fn pop_frame(&mut self) -> Frame {
        let f = self.frames.pop().expect("a frame to leave");
        if let Some(p) = self.frames.last() {
            self.realm = p.realm;
            self.top = unsafe { p.regs.add((*p.body).nregs as usize) };
        }
        f
    }

    // Running source.

    pub fn parse(&mut self, text: Vec<u16>, name: &str, opts: Options) -> Res<Rc<Program>> {
        let src = Rc::new(Source::new(text, name));
        match parse(&mut self.core, src.clone(), opts) {
            Ok(p) => Ok(Rc::new(p)),
            Err((m, pos)) => {
                let e = self.error(P::SyntaxError, &m);
                let (l, c) = src.place(if pos == u32::MAX { 0 } else { pos });
                let s = self.str(&format!("SyntaxError: {m}\n    at {name}:{l}:{c}"));
                self.put(e.as_obj(), a::STACK, s, HIDDEN);
                Err(e)
            }
        }
    }

    /// Run a script in the current realm.
    pub fn eval(&mut self, text: &str, name: &str) -> Res {
        self.eval_units(text.encode_utf16().collect(), name)
    }
    pub fn eval_units(&mut self, text: Vec<u16>, name: &str) -> Res {
        let p = self.parse(text, name, Options { module: false, strict: false, outer: None, eval: false })?;
        self.run_script(p)
    }
    /// Run a script that has been read before.
    pub fn run_script(&mut self, p: Rc<Program>) -> Res {
        self.declare_globals(&p)?;
        self.run_program(p, UNDEFINED, UNDEFINED)
    }
    pub fn run_program(&mut self, p: Rc<Program>, env: Value, this: Value) -> Res {
        let Some(main) = p.main.clone() else { return Ok(UNDEFINED) };
        let f = self.closure(Rc::new(Code::new(main, p)), env);
        self.call(Value::obj(f), this, &[])
    }

    /// Make the variables and functions that a script declares.
    fn declare_globals(&mut self, p: &Rc<Program>) -> Res<()> {
        let s = &p.scopes[0];
        let global = self.realm.global;
        for d in &s.vars {
            let old = self.realm.lex_map.contains_key(&d.name);
            let bad = if d.kind.lexical() { old || self.get_own(global, d.name)?.is_some_and(|p| p.flags & CONFIGURABLE == 0) } else { old };
            if bad {
                let n = self.core.text_of(d.name);
                return self.syntax_err(&format!("Identifier '{n}' has already been declared"));
            }
        }
        for d in &s.vars {
            if d.kind.lexical() {
                let mut r = self.realm;
                r.lex.push(EMPTY);
                let i = r.lex.len() as u32 - 1;
                r.lex_map.insert(d.name, (i, d.kind == Kind::Const));
                self.epoch += 1;
            } else if self.get_own(global, d.name)?.is_none() {
                self.put(global, d.name, UNDEFINED, WRITABLE | ENUMERABLE);
            }
        }
        for f in &s.funcs {
            let o = self.closure(Rc::new(Code::new(f.clone(), p.clone())), UNDEFINED);
            self.declare_func(global, *f.name.get().unwrap_or(&Key::NONE), Value::obj(o), WRITABLE | ENUMERABLE)?;
        }
        Ok(())
    }
    pub fn declare_func(&mut self, global: Gc<Obj>, name: Key, f: Value, flags: u8) -> Res<()> {
        match self.get_own(global, name)? {
            Some(d) if d.flags & CONFIGURABLE == 0 => {
                if d.flags & (WRITABLE | ENUMERABLE) != WRITABLE | ENUMERABLE {
                    let n = self.core.text_of(name);
                    return self.type_err(&format!("Cannot redefine property: {n}"));
                }
                self.set(global, name, f)?;
            }
            _ => {
                self.put(global, name, f, flags);
            }
        }
        Ok(())
    }

    /// Do what promises and the like have left to do.
    pub fn run_jobs(&mut self) {
        let was = std::mem::replace(&mut self.at_jobs, true);
        while let Some(j) = self.jobs.pop_front() {
            if let Err(e) = self.run_job(j) {
                self.uncaught.push((UNDEFINED, e));
            }
            if self.stopping {
                self.jobs.clear();
            }
        }
        self.at_jobs = was;
    }

    /// The same, after a function of a script was called from outside: only if no script is still
    /// running, and none of the jobs. `platform`: is this the source of code that does not count?
    pub fn rest(&mut self, platform: impl Fn(&str) -> bool) {
        if !self.jobs.is_empty() && !self.at_jobs && self.frames.iter().all(|f| platform(&unsafe { &*f.code }.program.source.name)) {
            self.run_jobs();
        }
    }

    /// Asked now and then by loops.
    #[cold]
    #[inline(never)]
    pub fn tick(&mut self) -> Res<()> {
        self.fuel = 1 << if self.sampler.is_some() { 8 } else { 14 };
        self.sample();
        if let Some(mut f) = self.interrupt.take() {
            let go = f();
            self.interrupt = Some(f);
            if !go {
                self.stopping = true;
                return self.range_err("Script stopped: it took too long");
            }
        }
        Ok(())
    }
}

impl Default for Vm {
    fn default() -> Self {
        Vm::new()
    }
}

pub const BLACK_: u8 = 2;
