//! The heap: cells of each kind lie in blocks of their own, and a mark and sweep collector finds
//! what is still needed. Pointers on the machine stack are found by looking at everything there
//! that could be one, so Rust code need not say what it holds.

use crate::value::*;
use crate::atoms::QuickSet;
use std::cell::{Cell, RefCell};
use std::marker::PhantomData;
use std::ptr::null_mut;
use std::rc::Rc;

const BLOCK: usize = 1 << 16;

/// Set in the mark byte of every cell that is in use.
pub const LIVE: u8 = 1;
const BLACK: u8 = 2;

/// How many bytes are made between two collections at least.
const YOUNG: usize = 24 << 20;

/// Empty blocks, for whichever kind of cell needs one next. Memory that the system gives has to be
/// made anew each time, which takes longer than all else about a new cell.
struct Spare {
    blocks: RefCell<Vec<*mut u8>>,
    /// More than these go back to the system.
    most: Cell<usize>,
}

impl Spare {
    fn layout() -> std::alloc::Layout {
        std::alloc::Layout::from_size_align(BLOCK, BLOCK).unwrap()
    }
    fn take(&self) -> *mut u8 {
        if let Some(b) = self.blocks.borrow_mut().pop() {
            return b;
        }
        // SAFETY: the size is not zero.
        let b = unsafe { std::alloc::alloc(Self::layout()) };
        assert!(!b.is_null(), "out of memory");
        b
    }
    /// # Safety
    /// The block came from `take`, and nobody looks at what was in it any more.
    unsafe fn give(&self, b: *mut u8) {
        let mut l = self.blocks.borrow_mut();
        if l.len() < self.most.get() {
            l.push(b);
        } else {
            unsafe { std::alloc::dealloc(b, Self::layout()) };
        }
    }
}

impl Drop for Spare {
    fn drop(&mut self) {
        for &b in self.blocks.get_mut().iter() {
            // SAFETY: only `take` makes blocks, and those here are nobody else's.
            unsafe { std::alloc::dealloc(b, Self::layout()) };
        }
    }
}

pub struct Arena<T> {
    blocks: Vec<*mut u8>,
    /// Free cells one after the other, of which the next is taken, and where they end. What lies in
    /// them says nothing until `settle`.
    next: *mut u8,
    end: *mut u8,
    /// More such stretches, from one address up to another. Their marks are clear.
    free: Vec<(*mut u8, *mut u8)>,
    known: QuickSet<usize>,
    spare: Rc<Spare>,
    /// How many cells the last collection left.
    live: usize,
    kind: PhantomData<T>,
}

/// Where the first cell of a block is.
const START: usize = 64;

impl<T> Arena<T> {
    const SIZE: usize = size_of::<T>().next_multiple_of(16);
    const FIT: usize = (BLOCK - START) / Self::SIZE;

    fn new(spare: &Rc<Spare>) -> Self {
        Arena { blocks: Vec::new(), next: null_mut(), end: null_mut(), free: Vec::new(), known: QuickSet::default(), spare: spare.clone(), live: 0, kind: PhantomData }
    }
    /// Find a stretch of free cells.
    #[inline(never)]
    fn more(&mut self) {
        (self.next, self.end) = match self.free.pop() {
            Some(s) => s,
            None => {
                let b = self.spare.take();
                self.blocks.push(b);
                self.known.insert(b as usize);
                // SAFETY: `FIT` cells after `START` fit into a block.
                unsafe { (b.add(START), b.add(START + Self::FIT * Self::SIZE)) }
            }
        };
    }
    #[inline]
    pub fn alloc(&mut self, v: T) -> Gc<T> {
        if self.next == self.end {
            self.more();
        }
        let p = self.next as *mut T;
        // SAFETY: `next` is a free cell, as it is not `end`, and `more` never gives an empty stretch.
        // Stretches are a whole number of cells, so the cell after it is another or `end`. Cells
        // have room for a `T`, at addresses that are multiples of 16.
        unsafe {
            self.next = self.next.add(Self::SIZE);
            p.write(v);
        }
        Gc(p)
    }
    /// Clear the marks of the cells that `next` would go on with: from here on the mark of every cell
    /// in a block tells whether it is in use. The cells are found again by `sweep`.
    fn settle(&mut self) {
        while self.next != self.end {
            // SAFETY: as in `alloc`. The mark is the first byte of every kind of cell.
            unsafe {
                *self.next = 0;
                self.next = self.next.add(Self::SIZE);
            }
        }
    }
    /// The cell in use that an address is in, if there is one. Only after `settle`.
    fn at(&self, addr: usize) -> Option<Gc<T>> {
        let b = addr & !(BLOCK - 1);
        if !self.known.contains(&b) || addr < b + START {
            return None;
        }
        let i = (addr - b - START) / Self::SIZE;
        if i >= Self::FIT {
            return None;
        }
        let p = (b + START + i * Self::SIZE) as *mut T;
        // The mark is the first byte of every kind of cell.
        (unsafe { *(p as *const u8) } & LIVE != 0).then_some(Gc(p))
    }
    /// Free the cells that are not marked. Only after `settle`.
    fn sweep(&mut self) {
        self.free.clear();
        self.live = 0;
        let mut blocks = std::mem::take(&mut self.blocks);
        blocks.retain(|&b| {
            let start = unsafe { b.add(START) };
            // Where the stretch of free cells began that this is in.
            let mut from: *mut u8 = null_mut();
            for i in 0..Self::FIT {
                let p = unsafe { start.add(i * Self::SIZE) };
                let m = unsafe { *p };
                if m & BLACK != 0 {
                    unsafe { *p = LIVE };
                    self.live += 1;
                    if !from.is_null() {
                        self.free.push((from, p));
                        from = null_mut();
                    }
                    continue;
                }
                if m & LIVE != 0 {
                    unsafe {
                        std::ptr::drop_in_place(p as *mut T);
                        *p = 0;
                    }
                }
                if from.is_null() {
                    from = p;
                }
            }
            if from == start {
                self.known.remove(&(b as usize));
                // SAFETY: every cell in it is free, and it is in no list of this arena now.
                unsafe { self.spare.give(b) };
                return false;
            }
            if !from.is_null() {
                self.free.push((from, unsafe { start.add(Self::FIT * Self::SIZE) }));
            }
            true
        });
        self.blocks = blocks;
    }
}

impl<T> Drop for Arena<T> {
    fn drop(&mut self) {
        self.settle();
        for &b in &self.blocks {
            for i in 0..Self::FIT {
                let p = unsafe { b.add(START + i * Self::SIZE) };
                if unsafe { *p } & LIVE != 0 {
                    unsafe { std::ptr::drop_in_place(p as *mut T) };
                }
            }
            unsafe { std::alloc::dealloc(b, Spare::layout()) };
        }
    }
}

thread_local! {
    static LISTS: RefCell<Vec<*const Vec<Value>>> = const { RefCell::new(Vec::new()) };
}

/// Values held by Rust code outside the stack, known to the collector.
pub struct List {
    #[allow(clippy::box_collection)]
    v: Box<Vec<Value>>,
}

impl List {
    pub fn new() -> List {
        List::from(Vec::new())
    }
    pub fn from(v: Vec<Value>) -> List {
        let v = Box::new(v);
        LISTS.with(|l| l.borrow_mut().push(&*v));
        List { v }
    }
}

impl Default for List {
    fn default() -> Self {
        List::new()
    }
}

impl std::ops::Deref for List {
    type Target = Vec<Value>;
    fn deref(&self) -> &Vec<Value> {
        &self.v
    }
}

impl std::ops::DerefMut for List {
    fn deref_mut(&mut self) -> &mut Vec<Value> {
        &mut self.v
    }
}

impl Drop for List {
    fn drop(&mut self) {
        let p: *const Vec<Value> = &*self.v;
        LISTS.with(|l| {
            let mut l = l.borrow_mut();
            if let Some(i) = l.iter().rposition(|&x| x == p) {
                l.swap_remove(i);
            }
        });
    }
}

pub struct Heap {
    pub objs: Arena<Obj>,
    pub strs: Arena<Str>,
    pub envs: Arena<Env>,
    pub shapes: Arena<Shape>,
    pub syms: Arena<Sym>,
    pub bigs: Arena<Big>,
    pub realms: Arena<crate::realm::Realm>,
    /// Bytes taken since the last collection, roughly, and how many make the next one due.
    pub since: usize,
    pub limit: usize,
    spare: Rc<Spare>,
    /// What was found to be pointed to and is yet to be looked at.
    todo: Vec<Value>,
    /// Weak maps, sets and references, to be cleared of the dead.
    weak: Vec<Gc<Obj>>,
}

impl Heap {
    pub fn new() -> Heap {
        let spare = Rc::new(Spare { blocks: RefCell::default(), most: Cell::new(0) });
        Heap {
            objs: Arena::new(&spare),
            strs: Arena::new(&spare),
            envs: Arena::new(&spare),
            shapes: Arena::new(&spare),
            syms: Arena::new(&spare),
            bigs: Arena::new(&spare),
            realms: Arena::new(&spare),
            since: 0,
            limit: YOUNG,
            spare,
            todo: Vec::new(),
            weak: Vec::new(),
        }
    }

    #[inline]
    pub fn str(&mut self, text: Text, len: usize) -> Gc<Str> {
        self.since += 48 + match &text {
            Text::One(b) => b.len(),
            Text::Two(b) => b.len() * 2,
            Text::Rope(..) => 0,
        };
        self.strs.alloc(Str { mark: LIVE, key: Key::NONE, len: len as u32, text })
    }

    #[inline]
    pub fn env(&mut self, parent: Value, n: usize) -> Gc<Env> {
        self.since += 64;
        let mut e = self.envs.alloc(Env { mark: LIVE, n: n as u32, parent, slots: std::ptr::null_mut(), inline: [UNDEFINED; 4] });
        if n > 4 {
            let mut v = vec![UNDEFINED; n];
            debug_assert_eq!(v.capacity(), n);
            e.slots = v.as_mut_ptr();
            std::mem::forget(v);
            self.since += n * 8;
        } else {
            e.slots = unsafe { &raw mut (*e.0).inline as *mut Value };
        }
        e
    }

    #[inline]
    pub fn obj(&mut self, class: Class, shape: Gc<Shape>, data: Data) -> Gc<Obj> {
        self.since += 128;
        let mut o = self.objs.alloc(Obj {
            mark: LIVE,
            class,
            flags: EXTENSIBLE,
            len: 0,
            shape,
            slots: std::ptr::null_mut(),
            cap: INLINE as u32,
            inline: [UNDEFINED; INLINE],
            elems: Vec::new(),
            data,
        });
        o.slots = unsafe { &raw mut (*o.0).inline as *mut Value };
        o
    }

    /// Mark what a value points to: not at once, but when `drain` comes to it. The cell is not
    /// looked at here, since it is most likely not in the processor's cache, and waiting for
    /// one cell after another is what marking a large heap would mostly consist of.
    #[inline]
    pub fn mark(&mut self, v: Value) {
        if v.is_cell() {
            self.todo.push(v);
        }
    }

    #[inline]
    pub fn mark_obj(&mut self, o: Gc<Obj>) {
        self.todo.push(Value::obj(o));
    }

    /// Mark the cell that a value points to, and find what it points to in turn.
    fn visit(&mut self, v: Value) {
        if v.is_obj() {
            let mut o = v.as_obj();
            if o.mark & BLACK == 0 {
                o.mark |= BLACK;
                self.scan(o);
            }
        } else if v.is_str() {
            self.mark_str(v.as_str());
        } else if v.is_env() {
            self.mark_env(v.as_env());
        } else if v.is_sym() {
            let mut s = v.as_sym();
            if s.mark & BLACK == 0 {
                s.mark |= BLACK;
                self.mark(s.about);
            }
        } else if v.is_big() {
            v.as_big().mark |= BLACK;
        }
    }

    fn mark_str(&mut self, mut s: Gc<Str>) {
        // Ropes can be deep: a loop, not recursion.
        if s.mark & BLACK != 0 {
            return;
        }
        s.mark |= BLACK;
        if let Text::Rope(..) = s.text {
            let mut todo = vec![s];
            while let Some(s) = todo.pop() {
                if let Text::Rope(a, b) = s.text {
                    for mut x in [a, b] {
                        if x.mark & BLACK == 0 {
                            x.mark |= BLACK;
                            todo.push(x);
                        }
                    }
                }
            }
        }
    }

    pub fn mark_env(&mut self, mut e: Gc<Env>) {
        loop {
            if e.mark & BLACK != 0 {
                return;
            }
            e.mark |= BLACK;
            for i in 0..e.n as usize {
                let v = e.get(i);
                // Through other scopes only as deep as closures nest, which is not much.
                self.mark(v);
            }
            if !e.parent.is_env() {
                self.mark(e.parent);
                return;
            }
            e = e.parent.as_env();
        }
    }

    pub fn mark_shape(&mut self, mut s: Gc<Shape>) {
        loop {
            if s.mark & BLACK != 0 {
                return;
            }
            s.mark |= BLACK;
            if let Some(p) = s.proto {
                self.mark_obj(p);
            }
            match s.parent {
                Some(p) => s = p,
                None => return,
            }
        }
    }

    pub fn mark_realm(&mut self, mut r: Gc<crate::realm::Realm>) {
        if r.mark & BLACK == 0 {
            r.mark |= BLACK;
            r.trace(self);
        }
    }

    fn scan(&mut self, o: Gc<Obj>) {
        self.mark_shape(o.shape);
        for i in 0..(o.shape.count as usize).min(o.cap as usize) {
            self.mark(o.slot(i));
        }
        for &v in &o.elems {
            self.mark(v);
        }
        match unsafe { &(*o.0).data } {
            Data::None | Data::Date(_) | Data::Temporal(_) | Data::Host(_) => {}
            Data::Func(f) => {
                self.mark(f.env);
                self.mark(f.home);
                self.mark(f.fields);
                self.mark_realm(f.realm);
                if let Some(s) = f.made {
                    self.mark_shape(s);
                }
                f.code.trace(self);
            }
            Data::Native(n) => {
                self.mark_realm(n.realm);
                n.data.iter().for_each(|&v| self.mark(v));
            }
            Data::Bound(b) => {
                self.mark_obj(b.target);
                self.mark(b.this);
                b.args.iter().for_each(|&v| self.mark(v));
            }
            Data::Prim(v) => self.mark(*v),
            Data::Regex(r) => self.mark_str(r.source),
            Data::Map(m) => m.trace(self),
            Data::Weak(_) => self.weak.push(o),
            Data::Promise(p) => p.trace(self),
            Data::Gen(g) => g.trace(self),
            Data::Proxy(p) => {
                self.mark(p.0);
                self.mark(p.1);
            }
            Data::Buffer(_) => {}
            Data::Typed(t) => self.mark_obj(t.buffer),
            Data::Iter(i) => i.trace(self),
            Data::ForIn(f) => self.mark_obj(f.2),
            Data::Args(a) => self.mark_env(a.0),
            Data::Namespace(n) => n.trace(self),
        }
    }

    /// A collection begins: nothing is made until it ends.
    pub fn settle(&mut self) {
        self.objs.settle();
        self.strs.settle();
        self.envs.settle();
        self.shapes.settle();
        self.syms.settle();
        self.bigs.settle();
        self.realms.settle();
    }

    /// Look at everything that waits to be marked, and at what that leads to. Each cell is
    /// asked for from memory some steps before it is looked at, so that several are on their
    /// way at a time.
    pub fn drain(&mut self) {
        const AHEAD: usize = 16;
        let mut ring = [UNDEFINED; AHEAD];
        let mut at = 0;
        let mut held = 0;
        loop {
            let Some(v) = self.todo.pop() else {
                if held == 0 {
                    break;
                }
                for i in 0..AHEAD {
                    let v = std::mem::replace(&mut ring[(at + i) % AHEAD], UNDEFINED);
                    self.visit(v);
                }
                held = 0;
                continue;
            };
            fetch(v);
            let old = std::mem::replace(&mut ring[at], v);
            at = (at + 1) % AHEAD;
            if old.is_cell() {
                self.visit(old);
            } else {
                held += 1;
            }
        }
    }

    /// Mark whatever cell a word may point to.
    pub fn mark_word(&mut self, w: u64) {
        let v = Value(w);
        let addr = (w & 0x0000_ffff_ffff_ffff) as usize;
        if addr < BLOCK || (w >> 48 != 0 && !v.is_obj() && !v.is_str() && !v.is_env() && !v.is_sym() && !v.is_big()) {
            return;
        }
        if let Some(o) = self.objs.at(addr) {
            self.mark_obj(o);
        } else if let Some(s) = self.strs.at(addr) {
            self.mark_str(s);
        } else if let Some(e) = self.envs.at(addr) {
            self.mark_env(e);
        } else if let Some(s) = self.shapes.at(addr) {
            self.mark_shape(s);
        } else if let Some(s) = self.syms.at(addr) {
            self.mark(Value::sym(s));
        } else if let Some(mut b) = self.bigs.at(addr) {
            b.mark |= BLACK;
        } else if let Some(r) = self.realms.at(addr) {
            self.mark_realm(r);
        }
    }

    /// Mark what the machine stack holds, from here to where the engine was entered.
    #[inline(never)]
    pub fn mark_stack(&mut self, base: usize) {
        let mut regs = [0u64; 48];
        spill(&mut regs);
        std::hint::black_box(&regs);
        let mut at = regs.as_ptr() as usize & !7;
        for r in regs {
            self.mark_word(r);
        }
        while at < base {
            let w = unsafe { std::ptr::read_volatile(at as *const u64) };
            self.mark_word(w);
            at += 8;
        }
        self.drain();
    }

    pub fn mark_lists(&mut self) {
        let lists: Vec<_> = LISTS.with(|l| l.borrow().clone());
        for l in lists {
            for &v in unsafe { &*l } {
                self.mark(v);
            }
        }
        self.drain();
    }

    pub fn is_marked(v: Value) -> bool {
        if v.is_obj() {
            v.as_obj().mark & BLACK != 0
        } else if v.is_sym() {
            v.as_sym().mark & BLACK != 0
        } else {
            true
        }
    }

    /// Weak maps keep their values only for keys that live: mark until nothing is added. Gives
    /// back the finalizer jobs that fell due: callback and held value.
    fn weaken(&mut self) -> Vec<(Value, Value)> {
        loop {
            let mut more = false;
            let seen = self.weak.len();
            for i in 0..seen {
                if let Some(w) = self.weak[i].weak() {
                    more |= w.trace(self);
                }
            }
            self.drain();
            if !more && self.weak.len() == seen {
                break;
            }
        }
        let mut due = Vec::new();
        for o in std::mem::take(&mut self.weak) {
            if let Some(w) = o.weak() {
                w.clear_dead(&mut due);
            }
        }
        for &(a, b) in &due {
            self.mark(a);
            self.mark(b);
        }
        self.drain();
        due
    }

    /// Everything that can be reached is marked: see to what is weak.
    pub fn finish(&mut self) -> Vec<(Value, Value)> {
        let due = self.weaken();
        for &b in &self.shapes.blocks {
            for i in 0..Arena::<Shape>::FIT {
                let p = unsafe { b.add(START + i * Arena::<Shape>::SIZE) };
                if unsafe { *p } & BLACK != 0 {
                    let s = unsafe { &mut *(p as *mut Shape) };
                    s.next.retain(|n| n.2.mark & BLACK != 0);
                }
            }
        }
        due
    }

    /// Free what is not marked. Tables with weak entries have been cleaned.
    pub fn sweep(&mut self) {
        // The list of what waited to be marked keeps its room for the next time, unless it
        // grew large: an array of very many references has every one of them wait at once.
        if self.todo.capacity() > 1 << 16 {
            self.todo = Vec::new();
        }
        // Enough for all that is made until the next time, or for a good part of it.
        let blocks = self.objs.blocks.len() + self.strs.blocks.len() + self.envs.blocks.len() + self.shapes.blocks.len();
        self.spare.most.set((YOUNG / BLOCK).max(blocks / 4));
        self.realms.sweep();
        self.objs.sweep();
        self.strs.sweep();
        self.envs.sweep();
        self.shapes.sweep();
        self.syms.sweep();
        self.bigs.sweep();
        let kept = self.objs.live * 128 + self.strs.live * 64 + self.envs.live * 64;
        self.since = 0;
        self.limit = kept.max(YOUNG);
    }
}

impl Default for Heap {
    fn default() -> Self {
        Heap::new()
    }
}

/// Ask for the cell that a value points to, to have it at hand shortly.
#[inline(always)]
fn fetch(v: Value) {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::{_MM_HINT_T0, _mm_prefetch};
        let p = v.cell() as *const i8;
        // SAFETY: a hint to the processor that reads and writes nothing and cannot fault,
        // whatever the address is; every x86-64 processor knows it. An object is two cache
        // lines long.
        #[allow(unused_unsafe)]
        unsafe {
            _mm_prefetch(p, _MM_HINT_T0);
            _mm_prefetch(p.wrapping_add(64), _MM_HINT_T0);
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    let _ = v;
}

/// Copy the registers that a call preserves, which may be all that holds a pointer.
#[inline(always)]
fn spill(to: &mut [u64; 48]) {
    let p = to.as_mut_ptr();
    #[cfg(target_arch = "x86_64")]
    unsafe {
        std::arch::asm!(
            "mov [{p}], rbx", "mov [{p} + 8], rbp", "mov [{p} + 16], r12", "mov [{p} + 24], r13",
            "mov [{p} + 32], r14", "mov [{p} + 40], r15", "mov [{p} + 48], rsi", "mov [{p} + 56], rdi",
            "movups [{p} + 64], xmm6", "movups [{p} + 80], xmm7", "movups [{p} + 96], xmm8", "movups [{p} + 112], xmm9",
            "movups [{p} + 128], xmm10", "movups [{p} + 144], xmm11", "movups [{p} + 160], xmm12", "movups [{p} + 176], xmm13",
            "movups [{p} + 192], xmm14", "movups [{p} + 208], xmm15",
            p = in(reg) p, options(nostack, preserves_flags)
        );
    }
    #[cfg(target_arch = "aarch64")]
    unsafe {
        std::arch::asm!(
            "stp x19, x20, [{p}]", "stp x21, x22, [{p}, #16]", "stp x23, x24, [{p}, #32]", "stp x25, x26, [{p}, #48]",
            "stp x27, x28, [{p}, #64]", "str x29, [{p}, #80]",
            "stp d8, d9, [{p}, #96]", "stp d10, d11, [{p}, #112]", "stp d12, d13, [{p}, #128]", "stp d14, d15, [{p}, #144]",
            p = in(reg) p, options(nostack, preserves_flags)
        );
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    compile_error!("the collector needs to know which registers to look in on this machine");
}
