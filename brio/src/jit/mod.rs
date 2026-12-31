//! The second tier: functions that run often are turned from bytecode into machine code.
//!
//! # The design
//!
//! What the machine looked like before decided it. Values are 64 bits with their kind in the upper
//! ones, numbers as they are; the collector never moves a cell and looks for pointers in the whole
//! stack and registers of the processor; the registers of a function lie on a stack of the
//! engine's own, not on that of the processor. So machine code may hold any value anywhere, needs no
//! tables for the collector, and can use the interpreter's registers where they are.
//!
//! - One pass over the bytecode of a function makes its machine code, an instruction at a time.
//!   Between two instructions of the bytecode everything is where the interpreter has it: values in
//!   the registers of the frame, frames in `Vm::frames`. So either can take over from the other at
//!   any instruction: when a function was called often, in the middle of a loop that has gone
//!   round often, and at a `catch`.
//! - Each instruction has its quick ways inline: small integers and numbers with fractions, objects
//!   whose shape the place in the code has seen before, elements of arrays and typed arrays.
//!   For everything else it calls Rust: a function of `runtime` for what is common, and else the
//!   interpreter itself, told to do this one instruction (`Vm::run` with `ONE`), so
//!   that no meaning of an instruction is written down twice.
//! - What places remember about properties and globals are the very same `Site`s that the
//!   interpreter uses, read from memory. Machine code is never patched, and nothing in it depends on
//!   a shape or a prototype, so there is nothing to take back when those change: the checks see it.
//! - A call of a function of a script does not nest on the stack of the processor: the caller notes
//!   in its frame where it goes on (`Frame::native`), the callee makes its own frame, and a return
//!   jumps to what the caller noted. There is one frame of the processor for all of it, made in
//!   `enter`. How deep scripts may call is therefore counted as before, and leaving through an
//!   exception is a matter of the list of frames alone.
//! - Nothing unwinds through machine code: the functions that it calls are `extern "C"`, out of
//!   which Rust lets no panic pass (it ends the program), and exceptions of scripts are values.
//! - Loops count `Vm::fuel` down and look whether a collection is due, calls check for the end
//!   of the stack, as the interpreter does.
//! - Functions that stop in the middle (generators, async functions), direct `eval` and `with` stay
//!   with the interpreter whole, and so do very long functions.
//!
//! Code is made when a function was called, or went round its loops, `HOT` times together. It
//! is freed with the function, and an engine has at most `mem::MOST` bytes of it.

mod baseline;
mod mem;
mod runtime;
#[cfg(all(test, any(target_arch = "x86_64", target_arch = "aarch64")))]
mod tests;

#[cfg(any(target_arch = "aarch64", test))]
#[cfg_attr(not(target_arch = "aarch64"), allow(dead_code))]
mod a64;
#[cfg(target_arch = "x86_64")]
mod x64;

#[cfg(target_arch = "aarch64")]
use a64 as arch;
#[cfg(target_arch = "x86_64")]
use x64 as arch;

use crate::code::{Body, Code, Op};
use crate::value::*;
use crate::vm::{Frame, Vm};
use std::rc::Rc;

/// How often a function is called or goes round its loops before it is compiled.
const HOT: u32 = 400;
/// Longer functions, in instructions, are not compiled.
const LONGEST: usize = 12_000;
/// How often a function that cannot be compiled is asked about again: hardly ever.
const NEVER: u32 = u32::MAX;

/// A condition after a comparison of whole numbers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)]
pub enum Cond {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    // Without a sign.
    Below,
    BelowEq,
    Above,
    AboveEq,
}

/// A condition between numbers with fractions. The second five are the opposites of the first:
/// they hold if one of the two is not a number.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FCond {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    NLt,
    NLe,
    NGt,
    NGe,
    NEq,
}

/// A place in code that is being written.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Label(u32);

/// A place in memory: a register, perhaps another one shifted, and a distance.
#[derive(Clone, Copy)]
pub struct Mem<R = arch::Reg> {
    base: R,
    index: Option<(R, u8)>,
    off: i32,
}

impl<R> Mem<R> {
    pub fn at(base: R, off: i32) -> Self {
        Mem { base, index: None, off }
    }
    pub fn ix(base: R, index: R, scale: u8, off: i32) -> Self {
        Mem { base, index: Some((index, scale)), off }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// The interpreter alone.
    Off,
    /// What runs often is compiled.
    On,
    /// Everything that can be is compiled before it first runs. For tests.
    Always,
}

impl Mode {
    pub fn named(s: &str) -> Option<Mode> {
        match s {
            "off" | "0" => Some(Mode::Off),
            "on" | "1" => Some(Mode::On),
            "always" => Some(Mode::Always),
            _ => None,
        }
    }
    /// What the environment asks for in `BRIO_JIT`, or else on where all tests were run with it: on
    /// Windows with an x86-64 processor.
    fn usual() -> Mode {
        static USUAL: std::sync::OnceLock<Mode> = std::sync::OnceLock::new();
        *USUAL.get_or_init(|| {
            let tested = cfg!(all(target_arch = "x86_64", windows));
            let usual = if tested { Mode::On } else { Mode::Off };
            std::env::var("BRIO_JIT").ok().and_then(|s| Mode::named(&s)).unwrap_or(usual)
        })
    }
}

/// The part of the machine that machine code and what makes it use.
pub struct Jit {
    mode: Mode,
    /// What `Frame::native` is if the interpreter goes on with the frame: null as long as there is no
    /// machine code, and then code that goes back to the interpreter.
    pub stub: *const u8,
    /// Between Rust and machine code: a value, and the frame to go on with.
    value: Value,
    frame: *mut Frame,
    shared: Option<Shared>,
}

/// Code that all functions use.
struct Shared {
    /// Keeps the memory; the pieces in it know their region.
    region: Rc<mem::Region>,
    /// Holds what `stubs` is about.
    #[allow(dead_code)]
    piece: mem::Piece,
    stubs: baseline::Stubs,
    enter: extern "C" fn(*mut Vm, *const u8, Value) -> u64,
}

/// The machine code of a function.
pub struct Native {
    piece: mem::Piece,
    /// Where the code of each instruction is.
    places: Vec<u32>,
}

/// Why machine code came back.
pub enum Back {
    /// The interpreter goes on with the frame on top.
    On,
    /// Something was thrown in the frame on top.
    Throw(Value),
    /// The frame on top returns this, to Rust.
    Return(Value),
    /// A function returned this to the frame on top, which the interpreter was running.
    Result(Value),
}

impl Jit {
    pub fn new() -> Jit {
        Jit { mode: Mode::usual(), stub: std::ptr::null(), value: UNDEFINED, frame: std::ptr::null_mut(), shared: None }
    }
    /// What `Body::heat` begins at.
    pub fn heat(&self) -> u32 {
        match self.mode {
            Mode::Off => NEVER,
            Mode::On => HOT,
            Mode::Always => 0,
        }
    }
}

impl Default for Jit {
    fn default() -> Self {
        Jit::new()
    }
}

impl Vm {
    /// Say what is to be compiled. Functions that ran before may keep to what was said before.
    pub fn set_jit(&mut self, mode: Mode) {
        self.jit.mode = mode;
    }

    /// A function that has run hot, or that was compiled: the code to go on with at an instruction.
    /// None: the interpreter keeps it.
    #[cold]
    #[inline(never)]
    pub fn hot(&mut self, code: &Code, body: &Body, ip: *const Op) -> Option<*const u8> {
        if body.native.get().is_none() && !self.make_native(code, body) {
            body.heat.set(NEVER);
            return None;
        }
        self.native_at(body, ip)
    }

    /// The machine code for an instruction of a function, if it has any.
    pub fn native_at(&self, body: &Body, ip: *const Op) -> Option<*const u8> {
        let n = body.native.get()?;
        // SAFETY: an instruction of this function.
        let i = unsafe { ip.offset_from(body.ops.as_ptr()) } as usize;
        Some(n.piece.start().wrapping_add(n.places[i] as usize))
    }

    fn make_native(&mut self, code: &Code, body: &Body) -> bool {
        if self.jit.mode == Mode::Off || !baseline::can(code, body) {
            return false;
        }
        if self.jit.shared.is_none() && !self.start_jit() {
            // The system does not let us: do not ask again.
            self.jit.mode = Mode::Off;
            return false;
        }
        let Some(s) = &self.jit.shared else { return false };
        let Some((native, entry)) = baseline::compile(code, body, &s.region, &s.stubs) else { return false };
        code.entry.set(entry);
        body.heat.set(0);
        body.native.set(native).is_ok()
    }

    fn start_jit(&mut self) -> bool {
        let Some(region) = mem::Region::new().map(Rc::new) else { return false };
        let Some((piece, stubs)) = baseline::stubs(&region) else { return false };
        let at = |off: u32| region.base().wrapping_add(off as usize);
        // SAFETY: `stubs` wrote a function of this type there.
        let enter = unsafe { std::mem::transmute::<*const u8, extern "C" fn(*mut Vm, *const u8, Value) -> u64>(at(stubs.enter)) };
        self.jit.stub = at(stubs.result);
        for f in &mut self.frames {
            f.native = self.jit.stub;
        }
        self.jit.shared = Some(Shared { region, piece, stubs, enter });
        true
    }

    /// Run machine code from an address on, with the frame on top, until it is done or something
    /// is up to the interpreter. `v` is what the call returned that the code waits for, if it does.
    pub fn go_native(&mut self, at: *const u8, v: Value) -> Back {
        let Some(s) = &self.jit.shared else { unreachable!("machine code without a place for it") };
        let enter = s.enter;
        // SAFETY: there is a frame, whose code this is.
        self.jit.frame = unsafe { self.frames.as_mut_ptr().add(self.frames.len() - 1) };
        let vm: *mut Vm = self;
        match enter(vm, at, v) {
            baseline::ON => Back::On,
            baseline::THROW => Back::Throw(self.jit.value),
            baseline::RETURN => Back::Return(self.jit.value),
            _ => Back::Result(self.jit.value),
        }
    }

    /// The machine code that waits for the result of a call in the frame on top, and that
    /// result, which was put into the register it is for.
    pub fn native_waiting(&self) -> Option<(*const u8, Value)> {
        let f = self.frames.last()?;
        if f.native == self.jit.stub {
            return None;
        }
        // SAFETY: only instructions that call set `native`, and `ip` is behind that instruction.
        match unsafe { *f.ip.sub(1) } {
            Op::Call(d, ..) | Op::New(d, ..) => Some((f.native, unsafe { *f.regs.add(d as usize) })),
            _ => None,
        }
    }

    /// How much machine code there is now, in bytes.
    pub fn native_size(&self) -> usize {
        self.jit.shared.as_ref().map_or(0, |s| s.region.live.get())
    }
}
