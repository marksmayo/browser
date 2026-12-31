//! What machine code asks Rust to do.
//!
//! All of these get the machine and the instruction they are about, and find the registers through
//! the frame on top. They are `extern "C"`: a panic in one ends the program, and never comes to
//! the code that called it.
//!
//! # Safety
//! Only machine code calls them, with the machine that runs it and an instruction of the function
//! whose frame is on top. No reference into the machine is alive in that code, so the one made here
//! is the only one.

use crate::code::*;
use crate::value::*;
use crate::vm::Vm;

/// Go on with the next instruction, or where this one jumps to; or something was thrown, which
/// `Jit::value` holds.
const DONE: u64 = 0;
const JUMP: u64 = 1;
const FAIL: u64 = 2;

/// The machine and the registers of the frame on top, which is told where it is.
macro_rules! frame {
    ($vm:ident, $ip:ident, $regs:ident) => {
        // SAFETY of all three: see above. A register that an instruction names lies in its frame.
        let $vm = unsafe { &mut *$vm };
        let $regs = unsafe {
            let f = $vm.frames.as_mut_ptr().add($vm.frames.len() - 1);
            (*f).ip = $ip.add(1);
            (*f).regs
        };
        #[allow(unused_macros)]
        macro_rules! r {
            ($i:expr) => {
                *unsafe { &mut *$regs.add($i as usize) }
            };
        }
    };
}

impl Vm {
    fn failed(&mut self, e: Value) -> u64 {
        self.jit.value = e;
        FAIL
    }
    fn done(&mut self, r: Res<()>) -> u64 {
        match r {
            Ok(()) => DONE,
            Err(e) => self.failed(e),
        }
    }
    fn stub_at(&self, f: impl Fn(&super::baseline::Stubs) -> u32) -> *const u8 {
        let s = self.jit.shared.as_ref().expect("machine code is running");
        s.stubs.at(f(&s.stubs))
    }
    fn strict(&self) -> bool {
        // SAFETY: the code of a frame lives as long as the function in it.
        self.frames.last().is_some_and(|f| unsafe { (*f.code).strict })
    }

    // Where machine code goes on after a call.

    fn go_throw(&mut self, e: Value) -> *const u8 {
        self.jit.value = e;
        self.jit.frame = self.top_frame();
        self.stub_at(|s| s.throw)
    }
    /// The call is done: back to who waits for it.
    fn go_result(&mut self, v: Value) -> *const u8 {
        self.jit.value = v;
        self.jit.frame = self.top_frame();
        // SAFETY: the frame on top, and there is one: that of the caller.
        unsafe { (*self.jit.frame).native }
    }
    /// A frame was made for the function called: into its code, if it has any.
    fn go_start(&mut self) -> *const u8 {
        self.jit.frame = self.top_frame();
        // SAFETY: the frame just made, whose function keeps its code.
        let (code, body, ip) = unsafe {
            let f = &*self.jit.frame;
            (&*f.code, &*f.body, f.ip)
        };
        if let Some(at) = self.native_at(body, ip) {
            return at;
        }
        let h = body.heat.get();
        if h > 0 {
            body.heat.set(h - 1);
        } else if let Some(at) = self.hot(code, body, ip) {
            return at;
        }
        self.stub_at(|s| s.on)
    }
}

/// Have the interpreter do one instruction.
pub unsafe extern "C" fn one(vm: *mut Vm, ip: *const Op) -> u64 {
    let vm = unsafe { &mut *vm };
    let f = vm.top_frame();
    unsafe { (*f).ip = ip };
    match vm.run_one() {
        Ok(_) => if unsafe { (*f).ip == ip.add(1) } { DONE } else { JUMP },
        Err(e) => vm.failed(e),
    }
}

/// The instructions that mostly make something, without the way through the interpreter.
pub unsafe extern "C" fn make(vm: *mut Vm, ip: *const Op) -> u64 {
    frame!(vm, ip, regs);
    let env = |vm: &Vm, e: R| if e == u16::MAX { unsafe { (*vm.frames.as_ptr().add(vm.frames.len() - 1)).env } } else { r!(e) };
    match unsafe { *ip } {
        Op::InstanceOf(d, x, y) => match vm.instance_quick(r!(x), r!(y)) {
            Some(b) => r!(d) = Value::bool(b),
            None => return unsafe { one(vm, ip) },
        },
        Op::TypeOf(d, x) => {
            let k = vm.type_of(r!(x));
            r!(d) = vm.core.atoms.list[k.0 as usize];
        }
        Op::MakeArgs(d, e) => {
            let env = if e == u16::MAX { UNDEFINED } else { r!(e) };
            r!(d) = vm.make_arguments(env);
        }
        Op::NewEnv(d, p, n) => {
            let parent = if p == u16::MAX { UNDEFINED } else { r!(p) };
            let mut e = vm.core.heap.env(parent, n as usize);
            for i in 0..n as usize {
                e.set(i, EMPTY);
            }
            r!(d) = Value::env(e);
        }
        Op::Closure(d, i, e) => {
            let env = env(vm, e);
            // SAFETY: the function on top keeps its code.
            let code = unsafe { (&(*(*vm.top_frame()).body).funcs)[i as usize].clone() };
            r!(d) = Value::obj(vm.closure(code, env));
        }
        Op::Object(d) => r!(d) = Value::obj(vm.object()),
        Op::Array(d, n) => r!(d) = Value::obj(vm.array(Vec::with_capacity(n.min(1 << 16) as usize))),
        Op::Push(t, x) => {
            let mut o = r!(t).as_obj();
            o.elems.push(r!(x));
            o.len += 1;
        }
        Op::DefProp(o, x, s) => {
            // SAFETY: a site of the function on top, copied before anything else runs.
            let site = unsafe { *vm.site(s) };
            let mut p = r!(o).as_obj();
            if site.kind != 3 || p.shape.0 != site.shape {
                return unsafe { one(vm, ip) };
            }
            let i = site.slot as usize;
            p.reserve(i);
            p.shape = Gc(site.next);
            p.set_slot(i, r!(x));
        }
        _ => return unsafe { one(vm, ip) },
    }
    DONE
}

/// `==` and `===` of what machine code cannot compare by itself, mostly two strings.
pub unsafe extern "C" fn compare(vm: *mut Vm, ip: *const Op) -> u64 {
    frame!(vm, ip, regs);
    let op = unsafe { *ip };
    // Which two, whether objects may be converted, whether it asks if they differ, and where the answer goes.
    let (x, y, loose, not, d) = match op {
        Op::SEq(d, x, y) => (x, y, false, false, Some(d)),
        Op::SNe(d, x, y) => (x, y, false, true, Some(d)),
        Op::Eq(d, x, y) => (x, y, true, false, Some(d)),
        Op::Ne(d, x, y) => (x, y, true, true, Some(d)),
        Op::JSEq(x, y, _) => (x, y, false, false, None),
        Op::JSNe(x, y, _) | Op::LSNe(x, y, _) => (x, y, false, true, None),
        Op::JEq(x, y, _) => (x, y, true, false, None),
        Op::JNe(x, y, _) | Op::LNe(x, y, _) => (x, y, true, true, None),
        _ => unreachable!(),
    };
    let (x, y) = (r!(x), r!(y));
    let same = if loose {
        match vm.loose_eq(x, y) {
            Ok(b) => b,
            Err(e) => return vm.failed(e),
        }
    } else {
        vm.strict_eq(x, y)
    };
    match d {
        Some(d) => {
            r!(d) = Value::bool(same != not);
            DONE
        }
        None => if same != not { JUMP } else { DONE },
    }
}

/// At the start of a loop that goes round again: `ip` is where.
pub unsafe extern "C" fn turn(vm: *mut Vm, ip: *const Op) -> u64 {
    let vm = unsafe { &mut *vm };
    unsafe { (*vm.top_frame()).ip = ip };
    if vm.fuel == 0 {
        if let Err(e) = vm.tick() {
            return vm.failed(e);
        }
    }
    vm.safepoint();
    DONE
}

pub unsafe extern "C" fn collect(vm: *mut Vm, _: *const Op) -> u64 {
    unsafe { &mut *vm }.collect();
    DONE
}

/// The end of the constructor of a derived class that does not return an object.
pub unsafe extern "C" fn derived(vm: *mut Vm, ip: *const Op) -> u64 {
    frame!(vm, ip, regs);
    let Op::RetDerived(x, this) = (unsafe { *ip }) else { unreachable!() };
    let r = vm.cross_check(r!(x), r!(this)).map(|_| ());
    vm.done(r)
}

pub unsafe extern "C" fn get_prop(vm: *mut Vm, ip: *const Op) -> u64 {
    frame!(vm, ip, regs);
    let (Op::GetProp(d, o, s) | Op::GetMethod(d, o, s)) = (unsafe { *ip }) else { unreachable!() };
    let o = r!(o);
    let site = vm.site(s);
    match vm.get_site(o, o.is_obj(), site) {
        Ok(v) => {
            if let Op::GetMethod(..) = unsafe { *ip } {
                r!(d + 1) = o;
            }
            r!(d) = v;
            DONE
        }
        Err(e) => vm.failed(e),
    }
}

pub unsafe extern "C" fn set_prop(vm: *mut Vm, ip: *const Op) -> u64 {
    frame!(vm, ip, regs);
    let Op::SetProp(o, x, s) = (unsafe { *ip }) else { unreachable!() };
    let (o, x, strict) = (r!(o), r!(x), vm.strict());
    let site = vm.site(s);
    let r = vm.set_site(o, o.is_obj(), x, site, strict);
    vm.done(r)
}

pub unsafe extern "C" fn get_elem(vm: *mut Vm, ip: *const Op) -> u64 {
    frame!(vm, ip, regs);
    let (Op::GetElem(d, o, i) | Op::GetElemMethod(d, o, i)) = (unsafe { *ip }) else { unreachable!() };
    let o = r!(o);
    match vm.get_elem(o, r!(i)) {
        Ok(v) => {
            if let Op::GetElemMethod(..) = unsafe { *ip } {
                r!(d + 1) = o;
            }
            r!(d) = v;
            DONE
        }
        Err(e) => vm.failed(e),
    }
}

pub unsafe extern "C" fn set_elem(vm: *mut Vm, ip: *const Op) -> u64 {
    frame!(vm, ip, regs);
    let Op::SetElem(o, i, x) = (unsafe { *ip }) else { unreachable!() };
    let strict = vm.strict();
    let r = vm.set_elem(r!(o), r!(i), r!(x), strict);
    vm.done(r)
}

/// `+` of what is not two numbers.
pub unsafe extern "C" fn add(vm: *mut Vm, ip: *const Op) -> u64 {
    frame!(vm, ip, regs);
    let (d, x, y) = match unsafe { *ip } {
        Op::Add(d, x, y) => (d, r!(x), r!(y)),
        Op::AddI(d, x, n) => (d, r!(x), Value::int(n as i32)),
        _ => unreachable!(),
    };
    match vm.add_values(x, y) {
        Ok(v) => {
            r!(d) = v;
            DONE
        }
        Err(e) => vm.failed(e),
    }
}

/// A call that machine code could not make by itself. Gives the address to go on at.
pub unsafe extern "C" fn call(vm: *mut Vm, ip: *const Op) -> *const u8 {
    frame!(vm, ip, regs);
    let Op::Call(d, b, n) = (unsafe { *ip }) else { unreachable!() };
    let at = unsafe { regs.add(b as usize) };
    let mut n = n as usize;
    let mut f = r!(b);
    let Some(mut o) = f.to_obj().filter(|o| o.has(CALLABLE)) else {
        let e = vm.not_a_function(b, f, "function");
        return vm.go_throw(e);
    };
    if f == vm.realm.fn_apply || f == vm.realm.fn_call {
        // SAFETY: as the interpreter does it: the function, `this` and the arguments lie at `at`.
        if let Some(m) = unsafe { vm.forward(at, n, f == vm.realm.fn_apply) } {
            n = m;
            f = unsafe { *at };
            o = f.as_obj();
        }
    }
    if let Data::Func(c) = unsafe { &(*o.0).data } {
        // SAFETY: the same.
        if unsafe { vm.quick_frame(o, c, at, n, d) }.is_some() {
            return vm.go_start();
        }
        return match vm.push_frame(at, n, UNDEFINED, d, 0) {
            Ok(None) => vm.go_start(),
            Ok(Some(v)) => vm.go_result(v),
            Err(e) => vm.go_throw(e),
        };
    }
    match vm.call_native(at, n, UNDEFINED) {
        Ok(v) => vm.go_result(v),
        Err(e) => vm.go_throw(e),
    }
}

/// `new`, in the same way.
pub unsafe extern "C" fn new(vm: *mut Vm, ip: *const Op) -> *const u8 {
    frame!(vm, ip, regs);
    let Op::New(d, b, n) = (unsafe { *ip }) else { unreachable!() };
    let f = r!(b);
    if !f.is_ctor() {
        let e = vm.not_a_function(b, f, "constructor");
        return vm.go_throw(e);
    }
    r!(b + 1) = EMPTY;
    let at = unsafe { regs.add(b as usize) };
    let n = n as usize;
    if let Data::Func(c) = unsafe { &(*f.as_obj().0).data } {
        // SAFETY: as the interpreter does it.
        if unsafe { vm.quick_new(f.as_obj(), c, at, n, d) }.is_some() {
            return vm.go_start();
        }
        return match vm.push_frame(at, n, f, d, 0) {
            Ok(None) => vm.go_start(),
            Ok(Some(v)) => vm.go_result(v),
            Err(e) => vm.go_throw(e),
        };
    }
    match vm.call_native(at, n, f) {
        Ok(v) => vm.go_result(v),
        Err(e) => vm.go_throw(e),
    }
}
