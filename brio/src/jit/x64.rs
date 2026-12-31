//! Instructions of x86-64 processors, as the compiler wants them: most are one instruction of the
//! machine, some a few. `a64` has the same set for arm64.
//!
//! No instruction here changes memory or a register that its description does not name, except the
//! register `S`, which belongs to this file.

use super::{Cond, FCond, Label};

type Mem = super::Mem<Reg>;

/// A general register.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Reg(pub u8);
/// A register for numbers with fractions.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FReg(pub u8);

// Registers that calls into Rust preserve hold what all code needs.
pub const REGS: Reg = Reg(3); // rbx
pub const VM: Reg = Reg(12);
pub const TINT: Reg = Reg(13);
pub const FP: Reg = Reg(14);
pub const TOBJ: Reg = Reg(15);
/// The bottom of the frame of the machine: rbp.
const BASE: Reg = Reg(5);
const SP: Reg = Reg(4);

// The others are free between instructions of the bytecode.
pub const T0: Reg = Reg(0); // rax
pub const T1: Reg = Reg(1); // rcx
pub const T2: Reg = Reg(2); // rdx
pub const T3: Reg = Reg(8);
pub const T4: Reg = Reg(9);
pub const T5: Reg = Reg(10);
const S: Reg = Reg(11);

pub const F0: FReg = FReg(0);
pub const F1: FReg = FReg(1);
pub const F2: FReg = FReg(2);

#[cfg(windows)]
const ARGS: [Reg; 3] = [Reg(1), Reg(2), Reg(8)];
#[cfg(not(windows))]
const ARGS: [Reg; 3] = [Reg(7), Reg(6), Reg(2)];
/// What a call into Rust gets second; the first is always the machine.
pub const ARG: Reg = ARGS[1];

/// Bytes below `BASE` that hold registers of whoever called generated code.
const SAVED: i32 = if cfg!(windows) { 7 * 8 + 10 * 16 + 8 } else { 5 * 8 + 8 };

pub struct Asm {
    pub code: Vec<u8>,
    labels: Vec<u32>,
    fixes: Vec<(u32, Label)>,
    /// Calls of code elsewhere in the region: where the distance goes, and the target.
    pub far: Vec<(u32, u32)>,
}

/// How much code one function may have. Jumps reach further, but functions with more than this did not
/// get faster (zlib, Mandreel).
pub const LARGEST: usize = 1 << 20;

const NOWHERE: u32 = u32::MAX;

impl Asm {
    pub fn new() -> Asm {
        Asm { code: Vec::new(), labels: Vec::new(), fixes: Vec::new(), far: Vec::new() }
    }
    pub fn label(&mut self) -> Label {
        self.labels.push(NOWHERE);
        Label(self.labels.len() as u32 - 1)
    }
    pub fn bind(&mut self, l: Label) {
        debug_assert!(self.labels[l.0 as usize] == NOWHERE);
        self.labels[l.0 as usize] = self.code.len() as u32;
    }
    /// Where a label is, once all is written.
    pub fn place(&self, l: Label) -> u32 {
        self.labels[l.0 as usize]
    }
    /// Fill in the distances of jumps, for code that will lie at `at` in its region.
    pub fn finish(mut self, at: usize) -> Vec<u8> {
        for &(from, l) in &self.fixes {
            let to = self.labels[l.0 as usize];
            assert!(to != NOWHERE, "a jump to nowhere");
            let by = to as i32 - (from as i32 + 4);
            self.code[from as usize..][..4].copy_from_slice(&by.to_le_bytes());
        }
        for &(from, to) in &self.far {
            let by = to as i64 - (at as i64 + from as i64 + 4);
            self.code[from as usize..][..4].copy_from_slice(&(by as i32).to_le_bytes());
        }
        self.code
    }

    // Encoding.

    fn b(&mut self, b: u8) {
        self.code.push(b);
    }
    fn d(&mut self, d: i32) {
        self.code.extend(d.to_le_bytes());
    }
    /// The byte that says 64 bits and names the upper halves of the registers; left out if it says
    /// nothing, unless `force`d for the low bytes of some registers.
    fn rex(&mut self, wide: bool, reg: u8, index: u8, base: u8, force: bool) {
        let r = 0x40 | (wide as u8) << 3 | (reg >> 3) << 2 | (index >> 3) << 1 | base >> 3;
        if r != 0x40 || force {
            self.b(r);
        }
    }
    /// An instruction between two registers: `rm` is the second operand of the machine.
    fn rr(&mut self, prefix: u8, wide: bool, op: &[u8], reg: u8, rm: u8) {
        if prefix != 0 {
            self.b(prefix);
        }
        self.rex(wide, reg, 0, rm, false);
        self.code.extend(op);
        self.b(0xc0 | (reg & 7) << 3 | rm & 7);
    }
    /// An instruction between a register and memory.
    fn rm(&mut self, prefix: u8, wide: bool, op: &[u8], reg: u8, m: Mem, byte: bool) {
        if prefix != 0 {
            self.b(prefix);
        }
        let force = byte && reg >= 4;
        let base = m.base.0;
        match m.index {
            None => {
                self.rex(wide, reg, 0, base, force);
                self.code.extend(op);
                self.at(reg, if base & 7 == 4 { Some(0x24) } else { None }, base, m.off);
            }
            Some((i, scale)) => {
                debug_assert!(i.0 != 4);
                self.rex(wide, reg, i.0, base, force);
                self.code.extend(op);
                self.at(reg, Some(scale << 6 | (i.0 & 7) << 3 | base & 7), base, m.off);
            }
        }
    }
    fn at(&mut self, reg: u8, sib: Option<u8>, base: u8, off: i32) {
        let low = if sib.is_some() { 4 } else { base & 7 };
        let mode = if off == 0 && base & 7 != 5 {
            0
        } else if off as i8 as i32 == off {
            1
        } else {
            2
        };
        self.b(mode << 6 | (reg & 7) << 3 | low);
        if let Some(s) = sib {
            self.b(s);
        }
        match mode {
            1 => self.b(off as u8),
            2 => self.d(off),
            _ => {}
        }
    }

    // Moving.

    pub fn mov(&mut self, d: Reg, s: Reg) {
        if d != s {
            self.rr(0, true, &[0x89], s.0, d.0);
        }
    }
    /// The lower half, the upper cleared.
    pub fn mov32(&mut self, d: Reg, s: Reg) {
        self.rr(0, false, &[0x89], s.0, d.0);
    }
    pub fn movi(&mut self, d: Reg, v: u64) {
        if v == 0 {
            // Leaves the flags alone, unlike xor.
            self.rex(false, 0, 0, d.0, false);
            self.b(0xb8 | d.0 & 7);
            self.d(0);
        } else if v <= u32::MAX as u64 {
            self.rex(false, 0, 0, d.0, false);
            self.b(0xb8 | d.0 & 7);
            self.d(v as u32 as i32);
        } else if v as i64 as i32 as i64 == v as i64 {
            self.rex(true, 0, 0, d.0, false);
            self.b(0xc7);
            self.b(0xc0 | d.0 & 7);
            self.d(v as i32);
        } else {
            self.rex(true, 0, 0, d.0, false);
            self.b(0xb8 | d.0 & 7);
            self.code.extend(v.to_le_bytes());
        }
    }
    /// Where the code at a label will be.
    pub fn adr(&mut self, d: Reg, l: Label) {
        self.rex(true, d.0, 0, 0, false);
        self.b(0x8d);
        self.b((d.0 & 7) << 3 | 5);
        self.fixes.push((self.code.len() as u32, l));
        self.d(0);
    }
    pub fn lea(&mut self, d: Reg, m: Mem) {
        self.rm(0, true, &[0x8d], d.0, m, false);
    }
    pub fn ld(&mut self, d: Reg, m: Mem) {
        self.rm(0, true, &[0x8b], d.0, m, false);
    }
    pub fn ld32(&mut self, d: Reg, m: Mem) {
        self.rm(0, false, &[0x8b], d.0, m, false);
    }
    pub fn ld16(&mut self, d: Reg, m: Mem) {
        self.rm(0, false, &[0x0f, 0xb7], d.0, m, false);
    }
    pub fn ld8(&mut self, d: Reg, m: Mem) {
        self.rm(0, false, &[0x0f, 0xb6], d.0, m, false);
    }
    /// With the sign, to 32 bits.
    pub fn ld16s(&mut self, d: Reg, m: Mem) {
        self.rm(0, false, &[0x0f, 0xbf], d.0, m, false);
    }
    pub fn ld8s(&mut self, d: Reg, m: Mem) {
        self.rm(0, false, &[0x0f, 0xbe], d.0, m, false);
    }
    pub fn st(&mut self, s: Reg, m: Mem) {
        self.rm(0, true, &[0x89], s.0, m, false);
    }
    pub fn st32(&mut self, s: Reg, m: Mem) {
        self.rm(0, false, &[0x89], s.0, m, false);
    }
    pub fn st16(&mut self, s: Reg, m: Mem) {
        self.rm(0x66, false, &[0x89], s.0, m, false);
    }
    pub fn st8(&mut self, s: Reg, m: Mem) {
        self.rm(0, false, &[0x88], s.0, m, true);
    }
    /// A number into memory, 64 bits.
    pub fn sti(&mut self, v: u64, m: Mem) {
        if v as i64 as i32 as i64 == v as i64 {
            self.rm(0, true, &[0xc7], 0, m, false);
            self.d(v as i32);
        } else {
            self.movi(S, v);
            self.st(S, m);
        }
    }
    pub fn sti8(&mut self, v: u8, m: Mem) {
        self.rm(0, false, &[0xc6], 0, m, false);
        self.b(v);
    }

    // Whole numbers. All of these may change the flags.

    pub fn add(&mut self, d: Reg, s: Reg) {
        self.rr(0, true, &[0x01], s.0, d.0);
    }
    pub fn or(&mut self, d: Reg, s: Reg) {
        self.rr(0, true, &[0x09], s.0, d.0);
    }
    pub fn xor(&mut self, d: Reg, s: Reg) {
        self.rr(0, true, &[0x31], s.0, d.0);
    }
    fn imm(&mut self, wide: bool, op: u8, d: Reg, n: i32) {
        self.rex(wide, 0, 0, d.0, false);
        if n as i8 as i32 == n {
            self.b(0x83);
            self.b(0xc0 | op << 3 | d.0 & 7);
            self.b(n as u8);
        } else {
            self.b(0x81);
            self.b(0xc0 | op << 3 | d.0 & 7);
            self.d(n);
        }
    }
    pub fn addi(&mut self, d: Reg, n: i32) {
        self.imm(true, 0, d, n);
    }
    /// Jump if any of the upper 16 bits is set. Changes `t`.
    pub fn upper(&mut self, s: Reg, t: Reg, l: Label) {
        self.mov(t, s);
        self.shri(t, 48);
        self.jcc(Cond::Ne, l);
    }
    pub fn shri(&mut self, d: Reg, n: u8) {
        self.rex(true, 0, 0, d.0, false);
        self.b(0xc1);
        self.b(0xe8 | d.0 & 7);
        self.b(n);
    }
    /// Clear the kind of a value, which leaves the pointer.
    pub fn pointer(&mut self, d: Reg) {
        self.rr(0, true, &[0xc1], 4, d.0);
        self.b(16);
        self.shri(d, 16);
    }
    /// Add something small to a number in memory, 64 bits.
    pub fn addm(&mut self, n: i8, m: Mem) {
        self.rm(0, true, &[0x83], 0, m, false);
        self.b(n as u8);
    }
    /// Take one from 32 bits in memory, and jump if that leaves nothing.
    pub fn count_down(&mut self, m: Mem, zero: Label) {
        self.rm(0, false, &[0xff], 1, m, false);
        self.jcc(Cond::Eq, zero);
    }

    /// 32 bits: add, and jump if the sum does not fit.
    pub fn add32o(&mut self, d: Reg, s: Reg, over: Label) {
        self.rr(0, false, &[0x01], s.0, d.0);
        self.over(over);
    }
    pub fn add32io(&mut self, d: Reg, n: i32, over: Label) {
        self.imm(false, 0, d, n);
        self.over(over);
    }
    pub fn sub32o(&mut self, d: Reg, s: Reg, over: Label) {
        self.rr(0, false, &[0x29], s.0, d.0);
        self.over(over);
    }
    pub fn mul32o(&mut self, d: Reg, s: Reg, over: Label) {
        self.rr(0, false, &[0x0f, 0xaf], d.0, s.0);
        self.over(over);
    }
    fn over(&mut self, l: Label) {
        self.jump(&[0x0f, 0x80], l);
    }
    pub fn and32(&mut self, d: Reg, s: Reg) {
        self.rr(0, false, &[0x21], s.0, d.0);
    }
    pub fn or32(&mut self, d: Reg, s: Reg) {
        self.rr(0, false, &[0x09], s.0, d.0);
    }
    pub fn xor32(&mut self, d: Reg, s: Reg) {
        self.rr(0, false, &[0x31], s.0, d.0);
    }
    pub fn and32i(&mut self, d: Reg, n: i32) {
        self.imm(false, 4, d, n);
    }
    pub fn or32i(&mut self, d: Reg, n: i32) {
        self.imm(false, 1, d, n);
    }
    pub fn not32(&mut self, d: Reg) {
        self.rr(0, false, &[0xf7], 2, d.0);
    }
    pub fn neg32(&mut self, d: Reg) {
        self.rr(0, false, &[0xf7], 3, d.0);
    }
    /// Shift by as much as the low five bits of T1 say.
    pub fn shl32(&mut self, d: Reg, by: Reg) {
        debug_assert!(by == T1 && d != T1);
        self.rr(0, false, &[0xd3], 4, d.0);
    }
    pub fn shr32(&mut self, d: Reg, by: Reg) {
        debug_assert!(by == T1 && d != T1);
        self.rr(0, false, &[0xd3], 5, d.0);
    }
    pub fn sar32(&mut self, d: Reg, by: Reg) {
        debug_assert!(by == T1 && d != T1);
        self.rr(0, false, &[0xd3], 7, d.0);
    }
    pub fn shl32i(&mut self, d: Reg, n: u8) {
        self.rr(0, false, &[0xc1], 4, d.0);
        self.b(n);
    }
    pub fn shr32i(&mut self, d: Reg, n: u8) {
        self.rr(0, false, &[0xc1], 5, d.0);
        self.b(n);
    }
    pub fn sar32i(&mut self, d: Reg, n: u8) {
        self.rr(0, false, &[0xc1], 7, d.0);
        self.b(n);
    }
    /// The rest of T0 divided by `by`, into T0: 32 bits, neither negative, `by` not zero. Changes T2.
    pub fn rem32(&mut self, by: Reg) {
        debug_assert!(by != T0 && by != T2);
        self.rr(0, false, &[0x31], T2.0, T2.0);
        self.rr(0, false, &[0xf7], 6, by.0);
        self.mov32(T0, T2);
    }

    // Comparing, for a `jcc` right after it.

    pub fn cmp(&mut self, a: Reg, b: Reg) {
        self.rr(0, true, &[0x39], b.0, a.0);
    }
    /// With a number that is taken as signed and widened.
    pub fn cmpi(&mut self, a: Reg, n: i32) {
        self.imm(true, 7, a, n);
    }
    pub fn cmp32i(&mut self, a: Reg, n: i32) {
        if n == 0 {
            self.rr(0, false, &[0x85], a.0, a.0);
        } else {
            self.imm(false, 7, a, n);
        }
    }
    pub fn cmpm(&mut self, a: Reg, m: Mem) {
        self.rm(0, true, &[0x3b], a.0, m, false);
    }
    pub fn cmp32m(&mut self, a: Reg, m: Mem) {
        self.rm(0, false, &[0x3b], a.0, m, false);
    }
    pub fn cmp32mi(&mut self, m: Mem, n: i32) {
        self.rm(0, false, &[0x81], 7, m, false);
        self.d(n);
    }
    pub fn cmp8mi(&mut self, m: Mem, n: u8) {
        self.rm(0, false, &[0x80], 7, m, false);
        self.b(n);
    }
    /// 64 bits of memory with a small number.
    pub fn cmpmi(&mut self, m: Mem, n: i8) {
        self.rm(0, true, &[0x83], 7, m, false);
        self.b(n as u8);
    }
    pub fn cmpmi32(&mut self, m: Mem, n: i32) {
        self.rm(0, true, &[0x81], 7, m, false);
        self.d(n);
    }
    /// Are any of these bits set? `Ne` if so.
    pub fn test32i(&mut self, a: Reg, n: i32) {
        self.rr(0, false, &[0xf7], 0, a.0);
        self.d(n);
    }

    // Going elsewhere.

    fn jump(&mut self, op: &[u8], l: Label) {
        self.code.extend(op);
        self.fixes.push((self.code.len() as u32, l));
        self.d(0);
    }
    pub fn jmp(&mut self, l: Label) {
        self.jump(&[0xe9], l);
    }
    pub fn jcc(&mut self, c: Cond, l: Label) {
        let c = match c {
            Cond::Eq => 4,
            Cond::Ne => 5,
            Cond::Lt => 0xc,
            Cond::Ge => 0xd,
            Cond::Le => 0xe,
            Cond::Gt => 0xf,
            Cond::Below => 2,
            Cond::AboveEq => 3,
            Cond::BelowEq => 6,
            Cond::Above => 7,
        };
        self.jump(&[0x0f, 0x80 | c], l);
    }
    pub fn jmpr(&mut self, r: Reg) {
        self.rr(0, false, &[0xff], 4, r.0);
    }
    pub fn jmpm(&mut self, m: Mem) {
        self.rm(0, false, &[0xff], 4, m, false);
    }
    /// Go to code elsewhere in the region.
    pub fn jmp_far(&mut self, to: u32) {
        self.b(0xe9);
        self.far.push((self.code.len() as u32, to));
        self.d(0);
    }
    pub fn call_far(&mut self, to: u32) {
        self.b(0xe8);
        self.far.push((self.code.len() as u32, to));
        self.d(0);
    }

    // Numbers with fractions.

    pub fn fld(&mut self, d: FReg, m: Mem) {
        self.rm(0xf2, false, &[0x0f, 0x10], d.0, m, false);
    }
    pub fn fst(&mut self, s: FReg, m: Mem) {
        self.rm(0xf2, false, &[0x0f, 0x11], s.0, m, false);
    }
    /// Of 32 bits in memory, widened.
    pub fn fld32(&mut self, d: FReg, m: Mem) {
        self.rm(0xf3, false, &[0x0f, 0x5a], d.0, m, false);
    }
    /// Rounded to 32 bits. Changes `s`.
    pub fn fst32(&mut self, s: FReg, m: Mem) {
        self.rr(0xf2, false, &[0x0f, 0x5a], s.0, s.0);
        self.rm(0xf3, false, &[0x0f, 0x11], s.0, m, false);
    }
    /// The bits of a general register.
    pub fn fbits(&mut self, d: FReg, s: Reg) {
        self.rr(0x66, true, &[0x0f, 0x6e], d.0, s.0);
    }
    pub fn bitsf(&mut self, d: Reg, s: FReg) {
        self.rr(0x66, true, &[0x0f, 0x7e], s.0, d.0);
    }
    pub fn fadd(&mut self, d: FReg, s: FReg) {
        self.rr(0xf2, false, &[0x0f, 0x58], d.0, s.0);
    }
    pub fn fsub(&mut self, d: FReg, s: FReg) {
        self.rr(0xf2, false, &[0x0f, 0x5c], d.0, s.0);
    }
    pub fn fmul(&mut self, d: FReg, s: FReg) {
        self.rr(0xf2, false, &[0x0f, 0x59], d.0, s.0);
    }
    pub fn fdiv(&mut self, d: FReg, s: FReg) {
        self.rr(0xf2, false, &[0x0f, 0x5e], d.0, s.0);
    }
    /// From a whole number of 32 bits.
    pub fn fint(&mut self, d: FReg, s: Reg) {
        // The upper half of `d` stays as it is, which would make this wait for whatever wrote it.
        self.rr(0x66, false, &[0x0f, 0xef], d.0, d.0);
        self.rr(0xf2, false, &[0x0f, 0x2a], d.0, s.0);
    }
    /// The whole number of 32 bits that a number is, or a jump if it is none. Zero is one only
    /// without a sign. Changes F2.
    pub fn whole(&mut self, d: Reg, s: FReg, not: Label) {
        self.rr(0xf2, false, &[0x0f, 0x2c], d.0, s.0);
        self.fint(F2, d);
        self.rr(0x66, false, &[0x0f, 0x2e], F2.0, s.0);
        self.jcc(Cond::Ne, not);
        self.jump(&[0x0f, 0x8a], not);
        let ok = self.label();
        self.cmp32i(d, 0);
        self.jcc(Cond::Ne, ok);
        // Zero: with a sign or without?
        self.rr(0x66, false, &[0x0f, 0x50], S.0, s.0);
        self.test32i(S, 1);
        self.jcc(Cond::Ne, not);
        self.bind(ok);
    }
    /// The lower 32 bits of the whole part, for numbers that 64 bits hold; a jump for others.
    pub fn wrap(&mut self, d: Reg, s: FReg, not: Label) {
        self.rr(0xf2, true, &[0x0f, 0x2c], d.0, s.0);
        // What does not fit gives the least number of 64 bits: one less overflows.
        self.imm(true, 7, d, 1);
        self.over(not);
        self.mov32(d, d);
    }
    /// Compare and jump. If either is not a number, only the conditions that begin with N hold.
    pub fn fbr(&mut self, c: FCond, a: FReg, b: FReg, l: Label) {
        let (a, b) = if matches!(c, FCond::Lt | FCond::Le | FCond::NLt | FCond::NLe) { (b, a) } else { (a, b) };
        self.rr(0x66, false, &[0x0f, 0x2e], a.0, b.0);
        match c {
            FCond::Gt | FCond::Lt => self.jcc(Cond::Above, l),
            FCond::Ge | FCond::Le => self.jcc(Cond::AboveEq, l),
            FCond::NGt | FCond::NLt => self.jcc(Cond::BelowEq, l),
            FCond::NGe | FCond::NLe => self.jcc(Cond::Below, l),
            FCond::Eq => {
                let no = self.label();
                self.jump(&[0x0f, 0x8a], no);
                self.jcc(Cond::Eq, l);
                self.bind(no);
            }
            FCond::NEq => {
                self.jump(&[0x0f, 0x8a], l);
                self.jcc(Cond::Ne, l);
            }
        }
    }
    /// Jump if this is not a number.
    pub fn fnan(&mut self, a: FReg, l: Label) {
        self.rr(0x66, false, &[0x0f, 0x2e], a.0, a.0);
        self.jump(&[0x0f, 0x8a], l);
    }

    // The frame of the machine, the same for all generated code: one frame from when Rust calls it
    // to when it goes back, however many functions of scripts run in between.

    /// `extern "C" fn(vm, address, value) -> u64`: save the registers of the caller, and go to
    /// the address with the value in T0. In between, `rest` loads REGS and FP.
    pub fn enter(&mut self, tint: u64, tobj: u64, rest: impl FnOnce(&mut Asm)) {
        self.b(0x55); // push rbp
        self.rr(0, true, &[0x89], SP.0, BASE.0);
        // Room for the registers, for the four arguments that a callee on Windows may put there,
        // and what makes rsp a multiple of 16.
        self.imm(true, 5, SP, SAVED + 32 + (SAVED + 32) % 16);
        self.saved(|a, r, m| a.st(r, m), |a, f, m| a.rm(0, false, &[0x0f, 0x11], f.0, m, false));
        self.mov(VM, ARGS[0]);
        self.mov(T5, ARGS[1]);
        self.mov(T0, ARGS[2]);
        self.movi(TINT, tint);
        self.movi(TOBJ, tobj);
        rest(self);
        self.jmpr(T5);
    }
    /// Go back to Rust with T0.
    pub fn leave(&mut self) {
        self.saved(|a, r, m| a.ld(r, m), |a, f, m| a.rm(0, false, &[0x0f, 0x10], f.0, m, false));
        self.b(0xc9); // leave
        self.b(0xc3);
    }
    fn saved(&mut self, one: impl Fn(&mut Asm, Reg, Mem), float: impl Fn(&mut Asm, FReg, Mem)) {
        let list: &[u8] = if cfg!(windows) { &[3, 6, 7, 12, 13, 14, 15] } else { &[3, 12, 13, 14, 15] };
        let mut off = 0;
        for &r in list {
            off -= 8;
            one(self, Reg(r), Mem::at(BASE, off));
        }
        if cfg!(windows) {
            for f in 6..16 {
                off -= 16;
                float(self, FReg(f), Mem::at(BASE, off));
            }
        }
    }
    /// Call a function in Rust with the machine and ARG; what it gives is in T0. `called`: this is
    /// in a piece of code that was itself called. After it, `go_back` or `forget` ends that.
    pub fn call_rust(&mut self, f: usize, called: bool) {
        if called {
            // The call that led here put 8 bytes on the stack.
            self.imm(true, 5, SP, 40);
        }
        self.mov(ARGS[0], VM);
        self.movi(T0, f as u64);
        self.rr(0, false, &[0xff], 2, T0.0);
        if called {
            self.imm(true, 0, SP, 40);
        }
    }
    pub fn go_back(&mut self) {
        self.b(0xc3);
    }
    /// Never go back to who called this piece.
    pub fn forget(&mut self) {
        self.imm(true, 0, SP, 8);
    }
}
