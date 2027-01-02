//! Sound: the graphs of Web Audio (`graph`, and the nodes in the files next to it), the threads
//! that work them out (`engine`), the devices they are heard on (`device`) and the reading of files
//! (`decode`). `page` is what the scripts of a page ask for (see audio.js), and `worklet` where
//! their processors run.

pub mod analysis;
pub mod decode;
pub mod device;
pub mod dynamics;
pub mod engine;
pub mod fft;
pub mod graph;
pub mod media;
pub mod mic;
pub mod nodes;
pub mod param;
pub mod resample;
pub mod room;
pub mod sources;
pub mod space;
pub mod wave;
#[cfg(test)]
mod pages;
#[cfg(test)]
mod tests;

use std::cell::Cell;

thread_local! {
    /// What this page waits for, such as the end of a rendering, and how many of its contexts play.
    static WORK: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

thread_local! {
    /// The user has done something in this page.
    static ACTED: Cell<bool> = const { Cell::new(false) };
}
pub fn acted() {
    ACTED.set(true);
}
/// May the page make a noise? Only once the user has done something there, or in the page around it if that
/// hands this on.
pub fn allowed() -> bool {
    ACTED.get() || (crate::apart::framed() && crate::apart::acted_around() && crate::policy::allows(0, "autoplay")) || std::env::var_os("SWISH_AUTOPLAY").is_some()
}

pub fn owed() -> bool {
    WORK.get().0 > 0
}
pub fn playing() -> bool {
    WORK.get().1 > 0
}
pub fn owe(more: isize) {
    let (o, p) = WORK.get();
    WORK.set((o.saturating_add_signed(more), p));
}
pub fn play(more: isize) {
    let (o, p) = WORK.get();
    WORK.set((o, p.saturating_add_signed(more)));
}
/// A new page: what the old one waited for does not count.
pub fn forget() {
    ACTED.set(false);
    mic::forget();
    WORK.set((0, 0));
}
