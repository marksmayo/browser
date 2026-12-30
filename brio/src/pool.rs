//! Memory for the many small things: freed pieces wait in lists by size, a set of lists to each
//! thread, so that most requests are a look at a list. Large pieces come from the system.
//!
//! A program puts it to use with `#[global_allocator] static POOL: brio::pool::Pool = Pool;`

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::UnsafeCell;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};

/// Sizes go up in steps of 16 bytes to this.
const MOST: usize = 512;
const SIZES: usize = MOST / 16;
const CHUNK: usize = 1 << 16;

struct Lists {
    free: [*mut u8; SIZES],
    /// What is left of the last piece got from the system.
    at: *mut u8,
    left: usize,
}

impl Lists {
    const fn new() -> Lists {
        Lists { free: [null_mut(); SIZES], at: null_mut(), left: 0 }
    }
    #[inline(always)]
    unsafe fn take(&mut self, i: usize) -> *mut u8 {
        let p = self.free[i];
        if p.is_null() {
            return unsafe { self.more(i) };
        }
        self.free[i] = unsafe { *(p as *mut *mut u8) };
        p
    }
    #[inline(always)]
    unsafe fn give(&mut self, i: usize, p: *mut u8) {
        unsafe { *(p as *mut *mut u8) = self.free[i] };
        self.free[i] = p;
    }
    #[cold]
    unsafe fn more(&mut self, i: usize) -> *mut u8 {
        // Something from a thread that is no more?
        if LEFT.any.load(Ordering::Relaxed) {
            let p = LEFT.with(|l| l.whole(i));
            if !p.is_null() {
                self.free[i] = unsafe { *(p as *mut *mut u8) };
                return p;
            }
        }
        let n = (i + 1) * 16;
        if self.left < n {
            let p = unsafe { System.alloc(Layout::from_size_align_unchecked(CHUNK, 16)) };
            if p.is_null() {
                return p;
            }
            // The rest of the old piece is good for one of a smaller size.
            if self.left >= 16 {
                let at = self.at;
                unsafe { self.give(self.left / 16 - 1, at) };
            }
            (self.at, self.left) = (p, CHUNK);
        }
        let p = self.at;
        self.at = unsafe { p.add(n) };
        self.left -= n;
        p
    }
}

/// Lists of lists: the first piece of each says in its second word where the next list starts.
impl Lists {
    unsafe fn next_list(p: *mut u8) -> *mut *mut u8 {
        unsafe { (p as *mut *mut u8).add(1) }
    }
    /// Take a whole list.
    fn whole(&mut self, i: usize) -> *mut u8 {
        let p = self.free[i];
        if !p.is_null() {
            self.free[i] = unsafe { *Self::next_list(p) };
        }
        p
    }
    fn add_whole(&mut self, i: usize, p: *mut u8) {
        if !p.is_null() {
            unsafe { *Self::next_list(p) = self.free[i] };
            self.free[i] = p;
        }
    }
    /// Take one piece.
    fn one(&mut self, i: usize) -> *mut u8 {
        let p = self.whole(i);
        if !p.is_null() {
            self.add_whole(i, unsafe { *(p as *mut *mut u8) });
        }
        p
    }
    fn add_one(&mut self, i: usize, p: *mut u8) {
        let list = self.whole(i);
        unsafe { *(p as *mut *mut u8) = list };
        self.add_whole(i, p);
    }
}

/// The lists of threads that ended, and of those just ending.
struct Shared {
    any: AtomicBool,
    busy: AtomicBool,
    lists: UnsafeCell<Lists>,
}
unsafe impl Sync for Shared {}
static LEFT: Shared = Shared { any: AtomicBool::new(false), busy: AtomicBool::new(false), lists: UnsafeCell::new(Lists::new()) };

impl Shared {
    fn with<T>(&self, f: impl FnOnce(&mut Lists) -> T) -> T {
        while self.busy.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
            std::hint::spin_loop();
        }
        let r = f(unsafe { &mut *self.lists.get() });
        self.busy.store(false, Ordering::Release);
        r
    }
}

struct Mine(UnsafeCell<Lists>);

impl Drop for Mine {
    fn drop(&mut self) {
        let mine = self.0.get_mut();
        LEFT.with(|l| {
            for i in 0..SIZES {
                l.add_whole(i, std::mem::replace(&mut mine.free[i], null_mut()));
            }
        });
        LEFT.any.store(true, Ordering::Relaxed);
    }
}

thread_local! {
    static MINE: Mine = const { Mine(UnsafeCell::new(Lists::new())) };
}

pub struct Pool;

#[inline(always)]
fn small(l: &Layout) -> bool {
    l.size() <= MOST && l.align() <= 16 && l.size() != 0
}

unsafe impl GlobalAlloc for Pool {
    #[inline]
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if !small(&l) {
            return unsafe { System.alloc(l) };
        }
        let i = (l.size() - 1) / 16;
        match MINE.try_with(|m| unsafe { (*m.0.get()).take(i) }) {
            Ok(p) => p,
            Err(_) => match LEFT.with(|s| s.one(i)) {
                p if p.is_null() => unsafe { System.alloc(Layout::from_size_align_unchecked((i + 1) * 16, 16)) },
                p => p,
            },
        }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        if !small(&l) {
            return unsafe { System.alloc_zeroed(l) };
        }
        let p = unsafe { self.alloc(l) };
        if !p.is_null() {
            unsafe { p.write_bytes(0, l.size()) };
        }
        p
    }
    #[inline]
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        if !small(&l) {
            return unsafe { System.dealloc(p, l) };
        }
        let i = (l.size() - 1) / 16;
        if MINE.try_with(|m| unsafe { (*m.0.get()).give(i, p) }).is_err() {
            LEFT.with(|s| s.add_one(i, p));
        }
    }
    #[inline]
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        let new = unsafe { Layout::from_size_align_unchecked(n, l.align()) };
        match (small(&l), small(&new)) {
            (false, false) => unsafe { System.realloc(p, l, n) },
            (true, true) if (l.size() - 1) / 16 == (n - 1) / 16 => p,
            _ => unsafe {
                let q = self.alloc(new);
                if !q.is_null() {
                    std::ptr::copy_nonoverlapping(p, q, l.size().min(n));
                    self.dealloc(p, l);
                }
                q
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces() {
        let at = |n| Layout::from_size_align(n, 8).unwrap();
        unsafe {
            let mut all: Vec<(*mut u8, usize)> = Vec::new();
            for n in 1..700 {
                let p = Pool.alloc(at(n));
                p.write_bytes(n as u8, n);
                all.push((p, n));
            }
            for (p, n) in &mut all {
                assert!((0..*n).all(|i| *p.add(i) == *n as u8));
                let q = Pool.realloc(*p, at(*n), *n * 2);
                assert!((0..*n).all(|i| *q.add(i) == *n as u8));
                (*p, *n) = (q, *n * 2);
            }
            // Freed by another thread, which leaves them behind when it ends.
            let sent: Vec<(usize, usize)> = all.iter().map(|x| (x.0 as usize, x.1)).collect();
            std::thread::spawn(move || sent.iter().for_each(|&(p, n)| Pool.dealloc(p as *mut u8, at(n)))).join().unwrap();
            // Three lists of the same size, each found again once.
            let many = move |n: usize| (0..n).map(|_| Pool.alloc(at(40)) as usize).collect::<Vec<_>>();
            for _ in 0..3 {
                std::thread::spawn(move || many(5000).iter().for_each(|&p| Pool.dealloc(p as *mut u8, at(40)))).join().unwrap();
            }
            let mut got = many(20000);
            let n = got.len();
            got.sort();
            got.dedup();
            assert_eq!(got.len(), n);
            let mut l = Lists::new();
            got.iter().take(3).for_each(|&p| l.add_one(2, p as *mut u8));
            l.add_whole(2, got[4] as *mut u8);
            *(got[4] as *mut *mut u8) = null_mut();
            assert_eq!([l.one(2), l.one(2), l.one(2), l.one(2), l.one(2)].map(|p| p as usize), [got[4], got[2], got[1], got[0], 0]);
            let p = Pool.alloc(at(16));
            assert!(!p.is_null() && p as usize % 16 == 0);
            Pool.dealloc(p, at(16));
        }
    }
}
