//! The microphone, as a page gets at it: the user is asked, each page anew, and a sign shows for
//! as long as it is on (src/shell/apps.rs). Nothing here opens it without a yes.

use super::device;
use std::cell::{Cell, RefCell};
use std::sync::OnceLock;
use std::sync::atomic::Ordering::Relaxed;

/// What the user said to this page.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Leave {
    /// Nobody was asked yet.
    Unasked,
    Asking,
    Yes,
    No,
}

/// Somebody who waits for the answer: a number, and which device.
pub type Waiting = (u32, String);

thread_local! {
    static LEAVE: Cell<Leave> = const { Cell::new(Leave::Unasked) };
    static WAITING: RefCell<Vec<Waiting>> = const { RefCell::new(Vec::new()) };
    /// The window is to ask.
    static ASK: Cell<bool> = const { Cell::new(false) };
    /// How many are on, and whether the window was told that any are.
    static ON: Cell<(usize, bool)> = const { Cell::new((0, false)) };
}

pub fn leave() -> Leave {
    // A page that is held apart from its origin is not to have any, whatever it is given: nobody could say who
    // asks. A made-up one harms nobody, if there is nobody to ask.
    if crate::sandbox::opaque() || !crate::policy::allows(0, "microphone") {
        Leave::No
    } else if device::made_up() && !device::WINDOW.load(Relaxed) {
        Leave::Yes
    } else {
        LEAVE.get()
    }
}

/// Have the user asked. Without a window there is nobody to ask.
pub fn ask(w: Waiting) -> Leave {
    let now = leave();
    if matches!(now, Leave::Yes | Leave::No) {
        return now;
    }
    if !device::WINDOW.load(Relaxed) {
        return Leave::No;
    }
    WAITING.with(|l| l.borrow_mut().push(w));
    if now == Leave::Unasked {
        LEAVE.set(Leave::Asking);
        ASK.set(true);
    }
    Leave::Asking
}

/// Is the window to ask now? Once for each question.
pub fn wanted() -> bool {
    ASK.take()
}

/// The user answered: those who waited.
pub fn answered(yes: bool) -> Vec<Waiting> {
    if LEAVE.get() != Leave::Asking {
        return Vec::new();
    }
    LEAVE.set(if yes { Leave::Yes } else { Leave::No });
    WAITING.with(|l| std::mem::take(&mut *l.borrow_mut()))
}

pub fn count(more: isize) {
    let (n, told) = ON.get();
    ON.set((n.saturating_add_signed(more), told));
}

/// Whether the microphone is on, here or in a frame of another origin, if that changed since this was last asked.
pub fn turned() -> Option<bool> {
    let (n, told) = ON.get();
    let on = n > 0 || crate::apart::listening();
    ON.set((n, on));
    (told != on).then_some(on)
}

/// A new page, which has been told nothing.
pub fn forget() {
    LEAVE.set(Leave::Unasked);
    WAITING.with(|l| l.borrow_mut().clear());
    ASK.set(false);
}

/// What a page knows a device by: another name for each site, and each time the browser runs.
pub fn alias(id: &str, origin: &str) -> String {
    static SALT: OnceLock<[u8; 32]> = OnceLock::new();
    let salt = SALT.get_or_init(|| {
        let mut b = [0; 32];
        let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut b);
        b
    });
    let mut c = ring::digest::Context::new(&ring::digest::SHA256);
    for part in [&salt[..], origin.as_bytes(), b"\0", id.as_bytes()] {
        c.update(part);
    }
    c.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// The device a page means.
pub fn meant(alias_: &str, origin: &str, inputs: bool) -> Option<String> {
    if alias_.is_empty() || alias_ == "default" {
        return Some(String::new());
    }
    device::devices(inputs).into_iter().find(|d| alias(&d.id, origin) == alias_).map(|d| d.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_listens_without_a_yes() {
        // There is no window here, and so nobody to ask.
        assert_eq!(ask((1, String::new())), Leave::No);
        assert!(!wanted() && answered(true).is_empty(), "nobody asked, so nobody answered");
        LEAVE.set(Leave::Asking);
        WAITING.with(|l| l.borrow_mut().push((7, "x".into())));
        assert_eq!(answered(false), [(7, "x".to_string())]);
        assert_eq!((leave(), ask((8, String::new()))), (Leave::No, Leave::No));
        forget();
        assert_eq!(leave(), Leave::Unasked);
    }

    #[test]
    fn the_window_hears_of_it_once() {
        assert_eq!(turned(), None);
        count(1);
        count(1);
        assert_eq!((turned(), turned()), (Some(true), None));
        count(-2);
        assert_eq!(turned(), Some(false));
    }

    #[test]
    fn sites_know_devices_by_names_of_their_own() {
        let (a, b) = (alias("mic", "https://a.test"), alias("mic", "https://b.test"));
        assert!(a != b && a == alias("mic", "https://a.test") && a.len() == 64);
        assert_eq!((meant("", "", true), meant(&a, "https://a.test", true)), (Some(String::new()), None));
    }
}
