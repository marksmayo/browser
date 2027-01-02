//! `alert`, `confirm` and `prompt`: a script that asks the user something and waits for the answer.
//!
//! The page's thread is the one that waits, in the middle of the script, as the standard has it
//! (HTML, 8.8.1, "simple dialogs"). The window gets the question with a line to answer on, and goes
//! on as ever. It ends the waiting by answering or by letting go of that line: because the tab was
//! closed, or sent elsewhere. Then the script that waited is stopped, and no other of that page runs.
//!
//! Where there is no window with somebody before it nothing is asked and nothing waits: scripts are
//! answered as if the user had turned the dialog down.

use std::cell::RefCell;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};
use url::Url;

/// How much of a message is shown, and how long a text a page may fill in for the user, in characters.
const MOST: usize = 10_000;
const MOST_FILLED: usize = 2_000;
/// A dialog that comes so soon after the last one offers to be the last, and so does any after so many.
const SOON: Duration = Duration::from_secs(3);
const MANY: u32 = 3;
/// How many seconds a script may go on that still asks when the user will have no more of it.
const HUSHED: u64 = 5;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Alert,
    Confirm,
    Prompt,
}

/// What a page would have the user asked.
pub struct Ask {
    pub kind: Kind,
    /// The address of the page, and whether it is a frame of it that asks.
    pub from: Url,
    pub framed: bool,
    pub message: String,
    /// What the field of a `prompt` holds to begin with.
    pub value: String,
    /// The user can have this be the last of the page's dialogs.
    pub stops: bool,
    /// The load that brought the page.
    pub load: u64,
    /// Where the answer goes. Dropped without one, the page is being left.
    pub answer: Sender<Answer>,
}

pub struct Answer {
    /// OK was pressed, not Cancel; and what was in the field.
    pub yes: bool,
    pub text: String,
    /// The page is to ask nothing more.
    pub stop: bool,
}

/// What a script hears.
#[derive(PartialEq, Debug)]
pub enum Said {
    /// There is nobody to ask.
    Nobody,
    No,
    Yes(String),
    /// The page is being left: the script is to end.
    Left,
}

#[derive(Default)]
struct State {
    /// The way to the window.
    tell: Option<Box<dyn Fn(Ask)>>,
    load: u64,
    /// The page keeps running, in a window.
    live: bool,
    left: bool,
    /// The user will have no more of this page's dialogs.
    stopped: bool,
    shown: u32,
    last: Option<Instant>,
    /// When a script last asked in vain.
    hushed: Option<Instant>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

fn state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// The page of this thread has a window, which is asked so.
pub fn reach(tell: impl Fn(Ask) + 'static) {
    state(|s| s.tell = Some(Box::new(tell)));
}

/// The window's load of this number is taken in hand; whatever page there is by the end of it is the one on show.
pub fn load(id: u64) {
    state(|s| (s.load, s.left) = (id, false));
}

/// A new page, which keeps running or not.
pub fn new_page(live: bool) {
    state(|s| (s.live, s.stopped, s.shown, s.last, s.hushed) = (live, false, 0, None, None));
}

/// Is the page of this thread being left, with a dialog of it still unanswered? Its scripts are to end.
pub fn left() -> bool {
    state(|s| s.left)
}

/// May a script begun at `begun` go on, if one may run for so many seconds without a pause? To wait
/// for the user is a pause.
pub fn may_run(begun: Instant, patience: u64) -> bool {
    state(|s| {
        let most = if s.hushed.is_some_and(|h| h >= begun) { HUSHED.min(patience) } else { patience };
        !s.left && s.last.map_or(begun, |l| l.max(begun)).elapsed().as_secs() < most
    })
}

/// Since when a script begun at `begun` has been running, without the time it waited for the user.
pub fn awake(begun: Instant) -> Instant {
    state(|s| s.last.map_or(begun, |l| l.max(begun)))
}

/// Text in lines, all of them ended alike, and no longer than `most` characters.
fn plain(text: &str, most: usize) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    match text.char_indices().nth(most) {
        Some((i, _)) => format!("{}…", &text[..i]),
        None => text,
    }
}

/// Ask the user, and wait for the answer.
pub fn ask(kind: Kind, from: Url, framed: bool, message: &str, value: &str) -> Said {
    let (answer, heard) = channel();
    let asked = state(|s| {
        if s.left {
            return Some(Said::Left);
        }
        let Some(tell) = s.tell.as_ref().filter(|_| s.live) else { return Some(Said::Nobody) };
        if s.stopped {
            s.hushed = Some(Instant::now());
            return Some(Said::No);
        }
        let stops = s.shown >= MANY || s.last.is_some_and(|l| l.elapsed() < SOON);
        let value = value.chars().filter(|c| !matches!(c, '\r' | '\n')).take(MOST_FILLED).collect();
        tell(Ask { kind, from, framed, message: plain(message, MOST), value, stops, load: s.load, answer });
        s.shown += 1;
        None
    });
    if let Some(said) = asked {
        return said;
    }
    let got = heard.recv();
    state(|s| {
        s.last = Some(Instant::now());
        match got {
            Err(_) => {
                s.left = true;
                Said::Left
            }
            Ok(a) => {
                s.stopped |= a.stop;
                if a.yes { Said::Yes(a.text) } else { Said::No }
            }
        }
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn here() -> Url {
        Url::parse("https://a.example/").unwrap()
    }

    pub fn answered(yes: bool, text: &str, stop: bool) -> impl Fn(Ask) + 'static {
        let text = text.to_string();
        move |ask| drop(ask.answer.send(Answer { yes, text: text.clone(), stop }))
    }

    #[test]
    fn nobody_is_asked_where_there_is_no_window() {
        assert_eq!(ask(Kind::Confirm, here(), false, "?", ""), Said::Nobody);
        // Nor for a page that is only drawn once.
        reach(|_| panic!("asked"));
        new_page(false);
        assert_eq!(ask(Kind::Alert, here(), false, "!", ""), Said::Nobody);
    }

    #[test]
    fn a_page_asks_no_more_once_the_user_has_had_enough() {
        new_page(true);
        reach(answered(true, "x", false));
        assert_eq!(ask(Kind::Prompt, here(), false, "", ""), Said::Yes("x".into()));
        reach(|a| {
            assert!(a.stops, "the second comes right after the first");
            let _ = a.answer.send(Answer { yes: true, text: String::new(), stop: true });
        });
        assert_eq!(ask(Kind::Confirm, here(), false, "", ""), Said::Yes(String::new()));
        reach(|_| panic!("asked"));
        let long_ago = Instant::now() - Duration::from_secs(20);
        assert_eq!(ask(Kind::Confirm, here(), false, "", ""), Said::No);
        // A script that asks on and on is out of time sooner than another; waiting for the user does not count.
        assert!(may_run(long_ago, 60));
        state(|s| s.last = Some(Instant::now() - Duration::from_secs(6)));
        assert!(!may_run(long_ago, 60) && may_run(Instant::now(), 60));
        // The next page is another matter, and its first dialog makes no such offer.
        new_page(true);
        reach(|a| assert!(!a.stops));
        // That one was let go of unanswered: the page is being left, until another load.
        assert_eq!(ask(Kind::Alert, here(), false, "", ""), Said::Left);
        reach(|_| panic!("asked"));
        assert!(left() && ask(Kind::Alert, here(), false, "", "") == Said::Left);
        load(2);
        assert!(!left());
    }

    #[test]
    fn messages_are_cut_to_what_can_be_read() {
        assert_eq!(plain("a\r\nb\rc\nd", 100), "a\nb\nc\nd");
        assert_eq!(plain("äöü", 2), "äö…");
        assert_eq!(plain("äöü", 3), "äöü");
        new_page(true);
        reach(|a| {
            assert_eq!(a.value, "onetwo");
            let _ = a.answer.send(Answer { yes: false, text: a.value, stop: false });
        });
        assert_eq!(ask(Kind::Prompt, here(), false, "", "one\r\ntwo"), Said::No);
    }
}
