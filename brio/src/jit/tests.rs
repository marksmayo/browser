//! The assembler of this processor, instruction by instruction: small programs are put together, run,
//! and compared with what Rust computes. The compiler itself is tested with scripts, in `tests/`.

use super::arch::*;
use super::mem::Region;
use super::{Cond, FCond, Label, Mem};
use std::rc::Rc;

const HARD: [i32; 14] = [0, 1, -1, 2, 7, -7, 31, 255, 4095, 4096, 65536, i32::MAX, i32::MIN, i32::MIN + 1];
const REAL: [f64; 17] = [0.0, -0.0, 1.0, -1.0, 0.5, -2.5, 1e9, 2147483647.0, 2147483648.0, -2147483648.0, -2147483649.0, 4294967296.0, 1e300, -1e19, f64::NAN, f64::INFINITY, f64::NEG_INFINITY];

/// Run a piece of code. VM points to `words`; what is in T0 at the end comes back.
fn run(words: &mut [u64], code: impl FnOnce(&mut Asm)) -> u64 {
    let region = Rc::new(Region::new().expect("memory for code"));
    let mut a = Asm::new();
    a.enter(TAG, 0, |_| {});
    let at = a.code.len();
    code(&mut a);
    a.leave();
    let piece = region.put(a.code.len(), |at| a.finish(at)).expect("room");
    // SAFETY: `enter` makes a function of this type, and `leave` ends it.
    let f = unsafe { std::mem::transmute::<*const u8, extern "C" fn(*mut u64, *const u8, u64) -> u64>(piece.start()) };
    f(words.as_mut_ptr(), piece.start().wrapping_add(at), 0)
}
const TAG: u64 = 0xfff9 << 48;

fn at(i: i32) -> Mem<Reg> {
    Mem::at(VM, i * 8)
}
/// 1 if a jump to the label was taken, else what is in T0.
fn or_one(a: &mut Asm, code: impl FnOnce(&mut Asm, Label)) {
    let (l, end) = (a.label(), a.label());
    code(a, l);
    a.jmp(end);
    a.bind(l);
    a.movi(T0, 1 << 40);
    a.bind(end);
}
const JUMPED: u64 = 1 << 40;

#[test]
fn numbers_and_memory() {
    for v in [0, 1, 0xffff, 0x10000, 0xffff_ffff, 0x1_0000_0000, 0x7ff8 << 48, TAG, !0, !1, !0xffff_0000, 0x1234_5678_9abc_def0, 0xffff_0000_ffff_0000] {
        assert_eq!(run(&mut [0], |a| a.movi(T0, v)), v);
        let mut w = [0; 3];
        run(&mut w, |a| {
            a.movi(T3, 1);
            a.sti(v, at(0));
            a.sti(v, Mem::ix(VM, T3, 3, 8));
        });
        assert_eq!(w, [v, 0, v]);
    }
    // All registers, as addresses and as values, near and far.
    let regs = [T0, T1, T2, T3, T4, T5];
    let mut w = vec![0; 9000];
    for (i, &r) in regs.iter().enumerate() {
        for off in [0, 8, 200, 4088, 32760, 32768, 70000] {
            w[off as usize / 8] = 0x8182_8384_8586_8788 + i as u64;
            let v = run(&mut w, |a| {
                a.mov(r, VM);
                a.ld(r, Mem::at(r, off));
                a.mov(T0, r);
            });
            assert_eq!(v, 0x8182_8384_8586_8788 + i as u64);
        }
        for &s in &regs {
            if s != r {
                w[7] = 5;
                let v = run(&mut w, |a| {
                    a.mov(r, VM);
                    a.movi(s, 5);
                    a.ld(r, Mem::ix(r, s, 3, 16));
                    a.lea(s, Mem::ix(r, r, 1, -1));
                    a.mov(T0, s);
                });
                assert_eq!(v, 14);
            }
        }
    }
    let v = 0x81f2_8384_85f6_f788_u64;
    let parts: [(fn(&mut Asm, Reg, Mem<Reg>), u64); 6] = [(Asm::ld, v), (Asm::ld32, 0x85f6_f788), (Asm::ld16, 0xf788), (Asm::ld8, 0x88), (Asm::ld16s, -0x878_i32 as u32 as u64), (Asm::ld8s, -0x78_i32 as u32 as u64)];
    for (f, want) in parts {
        // Loads with a sign fill 32 bits; more is not promised.
        assert_eq!(run(&mut [v], |a| {
            f(a, T2, at(0));
            a.mov(T0, T2);
        }) as u32, want as u32);
    }
    let mut w = [!0u64; 5];
    run(&mut w, |a| {
        a.movi(T4, 0x1122_3344_5566_7788);
        a.st(T4, at(0));
        a.st32(T4, at(1));
        a.st16(T4, at(2));
        a.st8(T4, at(3));
        a.sti8(3, Mem::at(VM, 33));
        a.addm(-3, at(4));
    });
    assert_eq!(w, [0x1122_3344_5566_7788, 0xffff_ffff_5566_7788, 0xffff_ffff_ffff_7788, 0xffff_ffff_ffff_ff88, 0xffff_ffff_ffff_03fc]);
}

#[test]
fn whole_numbers() {
    let two = |x: i32, y: i32, f: &dyn Fn(&mut Asm, Label)| {
        run(&mut [x as u32 as u64, y as u32 as u64], |a| {
            or_one(a, |a, l| {
                a.ld32(T0, at(0));
                a.ld32(T1, at(1));
                f(a, l);
            })
        })
    };
    let small = |n: i32| n as u32 as u64;
    for x in HARD {
        for y in HARD {
            let over = |r: Option<i32>| r.map_or(JUMPED, small);
            assert_eq!(two(x, y, &|a, l| a.add32o(T0, T1, l)), over(x.checked_add(y)));
            assert_eq!(two(x, y, &|a, l| a.sub32o(T0, T1, l)), over(x.checked_sub(y)));
            assert_eq!(two(x, y, &|a, l| a.mul32o(T0, T1, l)), over(x.checked_mul(y)), "{x} * {y}");
            assert_eq!(two(x, y, &|a, l| a.add32io(T0, y, l)), over(x.checked_add(y)), "{x} + {y}");
            assert_eq!(two(x, y, &|a, _| a.and32(T0, T1)), small(x & y));
            assert_eq!(two(x, y, &|a, _| a.or32(T0, T1)), small(x | y));
            assert_eq!(two(x, y, &|a, _| a.xor32(T0, T1)), small(x ^ y));
            assert_eq!(two(x, y, &|a, _| a.and32i(T0, y)), small(x & y));
            assert_eq!(two(x, y, &|a, _| a.or32i(T0, y)), small(x | y));
            assert_eq!(two(x, y, &|a, _| a.shl32(T0, T1)), small(x.wrapping_shl(y as u32)));
            assert_eq!(two(x, y, &|a, _| a.sar32(T0, T1)), small(x.wrapping_shr(y as u32)));
            assert_eq!(two(x, y, &|a, _| a.shr32(T0, T1)), (x as u32).wrapping_shr(y as u32) as u64);
            if x >= 0 && y > 0 {
                assert_eq!(two(x, y, &|a, _| a.rem32(T1)), small(x % y));
            }
            let (u, v) = (x as u32, y as u32);
            let conds = [(Cond::Eq, x == y), (Cond::Ne, x != y), (Cond::Lt, x < y), (Cond::Le, x <= y), (Cond::Gt, x > y), (Cond::Ge, x >= y), (Cond::Below, u < v), (Cond::BelowEq, u <= v), (Cond::Above, u > v), (Cond::AboveEq, u >= v)];
            for (c, want) in conds {
                let got = [
                    two(x, y, &|a, l| {
                        a.cmp32m(T0, at(1));
                        a.jcc(c, l);
                    }),
                    two(x, y, &|a, l| {
                        a.cmp32i(T0, y);
                        a.jcc(c, l);
                    }),
                    two(x, y, &|a, l| {
                        a.cmp32mi(at(0), y);
                        a.jcc(c, l);
                    }),
                ];
                assert_eq!(got.map(|g| g == JUMPED), [want; 3], "{x} {c:?} {y}");
            }
        }
        for n in 0..32 {
            assert_eq!(two(x, 0, &|a, _| a.shl32i(T0, n)), small(x << n));
            assert_eq!(two(x, 0, &|a, _| a.sar32i(T0, n)), small(x >> n));
            assert_eq!(two(x, 0, &|a, _| a.shr32i(T0, n)), (x as u32 >> n) as u64);
        }
        assert_eq!(two(x, 0, &|a, _| a.not32(T0)), small(!x));
        assert_eq!(two(x, 0, &|a, _| a.neg32(T0)), small(x.wrapping_neg()));
        assert_eq!(two(x, 0, &|a, _| a.or(T0, TINT)), TAG | small(x));
        assert_eq!(two(x, 0, &|a, l| {
            a.test32i(T0, 0x1001);
            a.jcc(Cond::Ne, l);
        }) == JUMPED, x & 0x1001 != 0);
    }
}

#[test]
fn wide_numbers() {
    let all = [0, 1, 0x7f, 5000, 1 << 32, 1 << 63, !0, !0 - 1, TAG, i64::MAX as u64];
    let jumps = |w: &mut [u64], f: &dyn Fn(&mut Asm, Label)| run(w, |a| or_one(a, |a, l| {
        a.ld(T0, at(0));
        a.ld(T1, at(1));
        f(a, l);
        a.movi(T0, 0);
    })) == JUMPED;
    for x in all {
        for y in all {
            for (c, want) in [(Cond::Eq, x == y), (Cond::Below, x < y), (Cond::AboveEq, x >= y), (Cond::Above, x > y), (Cond::Lt, (x as i64) < y as i64)] {
                assert_eq!(jumps(&mut [x, y], &|a, l| { a.cmp(T0, T1); a.jcc(c, l) }), want);
                assert_eq!(jumps(&mut [x, y], &|a, l| { a.cmpm(T0, at(1)); a.jcc(c, l) }), want);
            }
            assert_eq!(run(&mut [x, y], |a| { a.ld(T0, at(0)); a.ld(T1, at(1)); a.add(T0, T1) }), x.wrapping_add(y));
            assert_eq!(run(&mut [x, y], |a| { a.ld(T0, at(0)); a.ld(T1, at(1)); a.xor(T0, T1) }), x ^ y);
        }
        for n in [0, 1, -1, 127, 5000, -5000, i32::MAX, i32::MIN] {
            assert_eq!(jumps(&mut [x, 0], &|a, l| { a.cmpi(T0, n); a.jcc(Cond::Above, l) }), x > n as i64 as u64);
            assert_eq!(jumps(&mut [x, 0], &|a, l| { a.cmpmi32(at(0), n); a.jcc(Cond::Lt, l) }), (x as i64) < n as i64);
            assert_eq!(run(&mut [x], |a| { a.ld(T0, at(0)); a.addi(T0, n) }), x.wrapping_add(n as i64 as u64));
        }
        assert_eq!(jumps(&mut [x, 0], &|a, l| { a.cmpmi(at(0), 1); a.jcc(Cond::Eq, l) }), x == 1);
        assert_eq!(jumps(&mut [x, 0], &|a, l| { a.cmp8mi(at(0), 0xff); a.jcc(Cond::Eq, l) }), x as u8 == 0xff);
        assert_eq!(run(&mut [x], |a| { a.ld(T0, at(0)); a.shri(T0, 32) }), x >> 32);
        assert_eq!(jumps(&mut [x, 0], &|a, l| a.upper(T0, T2, l)), x >> 48 != 0);
        assert_eq!(run(&mut [x], |a| { a.ld(T0, at(0)); a.pointer(T0) }), x << 16 >> 16);
        assert_eq!(run(&mut [x], |a| { a.ld(T0, at(0)); a.mov32(T0, T0) }), x as u32 as u64);
    }
    let mut w = [3];
    for left in [2, 1, 0] {
        let zero = run(&mut w, |a| or_one(a, |a, l| { a.count_down(at(0), l); a.movi(T0, 0) })) == JUMPED;
        assert_eq!((w[0], zero), (left, left == 0));
    }
}

#[test]
fn fractions() {
    for x in REAL {
        for y in REAL {
            let sum = |f: fn(&mut Asm, FReg, FReg)| f64::from_bits(run(&mut [x.to_bits(), y.to_bits()], |a| { a.fld(F0, at(0)); a.fld(F1, at(1)); f(a, F0, F1); a.bitsf(T0, F0) }));
            let same = |a: f64, b: f64| assert!(a.to_bits() == b.to_bits() || a.is_nan() && b.is_nan(), "{x} {y}: {a} {b}");
            same(sum(Asm::fadd), x + y);
            same(sum(Asm::fsub), x - y);
            same(sum(Asm::fmul), x * y);
            same(sum(Asm::fdiv), x / y);
            for (c, want) in [(FCond::Lt, x < y), (FCond::Le, x <= y), (FCond::Gt, x > y), (FCond::Ge, x >= y), (FCond::Eq, x == y), (FCond::NLt, !(x < y)), (FCond::NLe, !(x <= y)), (FCond::NGt, !(x > y)), (FCond::NGe, !(x >= y)), (FCond::NEq, x != y)] {
                let got = run(&mut [x.to_bits(), y.to_bits()], |a| or_one(a, |a, l| { a.fld(F0, at(0)); a.fld(F1, at(1)); a.fbr(c, F0, F1, l); a.movi(T0, 0) }));
                assert_eq!(got == JUMPED, want, "{x} {c:?} {y}");
            }
        }
        let one = |f: &dyn Fn(&mut Asm, Label)| run(&mut [x.to_bits(), 0], |a| or_one(a, |a, l| { a.fld(F0, at(0)); f(a, l) }));
        let whole = (x as i32 as f64).to_bits() == x.to_bits();
        assert_eq!(one(&|a, l| { a.whole(T0, F0, l); a.mov32(T0, T0) }), if whole { x as i32 as u32 as u64 } else { JUMPED }, "{x}");
        let got = one(&|a, l| a.wrap(T0, F0, l));
        let fits = x.abs() < 9e18;
        // What is not a number may be 0 at once or a jump.
        assert!(got == if fits { x as i64 as u32 as u64 } else { JUMPED } || x.is_nan() && got == 0, "{x} {got}");
        assert_eq!(one(&|a, l| { a.fnan(F0, l); a.movi(T0, 0) }) == JUMPED, x.is_nan());
        let mut w = [x.to_bits(), 0, 0];
        run(&mut w, |a| { a.fld(F0, at(0)); a.fst32(F0, at(1)); a.fld32(F1, at(1)); a.fst(F1, at(2)); a.ld(T0, at(0)); a.fbits(F2, T0); a.fst(F2, at(0)) });
        assert_eq!((w[0], w[1] as u32), (x.to_bits(), (x as f32).to_bits()));
        assert!(f64::from_bits(w[2]) == x as f32 as f64 || x.is_nan());
    }
    for n in HARD {
        assert_eq!(f64::from_bits(run(&mut [n as u32 as u64], |a| { a.ld32(T0, at(0)); a.fint(F0, T0); a.bitsf(T0, F0) })), n as f64);
    }
}

#[test]
fn going_elsewhere() {
    extern "C" fn seven(vm: *mut u64, x: u64) -> u64 {
        // Enough that saved registers and the alignment of the stack matter.
        let text = format!("{x} {:.3}", x as f64 / 3.0);
        unsafe { *vm += text.len() as u64 };
        x * 7
    }
    let mut w = [1, 0];
    // A piece that is called, which calls Rust, and an address to go on at.
    let got = run(&mut w, |a| {
        let (piece, over, on) = (a.label(), a.label(), a.label());
        a.jmp(over);
        a.bind(piece);
        let at_piece = a.code.len() as u32;
        a.call_rust(seven as *const () as usize, true);
        a.go_back();
        a.bind(over);
        a.movi(ARG, 6);
        a.call_far(at_piece);
        a.adr(T5, on);
        a.st(T5, at(1));
        a.jmpm(at(1));
        a.movi(T0, 1);
        a.bind(on);
        a.adr(T5, on);
        a.mov(ARG, T0);
        a.call_rust(seven as *const () as usize, false);
    });
    assert_eq!(got, 6 * 7 * 7);
    assert_eq!(w[0], 1 + "6 2.000".len() as u64 + "42 14.000".len() as u64);
}

/// The code for arm64, for looking at with other tools, on machines of any kind:
/// `ARM64_OUT=file cargo test -p brio arm64_code`, then
/// `llvm-objcopy -I binary -O elf64-littleaarch64 file file.o && llvm-objdump -D file.o`.
#[test]
fn arm64_code() {
    use super::a64::*;
    let Some(out) = std::env::var_os("ARM64_OUT") else { return };
    let mut a = Asm::new();
    let l = a.label();
    a.bind(l);
    a.enter(TAG, 0xfffb << 48, |_| {});
    let near = Mem::at(VM, 40);
    a.adr(T5, l);
    for m in [Mem::at(T1, 16), Mem::at(T1, -8), Mem::at(T1, 40000), Mem::ix(T1, T2, 3, 24)] {
        a.ld(T0, m);
        a.ld32(T0, m);
        a.ld16(T0, m);
        a.ld8(T0, m);
        a.ld16s(T0, m);
        a.ld8s(T0, m);
        a.st(T0, m);
        a.st32(T0, m);
        a.st16(T0, m);
        a.st8(T0, m);
        a.lea(T3, m);
        a.fld(F1, m);
        a.fst(F1, m);
        a.fld32(F1, m);
        a.fst32(F1, m);
    }
    a.sti(!0xffff, near);
    a.sti8(2, near);
    a.addm(-1, near);
    a.count_down(near, l);
    a.addi(T2, -5);
    a.shri(T2, 48);
    a.pointer(T2);
    a.add32o(T0, T1, l);
    a.sub32o(T0, T1, l);
    a.mul32o(T0, T1, l);
    a.not32(T3);
    a.neg32(T3);
    a.shl32(T0, T1);
    a.shr32(T0, T1);
    a.sar32(T0, T1);
    a.shl32i(T0, 5);
    a.shr32i(T0, 5);
    a.sar32i(T0, 5);
    a.rem32(T1);
    a.cmp(T0, T1);
    a.cmpi(T0, -3);
    a.cmp32i(T0, 77);
    a.test32i(T0, 1);
    a.jmpm(near);
    a.fbits(F0, T1);
    a.bitsf(T1, F0);
    a.fadd(F0, F1);
    a.fsub(F0, F1);
    a.fmul(F0, F1);
    a.fdiv(F0, F1);
    a.fint(F0, T1);
    a.whole(T0, F1, l);
    a.wrap(T0, F1, l);
    a.fbr(FCond::NLe, F0, F1, l);
    a.fnan(F0, l);
    a.call_rust(0x1234_5678_9abc, true);
    a.go_back();
    a.leave();
    std::fs::write(out, a.finish(0)).unwrap();
}
