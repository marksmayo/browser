//! Instructions of arm64 processors, the same set as `x64` has: see there for what each does.
//!
//! x16 and x17, which the platforms leave to code like this, belong to this file; x18 belongs to the
//! system.

use super::{Cond, FCond, Label};

type Mem = super::Mem<Reg>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Reg(pub u8);
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FReg(pub u8);

pub const REGS: Reg = Reg(19);
pub const VM: Reg = Reg(20);
pub const FP: Reg = Reg(21);
pub const TINT: Reg = Reg(22);
pub const TOBJ: Reg = Reg(23);

pub const T0: Reg = Reg(0);
pub const T1: Reg = Reg(1);
pub const T2: Reg = Reg(2);
pub const T3: Reg = Reg(3);
pub const T4: Reg = Reg(4);
pub const T5: Reg = Reg(5);
/// For addresses, and for values.
const S: Reg = Reg(16);
const V: Reg = Reg(17);
const LINK: Reg = Reg(30);
const FRAME: Reg = Reg(29);
/// The stack pointer in some places of an instruction, zero in others.
const SP: Reg = Reg(31);

pub const F0: FReg = FReg(0);
pub const F1: FReg = FReg(1);
pub const F2: FReg = FReg(2);

pub const ARG: Reg = T1;

#[derive(Clone, Copy)]
enum Fix {
    /// 26 bits, 19 bits from the fifth on, and the split 21 bits of `adr`.
    Jump,
    Branch,
    Address,
}

pub struct Asm {
    pub code: Vec<u8>,
    labels: Vec<u32>,
    fixes: Vec<(u32, Label, Fix)>,
    pub far: Vec<(u32, u32)>,
}

/// How much code one function may have: branches reach a megabyte.
pub const LARGEST: usize = 1 << 20;

const NOWHERE: u32 = u32::MAX;
// Conditions of the machine.
const EQ: u32 = 0;
const NE: u32 = 1;
const HS: u32 = 2;
const LO: u32 = 3;
const MI: u32 = 4;
const PL: u32 = 5;
const VS: u32 = 6;
const HI: u32 = 8;
const LS: u32 = 9;
const GE: u32 = 10;
const LT: u32 = 11;
const GT: u32 = 12;
const LE: u32 = 13;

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
    pub fn place(&self, l: Label) -> u32 {
        self.labels[l.0 as usize]
    }
    pub fn finish(mut self, at: usize) -> Vec<u8> {
        assert!(self.code.len() < LARGEST);
        for &(from, l, how) in &self.fixes {
            let to = self.labels[l.0 as usize];
            assert!(to != NOWHERE, "a jump to nowhere");
            let by = to as i32 - from as i32;
            let bits = match how {
                Fix::Jump => (by >> 2) as u32 & 0x03ff_ffff,
                Fix::Branch => ((by >> 2) as u32 & 0x7_ffff) << 5,
                Fix::Address => (by as u32 & 3) << 29 | ((by >> 2) as u32 & 0x7_ffff) << 5,
            };
            let word = &mut self.code[from as usize..][..4];
            let old = u32::from_le_bytes([word[0], word[1], word[2], word[3]]);
            word.copy_from_slice(&(old | bits).to_le_bytes());
        }
        for &(from, to) in &self.far {
            let by = to as i64 - (at as i64 + from as i64);
            let word = &mut self.code[from as usize..][..4];
            let old = u32::from_le_bytes([word[0], word[1], word[2], word[3]]);
            word.copy_from_slice(&(old | (by >> 2) as u32 & 0x03ff_ffff).to_le_bytes());
        }
        self.code
    }

    // Encoding.

    fn w(&mut self, w: u32) {
        self.code.extend(w.to_le_bytes());
    }
    /// Three registers: result, left, right.
    fn r3(&mut self, op: u32, d: u8, n: u8, m: u8) {
        self.w(op | (m as u32) << 16 | (n as u32) << 5 | d as u32);
    }
    fn r2(&mut self, op: u32, d: u8, n: u8) {
        self.w(op | (n as u32) << 5 | d as u32);
    }
    /// Read or write memory. `op` is the instruction with an offset that is counted in `size`s; the
    /// one with an offset of nine bits and a sign is always the same less 0x100_0000.
    fn mem(&mut self, op: u32, size: i32, r: u8, m: Mem) {
        let mut base = m.base;
        let mut off = m.off;
        if let Some((i, scale)) = m.index {
            self.r3(0x8b00_0000 | (scale as u32) << 10, S.0, base.0, i.0);
            base = S;
        }
        if !(-256..256).contains(&off) && !(off >= 0 && off % size == 0 && off / size < 4096) {
            // The offset goes through the register that values go through otherwise; whoever stores V
            // uses small offsets.
            debug_assert!(r != V.0);
            self.movi(V, off as i64 as u64);
            self.r3(0x8b00_0000, S.0, base.0, V.0);
            base = S;
            off = 0;
        }
        if off >= 0 && off % size == 0 && off / size < 4096 {
            self.r2(op | ((off / size) as u32) << 10, r, base.0);
        } else {
            self.r2(op - 0x0100_0000 | (off as u32 & 0x1ff) << 12, r, base.0);
        }
    }

    // Moving.

    pub fn mov(&mut self, d: Reg, s: Reg) {
        if d != s {
            self.r3(0xaa00_0000, d.0, 31, s.0);
        }
    }
    pub fn mov32(&mut self, d: Reg, s: Reg) {
        self.r3(0x2a00_0000, d.0, 31, s.0);
    }
    pub fn movi(&mut self, d: Reg, v: u64) {
        let part = |v: u64, i: u32| (v >> (16 * i)) as u32 & 0xffff;
        let ones = (0..4).filter(|&i| part(v, i) == 0xffff).count();
        let zeros = (0..4).filter(|&i| part(v, i) == 0).count();
        let (first, skip, flip) = if ones > zeros { (0x9280_0000, 0xffff, 0xffff) } else { (0xd280_0000, 0, 0) };
        let mut begun = false;
        for i in 0..4 {
            let p = part(v, i);
            if p == skip && (begun || i < 3) {
                continue;
            }
            if begun {
                self.w(0xf280_0000 | i << 21 | p << 5 | d.0 as u32);
            } else {
                self.w(first | i << 21 | (p ^ flip) << 5 | d.0 as u32);
                begun = true;
            }
        }
    }
    pub fn adr(&mut self, d: Reg, l: Label) {
        self.fixes.push((self.code.len() as u32, l, Fix::Address));
        self.w(0x1000_0000 | d.0 as u32);
    }
    pub fn lea(&mut self, d: Reg, m: Mem) {
        let mut base = m.base;
        if let Some((i, scale)) = m.index {
            self.r3(0x8b00_0000 | (scale as u32) << 10, d.0, base.0, i.0);
            base = d;
        }
        self.add_to(d, base, m.off);
    }
    fn add_to(&mut self, d: Reg, a: Reg, n: i32) {
        let u = n.unsigned_abs();
        if u < 4096 {
            self.r2(if n < 0 { 0xd100_0000 } else { 0x9100_0000 } | u << 10, d.0, a.0);
        } else {
            self.movi(V, n as i64 as u64);
            self.r3(0x8b00_0000, d.0, a.0, V.0);
        }
    }
    pub fn ld(&mut self, d: Reg, m: Mem) {
        self.mem(0xf940_0000, 8, d.0, m);
    }
    pub fn ld32(&mut self, d: Reg, m: Mem) {
        self.mem(0xb940_0000, 4, d.0, m);
    }
    pub fn ld16(&mut self, d: Reg, m: Mem) {
        self.mem(0x7940_0000, 2, d.0, m);
    }
    pub fn ld8(&mut self, d: Reg, m: Mem) {
        self.mem(0x3940_0000, 1, d.0, m);
    }
    pub fn ld16s(&mut self, d: Reg, m: Mem) {
        self.mem(0x79c0_0000, 2, d.0, m);
    }
    pub fn ld8s(&mut self, d: Reg, m: Mem) {
        self.mem(0x39c0_0000, 1, d.0, m);
    }
    pub fn st(&mut self, s: Reg, m: Mem) {
        self.mem(0xf900_0000, 8, s.0, m);
    }
    pub fn st32(&mut self, s: Reg, m: Mem) {
        self.mem(0xb900_0000, 4, s.0, m);
    }
    pub fn st16(&mut self, s: Reg, m: Mem) {
        self.mem(0x7900_0000, 2, s.0, m);
    }
    pub fn st8(&mut self, s: Reg, m: Mem) {
        self.mem(0x3900_0000, 1, s.0, m);
    }
    /// The place in memory with an offset that any instruction can hold, so that V stays free.
    fn near(&mut self, m: Mem) -> Mem {
        if m.index.is_none() && (0..4096).contains(&m.off) && m.off % 8 == 0 || m.index.is_none() && (0..256).contains(&m.off) {
            return m;
        }
        self.lea(S, m);
        Mem::at(S, 0)
    }
    pub fn sti(&mut self, v: u64, m: Mem) {
        let m = self.near(m);
        self.movi(V, v);
        self.st(V, m);
    }
    pub fn sti8(&mut self, v: u8, m: Mem) {
        let m = self.near(m);
        self.movi(V, v as u64);
        self.st8(V, m);
    }

    // Whole numbers.

    pub fn add(&mut self, d: Reg, s: Reg) {
        self.r3(0x8b00_0000, d.0, d.0, s.0);
    }
    pub fn or(&mut self, d: Reg, s: Reg) {
        self.r3(0xaa00_0000, d.0, d.0, s.0);
    }
    pub fn xor(&mut self, d: Reg, s: Reg) {
        self.r3(0xca00_0000, d.0, d.0, s.0);
    }
    pub fn addi(&mut self, d: Reg, n: i32) {
        self.add_to(d, d, n);
    }
    pub fn upper(&mut self, s: Reg, t: Reg, l: Label) {
        self.r2(0xd340_fc00 | 48 << 16, t.0, s.0);
        // cbnz
        self.fixes.push((self.code.len() as u32, l, Fix::Branch));
        self.w(0xb500_0000 | t.0 as u32);
    }
    pub fn shri(&mut self, d: Reg, n: u8) {
        self.r2(0xd340_fc00 | (n as u32) << 16, d.0, d.0);
    }
    pub fn pointer(&mut self, d: Reg) {
        self.r2(0xd340_bc00, d.0, d.0);
    }
    pub fn addm(&mut self, n: i8, m: Mem) {
        let m = self.near(m);
        self.ld(V, m);
        self.add_to(V, V, n as i32);
        self.st(V, m);
    }
    pub fn count_down(&mut self, m: Mem, zero: Label) {
        let m = self.near(m);
        self.ld32(V, m);
        self.r2(0x7100_0000 | 1 << 10, V.0, V.0);
        self.st32(V, m);
        self.b(EQ, zero);
    }

    pub fn add32o(&mut self, d: Reg, s: Reg, over: Label) {
        self.r3(0x2b00_0000, d.0, d.0, s.0);
        self.b(VS, over);
    }
    pub fn add32io(&mut self, d: Reg, n: i32, over: Label) {
        let u = n.unsigned_abs();
        if u < 4096 {
            self.r2(if n < 0 { 0x7100_0000 } else { 0x3100_0000 } | u << 10, d.0, d.0);
        } else {
            self.movi(V, n as u32 as u64);
            self.r3(0x2b00_0000, d.0, d.0, V.0);
        }
        self.b(VS, over);
    }
    pub fn sub32o(&mut self, d: Reg, s: Reg, over: Label) {
        self.r3(0x6b00_0000, d.0, d.0, s.0);
        self.b(VS, over);
    }
    pub fn mul32o(&mut self, d: Reg, s: Reg, over: Label) {
        self.r3(0x9b20_7c00, S.0, d.0, s.0);
        // Is it the same as its lower half with the sign?
        self.r3(0xeb20_c000, 31, S.0, S.0);
        self.b(NE, over);
        self.mov32(d, S);
    }
    pub fn and32(&mut self, d: Reg, s: Reg) {
        self.r3(0x0a00_0000, d.0, d.0, s.0);
    }
    pub fn or32(&mut self, d: Reg, s: Reg) {
        self.r3(0x2a00_0000, d.0, d.0, s.0);
    }
    pub fn xor32(&mut self, d: Reg, s: Reg) {
        self.r3(0x4a00_0000, d.0, d.0, s.0);
    }
    pub fn and32i(&mut self, d: Reg, n: i32) {
        self.movi(V, n as u32 as u64);
        self.and32(d, V);
    }
    pub fn or32i(&mut self, d: Reg, n: i32) {
        self.movi(V, n as u32 as u64);
        self.or32(d, V);
    }
    pub fn not32(&mut self, d: Reg) {
        self.r3(0x2a20_0000, d.0, 31, d.0);
    }
    pub fn neg32(&mut self, d: Reg) {
        self.r3(0x4b00_0000, d.0, 31, d.0);
    }
    pub fn shl32(&mut self, d: Reg, by: Reg) {
        self.r3(0x1ac0_2000, d.0, d.0, by.0);
    }
    pub fn shr32(&mut self, d: Reg, by: Reg) {
        self.r3(0x1ac0_2400, d.0, d.0, by.0);
    }
    pub fn sar32(&mut self, d: Reg, by: Reg) {
        self.r3(0x1ac0_2800, d.0, d.0, by.0);
    }
    pub fn shl32i(&mut self, d: Reg, n: u8) {
        let n = n as u32 & 31;
        self.r2(0x5300_0000 | (32 - n & 31) << 16 | (31 - n) << 10, d.0, d.0);
    }
    pub fn shr32i(&mut self, d: Reg, n: u8) {
        self.r2(0x5300_7c00 | (n as u32 & 31) << 16, d.0, d.0);
    }
    pub fn sar32i(&mut self, d: Reg, n: u8) {
        self.r2(0x1300_7c00 | (n as u32 & 31) << 16, d.0, d.0);
    }
    pub fn rem32(&mut self, by: Reg) {
        self.r3(0x1ac0_0800, S.0, T0.0, by.0);
        self.r3(0x1b00_8000 | (T0.0 as u32) << 10, T0.0, S.0, by.0);
    }

    // Comparing.

    pub fn cmp(&mut self, a: Reg, b: Reg) {
        self.r3(0xeb00_0000, 31, a.0, b.0);
    }
    pub fn cmpi(&mut self, a: Reg, n: i32) {
        let u = n.unsigned_abs();
        if u < 4096 {
            self.r2(if n < 0 { 0xb100_0000 } else { 0xf100_0000 } | u << 10, 31, a.0);
        } else {
            self.movi(S, n as i64 as u64);
            self.cmp(a, S);
        }
    }
    fn cmp32(&mut self, a: Reg, b: Reg) {
        self.r3(0x6b00_0000, 31, a.0, b.0);
    }
    pub fn cmp32i(&mut self, a: Reg, n: i32) {
        let u = n.unsigned_abs();
        if u < 4096 {
            self.r2(if n < 0 { 0x3100_0000 } else { 0x7100_0000 } | u << 10, 31, a.0);
        } else {
            self.movi(S, n as u32 as u64);
            self.cmp32(a, S);
        }
    }
    pub fn cmpm(&mut self, a: Reg, m: Mem) {
        let m = self.near(m);
        self.ld(V, m);
        self.cmp(a, V);
    }
    pub fn cmp32m(&mut self, a: Reg, m: Mem) {
        let m = self.near(m);
        self.ld32(V, m);
        self.cmp32(a, V);
    }
    pub fn cmp32mi(&mut self, m: Mem, n: i32) {
        let m = self.near(m);
        self.ld32(V, m);
        self.cmp32i(V, n);
    }
    pub fn cmp8mi(&mut self, m: Mem, n: u8) {
        let m = self.near(m);
        self.ld8(V, m);
        self.cmp32i(V, n as i32);
    }
    pub fn cmpmi(&mut self, m: Mem, n: i8) {
        let m = self.near(m);
        self.ld(V, m);
        self.cmpi(V, n as i32);
    }
    pub fn cmpmi32(&mut self, m: Mem, n: i32) {
        let m = self.near(m);
        self.ld(V, m);
        self.cmpi(V, n);
    }
    pub fn test32i(&mut self, a: Reg, n: i32) {
        self.movi(V, n as u32 as u64);
        self.r3(0x6a00_0000, 31, a.0, V.0);
    }

    // Going elsewhere.

    fn b(&mut self, cond: u32, l: Label) {
        self.fixes.push((self.code.len() as u32, l, Fix::Branch));
        self.w(0x5400_0000 | cond);
    }
    pub fn jmp(&mut self, l: Label) {
        self.fixes.push((self.code.len() as u32, l, Fix::Jump));
        self.w(0x1400_0000);
    }
    pub fn jcc(&mut self, c: Cond, l: Label) {
        let c = match c {
            Cond::Eq => EQ,
            Cond::Ne => NE,
            Cond::Lt => LT,
            Cond::Ge => GE,
            Cond::Le => LE,
            Cond::Gt => GT,
            Cond::Below => LO,
            Cond::AboveEq => HS,
            Cond::BelowEq => LS,
            Cond::Above => HI,
        };
        self.b(c, l);
    }
    pub fn jmpr(&mut self, r: Reg) {
        self.r2(0xd61f_0000, 0, r.0);
    }
    pub fn jmpm(&mut self, m: Mem) {
        let m = self.near(m);
        self.ld(V, m);
        self.jmpr(V);
    }
    pub fn jmp_far(&mut self, to: u32) {
        self.far.push((self.code.len() as u32, to));
        self.w(0x1400_0000);
    }
    pub fn call_far(&mut self, to: u32) {
        self.far.push((self.code.len() as u32, to));
        self.w(0x9400_0000);
    }

    // Numbers with fractions.

    pub fn fld(&mut self, d: FReg, m: Mem) {
        self.mem(0xfd40_0000, 8, d.0, m);
    }
    pub fn fst(&mut self, s: FReg, m: Mem) {
        self.mem(0xfd00_0000, 8, s.0, m);
    }
    pub fn fld32(&mut self, d: FReg, m: Mem) {
        self.mem(0xbd40_0000, 4, d.0, m);
        self.r2(0x1e22_c000, d.0, d.0);
    }
    pub fn fst32(&mut self, s: FReg, m: Mem) {
        self.r2(0x1e62_4000, s.0, s.0);
        self.mem(0xbd00_0000, 4, s.0, m);
    }
    pub fn fbits(&mut self, d: FReg, s: Reg) {
        self.r2(0x9e67_0000, d.0, s.0);
    }
    pub fn bitsf(&mut self, d: Reg, s: FReg) {
        self.r2(0x9e66_0000, d.0, s.0);
    }
    pub fn fadd(&mut self, d: FReg, s: FReg) {
        self.r3(0x1e60_2800, d.0, d.0, s.0);
    }
    pub fn fsub(&mut self, d: FReg, s: FReg) {
        self.r3(0x1e60_3800, d.0, d.0, s.0);
    }
    pub fn fmul(&mut self, d: FReg, s: FReg) {
        self.r3(0x1e60_0800, d.0, d.0, s.0);
    }
    pub fn fdiv(&mut self, d: FReg, s: FReg) {
        self.r3(0x1e60_1800, d.0, d.0, s.0);
    }
    pub fn fint(&mut self, d: FReg, s: Reg) {
        self.r2(0x1e62_0000, d.0, s.0);
    }
    pub fn whole(&mut self, d: Reg, s: FReg, not: Label) {
        self.r2(0x1e78_0000, d.0, s.0);
        self.fint(F2, d);
        self.fcmp(F2, s);
        self.b(NE, not);
        let ok = self.label();
        self.cmp32i(d, 0);
        self.b(NE, ok);
        // Zero without a sign has no bits set.
        self.bitsf(S, s);
        self.cmpi(S, 0);
        self.b(NE, not);
        self.bind(ok);
    }
    pub fn wrap(&mut self, d: Reg, s: FReg, not: Label) {
        self.r2(0x9e78_0000, d.0, s.0);
        // What does not fit gives the least or the greatest number of 64 bits.
        self.cmpi(d, 1);
        self.b(VS, not);
        self.cmpi(d, -1);
        self.b(VS, not);
        self.mov32(d, d);
    }
    fn fcmp(&mut self, a: FReg, b: FReg) {
        self.r3(0x1e60_2000, 0, a.0, b.0);
    }
    pub fn fbr(&mut self, c: FCond, a: FReg, b: FReg, l: Label) {
        self.fcmp(a, b);
        let c = match c {
            FCond::Gt => GT,
            FCond::Ge => GE,
            FCond::Lt => MI,
            FCond::Le => LS,
            FCond::Eq => EQ,
            FCond::NGt => LE,
            FCond::NGe => LT,
            FCond::NLt => PL,
            FCond::NLe => HI,
            FCond::NEq => NE,
        };
        self.b(c, l);
    }
    pub fn fnan(&mut self, a: FReg, l: Label) {
        self.fcmp(a, a);
        self.b(VS, l);
    }

    // The frame of the machine.

    pub fn enter(&mut self, tint: u64, tobj: u64, rest: impl FnOnce(&mut Asm)) {
        // stp x29, x30, [sp, #-160]!
        self.pair(0xa980_0000, -160, FRAME.0, LINK.0);
        self.r2(0x9100_0000, FRAME.0, SP.0);
        self.saved(0xa900_0000, 0x6d00_0000);
        self.mov(VM, Reg(0));
        self.mov(T5, Reg(1));
        self.mov(T0, Reg(2));
        self.movi(TINT, tint);
        self.movi(TOBJ, tobj);
        rest(self);
        self.jmpr(T5);
    }
    pub fn leave(&mut self) {
        self.saved(0xa940_0000, 0x6d40_0000);
        self.pair(0xa8c0_0000, 160, FRAME.0, LINK.0);
        self.w(0xd65f_03c0);
    }
    fn pair(&mut self, op: u32, off: i32, a: u8, b: u8) {
        self.w(op | (off / 8) as u32 % 128 << 15 | (b as u32) << 10 | (SP.0 as u32) << 5 | a as u32);
    }
    fn saved(&mut self, general: u32, float: u32) {
        for i in 0..5 {
            self.pair(general, 16 + 16 * i, 19 + 2 * i as u8, 20 + 2 * i as u8);
        }
        for i in 0..4 {
            self.pair(float, 96 + 16 * i, 8 + 2 * i as u8, 9 + 2 * i as u8);
        }
    }
    pub fn call_rust(&mut self, f: usize, called: bool) {
        if called {
            self.pair(0xa980_0000, -16, FRAME.0, LINK.0);
        }
        self.mov(Reg(0), VM);
        self.movi(S, f as u64);
        self.r2(0xd63f_0000, 0, S.0);
        if called {
            self.pair(0xa8c0_0000, 16, FRAME.0, LINK.0);
        }
    }
    pub fn go_back(&mut self) {
        self.w(0xd65f_03c0);
    }
    pub fn forget(&mut self) {}
}
