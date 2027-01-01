//! Memory for machine code. It is never writable and executable at once: code is written while its
//! pages are writable, and runs after they were switched to executable. One range of addresses is
//! set aside for each engine, all of whose code runs on one thread, so nothing runs in a page
//! while it is written to.

use std::cell::{Cell, RefCell};

/// How much code one engine may have. Everything in it is within reach of a direct call.
pub const MOST: usize = 32 << 20;
const PAGE: usize = 1 << 14;

pub struct Region {
    base: *mut u8,
    /// Up to where pages have been taken from the system.
    ready: Cell<usize>,
    /// Up to where code was ever put.
    used: Cell<usize>,
    /// Places given back: where, and how long.
    free: RefCell<Vec<(usize, usize)>>,
    /// Bytes of code in use now.
    pub live: Cell<usize>,
}

/// Code in a region, which goes back to it when this is dropped.
pub struct Piece {
    region: std::rc::Rc<Region>,
    at: usize,
    len: usize,
}

impl Piece {
    pub fn start(&self) -> *const u8 {
        // SAFETY: a piece lies in its region.
        unsafe { self.region.base.add(self.at) }
    }
}

impl Drop for Piece {
    fn drop(&mut self) {
        // Whoever drops the code of a function knows that no call of it is under way: calls keep
        // their function from being collected.
        self.region.give_back(self.at, self.len);
    }
}

impl Region {
    /// Set addresses aside. None if the system does not want us to have code of our own.
    pub fn new() -> Option<Region> {
        let base = sys::reserve(MOST)?;
        let region = Region { base, ready: Cell::new(PAGE), used: Cell::new(0), free: RefCell::new(Vec::new()), live: Cell::new(0) };
        // Some systems give memory but refuse to make what was written executable. Find out now, while
        // there is no code yet that would be left in a page like that.
        // SAFETY: the first pages of the region, with nothing in them.
        let fine = sys::commit(base, PAGE) && unsafe { sys::writable(base, PAGE) && sys::executable(base, PAGE) };
        fine.then_some(region)
    }

    pub fn base(&self) -> *const u8 {
        self.base
    }

    fn give_back(&self, at: usize, len: usize) {
        self.live.set(self.live.get() - len);
        let mut f = self.free.borrow_mut();
        let i = f.partition_point(|x| x.0 < at);
        f.insert(i, (at, len));
        if i + 1 < f.len() && f[i].0 + f[i].1 == f[i + 1].0 {
            f[i].1 += f[i + 1].1;
            f.remove(i + 1);
        }
        if i > 0 && f[i - 1].0 + f[i - 1].1 == f[i].0 {
            f[i - 1].1 += f[i].1;
            f.remove(i);
        }
    }

    /// Put code into the region. `code` is given the place it will be at, counted from the start of
    /// the region, to finish what depends on that.
    pub fn put(self: &std::rc::Rc<Self>, len: usize, code: impl FnOnce(usize) -> Vec<u8>) -> Option<Piece> {
        let len = len.next_multiple_of(16);
        let mut free = self.free.borrow_mut();
        let at = match free.iter().position(|f| f.1 >= len) {
            Some(i) => {
                let at = free[i].0;
                free[i] = (at + len, free[i].1 - len);
                if free[i].1 == 0 {
                    free.remove(i);
                }
                at
            }
            None => {
                let at = self.used.get();
                if at + len > MOST {
                    return None;
                }
                let need = (at + len).next_multiple_of(PAGE);
                if need > self.ready.get() {
                    let from = self.ready.get();
                    // SAFETY: both ends are within what was set aside.
                    if !sys::commit(unsafe { self.base.add(from) }, need - from) {
                        return None;
                    }
                    self.ready.set(need);
                }
                self.used.set(at + len);
                at
            }
        };
        drop(free);
        self.live.set(self.live.get() + len);
        let piece = Piece { region: self.clone(), at, len };
        let bytes = code(at);
        assert!(bytes.len() <= len);
        let from = at / PAGE * PAGE;
        let to = (at + len).next_multiple_of(PAGE);
        // SAFETY: the pages are ours and committed, `bytes` fits into the piece, and no code of this
        // region runs now: it runs only on this thread, which is here.
        unsafe {
            if !sys::writable(self.base.add(from), to - from) {
                // As they were: executable, and nothing was written.
                return None;
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.base.add(at), bytes.len());
            // The system has done this before, see `new`. If it stops to, other code in the page cannot
            // run any more, so there is no going on from there.
            assert!(sys::executable(self.base.add(from), to - from), "code cannot be made executable");
            sys::flush(self.base.add(at), len);
        }
        Some(piece)
    }
}

impl Drop for Region {
    fn drop(&mut self) {
        sys::release(self.base, MOST);
    }
}

#[cfg(windows)]
mod sys {
    use std::ffi::c_void;
    unsafe extern "system" {
        fn VirtualAlloc(at: *mut c_void, n: usize, kind: u32, protect: u32) -> *mut c_void;
        fn VirtualProtect(at: *mut c_void, n: usize, protect: u32, old: *mut u32) -> i32;
        fn VirtualFree(at: *mut c_void, n: usize, kind: u32) -> i32;
        fn GetCurrentProcess() -> *mut c_void;
        fn FlushInstructionCache(process: *mut c_void, at: *const c_void, n: usize) -> i32;
    }
    const COMMIT: u32 = 0x1000;
    const RESERVE: u32 = 0x2000;
    const RELEASE: u32 = 0x8000;
    const NO_ACCESS: u32 = 1;
    const READ: u32 = 2;
    const READ_WRITE: u32 = 4;
    const EXECUTE_READ: u32 = 0x20;

    // SAFETY of all of these: calls of the system about pages that `Region` set aside, with the
    // sizes it set aside; the system checks them and answers whether it did what was asked.
    pub fn reserve(n: usize) -> Option<*mut u8> {
        let p = unsafe { VirtualAlloc(std::ptr::null_mut(), n, RESERVE, NO_ACCESS) } as *mut u8;
        (!p.is_null()).then_some(p)
    }
    pub fn commit(at: *mut u8, n: usize) -> bool {
        !unsafe { VirtualAlloc(at as *mut c_void, n, COMMIT, READ) }.is_null()
    }
    fn protect(at: *mut u8, n: usize, how: u32) -> bool {
        let mut old = 0;
        unsafe { VirtualProtect(at as *mut c_void, n, how, &mut old) != 0 }
    }
    pub unsafe fn writable(at: *mut u8, n: usize) -> bool {
        protect(at, n, READ_WRITE)
    }
    pub unsafe fn executable(at: *mut u8, n: usize) -> bool {
        protect(at, n, EXECUTE_READ)
    }
    pub unsafe fn flush(at: *const u8, n: usize) {
        unsafe { FlushInstructionCache(GetCurrentProcess(), at as *const c_void, n) };
    }
    pub fn release(at: *mut u8, _: usize) {
        unsafe { VirtualFree(at as *mut c_void, 0, RELEASE) };
    }
}

#[cfg(unix)]
mod sys {
    use std::ffi::c_void;
    unsafe extern "C" {
        fn mmap(at: *mut c_void, n: usize, protect: i32, flags: i32, file: i32, offset: i64) -> *mut c_void;
        fn munmap(at: *mut c_void, n: usize) -> i32;
        fn mprotect(at: *mut c_void, n: usize, protect: i32) -> i32;
    }
    const READ: i32 = 1;
    const WRITE: i32 = 2;
    const EXECUTE: i32 = 4;
    const PRIVATE: i32 = 2;
    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd"))]
    const ANONYMOUS: i32 = 0x1000;
    #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd")))]
    const ANONYMOUS: i32 = 0x20;

    fn map(n: usize, protect: i32, flags: i32) -> Option<*mut u8> {
        // SAFETY: new pages, wherever the system likes.
        let p = unsafe { mmap(std::ptr::null_mut(), n, protect, PRIVATE | ANONYMOUS | flags, -1, 0) };
        (p as isize != -1).then_some(p as *mut u8)
    }
    pub fn release(at: *mut u8, n: usize) {
        // SAFETY: the pages that `map` gave, which nobody uses any more.
        unsafe { munmap(at as *mut c_void, n) };
    }

    /// Pages that are changed as a whole, for all threads.
    mod plain {
        use super::*;
        pub fn reserve(n: usize) -> Option<*mut u8> {
            map(n, 0, 0)
        }
        pub fn commit(at: *mut u8, n: usize) -> bool {
            // SAFETY: pages of the region, not used so far.
            unsafe { mprotect(at as *mut c_void, n, READ) == 0 }
        }
        // SAFETY of both: whole pages of the region, in which no code is running.
        pub unsafe fn writable(at: *mut u8, n: usize) -> bool {
            unsafe { mprotect(at as *mut c_void, n, READ | WRITE) == 0 }
        }
        pub unsafe fn executable(at: *mut u8, n: usize) -> bool {
            unsafe { mprotect(at as *mut c_void, n, READ | EXECUTE) == 0 }
        }
    }

    // Macs with processors of their own have pages for code that each thread sees either as writable
    // or as executable, never both, and switches between the two at once for all of them. Where the
    // system does not give such pages, as on some virtual machines, the usual ones may do.
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    mod switch {
        use super::*;
        const JIT: i32 = 0x800;
        unsafe extern "C" {
            fn pthread_jit_write_protect_np(on: i32);
            fn pthread_jit_write_protect_supported_np() -> i32;
        }
        /// Whether there are such pages, found out once by asking for one.
        fn there() -> bool {
            static THERE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *THERE.get_or_init(|| {
                // SAFETY: only asks.
                if unsafe { pthread_jit_write_protect_supported_np() } == 0 {
                    return false;
                }
                let one = map(super::super::PAGE, READ | WRITE | EXECUTE, JIT);
                one.map(|p| release(p, super::super::PAGE)).is_some()
            })
        }
        pub fn reserve(n: usize) -> Option<*mut u8> {
            if !there() {
                return plain::reserve(n);
            }
            let p = map(n, READ | WRITE | EXECUTE, JIT)?;
            // SAFETY: threads begin with the pages executable; this makes sure of it.
            unsafe { pthread_jit_write_protect_np(1) };
            Some(p)
        }
        pub fn commit(at: *mut u8, n: usize) -> bool {
            there() || plain::commit(at, n)
        }
        // SAFETY of both: what changes is only how this thread sees its pages for code, none of
        // which it is running; or else as in `plain`.
        pub unsafe fn writable(at: *mut u8, n: usize) -> bool {
            if !there() {
                return unsafe { plain::writable(at, n) };
            }
            unsafe { pthread_jit_write_protect_np(0) };
            true
        }
        pub unsafe fn executable(at: *mut u8, n: usize) -> bool {
            if !there() {
                return unsafe { plain::executable(at, n) };
            }
            unsafe { pthread_jit_write_protect_np(1) };
            true
        }
    }
    #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
    use plain as switch;
    pub use switch::*;

    /// Have the processor forget what it read of these addresses as instructions before.
    pub unsafe fn flush(at: *const u8, n: usize) {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            unsafe extern "C" {
                fn sys_icache_invalidate(at: *const c_void, n: usize);
            }
            unsafe { sys_icache_invalidate(at as *const c_void, n) };
        }
        #[cfg(all(not(target_os = "macos"), target_arch = "aarch64"))]
        // SAFETY: the instructions that the manual of the processor gives for this, over readable
        // addresses. The sizes of the lines are what the processor says they are.
        unsafe {
            use std::arch::asm;
            let info: usize;
            asm!("mrs {}, ctr_el0", out(reg) info);
            let (data, code) = (4usize << (info >> 16 & 15), 4usize << (info & 15));
            let end = at as usize + n;
            let mut p = at as usize & !(data - 1);
            while p < end {
                asm!("dc cvau, {}", in(reg) p);
                p += data;
            }
            asm!("dsb ish");
            let mut p = at as usize & !(code - 1);
            while p < end {
                asm!("ic ivau, {}", in(reg) p);
                p += code;
            }
            asm!("dsb ish", "isb");
        }
        #[cfg(not(target_arch = "aarch64"))]
        let _ = (at, n);
    }
}
