//! What is kept of a page besides its address, so that it can be come back to as it was left: the
//! state its scripts gave the place in the list of places (`history.state`), how far it was
//! scrolled, and what was typed into its forms. This is the page's end of it, on the page's
//! thread; the window's is in `shell::session`.
//!
//! What is typed is kept only where it is no secret: never a password or the number of a card,
//! nor anything in a field or a form that asks not to be filled in again (`autocomplete=off`).

use crate::dom::{Dom, Element, NodeData, NodeId};
use crate::font::Fonts;
use crate::forms;
use crate::map::HashMap;
use crate::net::Net;
use crate::page::Page;
use std::cell::RefCell;
use std::time::{Duration, Instant};
use url::Url;

/// A state longer than this is not kept, nor a field, nor more than so much of all the fields.
const MOST_STATE: usize = 1 << 20;
const MOST_FIELD: usize = 64 << 10;
const MOST_FORM: usize = 256 << 10;
/// For how long a page that is still growing is scrolled on to where it was, and its late fields are filled.
const PATIENCE: Duration = Duration::from_secs(6);

/// The fields of a page that were changed: what tells each from the others, and what it holds.
pub type Form = Vec<(String, String)>;

/// Something a script did to the list of places the tab has been to.
#[derive(Clone, Debug, PartialEq)]
pub enum Move {
    /// A new place, for the same document, or another in place of the one it is at.
    Here { push: bool, url: Url, state: Option<String>, manual: bool },
    /// It went so many places back or on, among those of the same document.
    By(i32),
    /// It was asked to, and has no such place: the page there is to be loaded.
    Lost(i32),
}

/// How a page that is loaded again is to be found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Resume {
    /// The load this is for.
    pub id: u64,
    pub scroll: Option<f32>,
    pub state: Option<String>,
    pub manual: bool,
    pub form: Form,
}

thread_local! {
    /// The state of the place whose page is about to be built, and whether its scripts see to the scrolling.
    static COMING: RefCell<Option<(Option<String>, bool)>> = const { RefCell::new(None) };
    static MOVES: RefCell<Vec<Move>> = const { RefCell::new(Vec::new()) };
    /// The address the page had before its scripts began.
    static FIRST: RefCell<Option<Url>> = const { RefCell::new(None) };
}

/// A page is about to be built for a load: what the one before it said of its places is over.
pub fn arriving(with: Option<&Resume>) {
    COMING.set(with.map(|r| (r.state.clone(), r.manual)));
    MOVES.with(|m| m.borrow_mut().clear());
}

/// The address of the place a page was loaded at, if its scripts have made others while it was being built.
pub fn loaded_at() -> Option<Url> {
    MOVES.with(|m| match m.borrow().first()? {
        Move::Here { push: false, url, .. } => Some(url.clone()),
        _ => FIRST.with(|f| f.borrow().clone()),
    })
}

/// What the page's scripts find in `history.state` to begin with, as JSON, and whether they see to the scrolling.
pub fn found(url: &Url) -> (Option<String>, bool) {
    FIRST.set(Some(url.clone()));
    COMING.take().unwrap_or_default()
}

/// A script moved about in its places: what `__entry` was told.
pub fn moved(how: i32, by: i32, state: Option<String>, url: &Url, manual: bool) {
    let state = state.filter(|s| s.len() <= MOST_STATE);
    let m = match how {
        0 | 1 => Move::Here { push: how == 0, url: url.clone(), state, manual },
        2 => Move::By(by),
        _ => Move::Lost(by),
    };
    MOVES.with(|all| {
        let mut all = all.borrow_mut();
        // A page that puts one state in place of another over and over is told of once.
        if let (Some(Move::Here { push: was, .. }), Move::Here { push: false, url, state, manual }) = (all.last(), &m) {
            let push = *was;
            all.pop();
            all.push(Move::Here { push, url: url.clone(), state: state.clone(), manual: *manual });
            return;
        }
        all.push(m);
    });
}

pub fn moves() -> Vec<Move> {
    MOVES.with(|m| std::mem::take(&mut *m.borrow_mut()))
}

// ---------------------------------------------------------------- forms

/// Do these digits add up as those on a card do?
fn card(text: &str) -> bool {
    let digits: Vec<u32> = text.chars().filter(|c| !matches!(c, ' ' | '-')).map(|c| c.to_digit(10).unwrap_or(99)).collect();
    let sum = || digits.iter().rev().enumerate().map(|(i, &d)| if i % 2 == 0 { d } else if d > 4 { d * 2 - 9 } else { d * 2 }).sum::<u32>();
    (13..=19).contains(&digits.len()) && digits.iter().all(|&d| d < 10) && sum() % 10 == 0
}

/// Is what is typed here not to be written down?
fn secret(dom: &Dom, n: NodeId, e: &Element, value: &str) -> bool {
    let off = |e: &Element| e.attr("autocomplete").is_some_and(|a| a.trim().eq_ignore_ascii_case("off"));
    if off(e) || forms::owner(dom, n).and_then(|f| dom.element(f)).is_some_and(off) {
        return true;
    }
    if e.attr("autocomplete").is_some_and(|a| a.to_ascii_lowercase().split_whitespace().any(|w| w.starts_with("cc-") || w.ends_with("password") || w == "one-time-code")) {
        return true;
    }
    // Fields are often named for what they take and say no more about it.
    let named = ["name", "id"].into_iter().filter_map(|a| e.attr(a)).any(|a| {
        let a: String = a.to_ascii_lowercase().chars().filter(char::is_ascii_alphanumeric).collect();
        ["cardnum", "ccnum", "cardno", "creditcard", "cvv", "cvc", "csc", "securitycode", "passw", "passcode"].iter().any(|w| a.contains(w))
    });
    named || card(value)
}

/// The controls whose contents may be kept, each with what tells it from the others: its kind,
/// its name, and how many alike came before it.
fn controls(dom: &Dom) -> Vec<(String, NodeId)> {
    let mut seen: HashMap<String, usize> = HashMap::default();
    let mut out = Vec::new();
    for n in dom.descendants(Dom::ROOT) {
        let Some(e) = dom.element(n).filter(|e| matches!(e.tag.as_str(), "input" | "textarea" | "select")) else { continue };
        let kind = if e.tag == "input" { forms::input_type(e) } else { e.tag.clone() };
        if matches!(kind.as_str(), "password" | "hidden" | "file" | "submit" | "image" | "reset" | "button") {
            continue;
        }
        let name = e.attr("name").filter(|n| !n.is_empty()).or(e.attr("id")).unwrap_or("");
        let key = format!("{kind} {name}");
        let nth = seen.entry(key.clone()).or_insert(0);
        out.push((format!("{key} {nth}"), n));
        *nth += 1;
    }
    out
}

/// What a control holds, if that is not what the page gave it to begin with.
fn held(dom: &Dom, n: NodeId) -> Option<String> {
    let e = dom.element(n)?;
    if e.tag == "select" {
        let options = forms::options(dom, n);
        let on = |o: &NodeId| dom.element(*o).is_some_and(|e| e.checked == Some(true));
        let changed = options.iter().any(|&o| dom.element(o).is_some_and(|e| e.checked.is_some_and(|c| c != e.attr("selected").is_some())));
        return changed.then(|| options.iter().enumerate().filter(|(_, o)| on(o)).map(|(i, _)| i.to_string()).collect::<Vec<_>>().join(","));
    }
    if e.tag == "input" && matches!(forms::input_type(e).as_str(), "checkbox" | "radio") {
        return e.checked.filter(|&c| c != e.attr("checked").is_some()).map(|c| if c { "1" } else { "0" }.to_string());
    }
    let now = dom.values.get(&n)?;
    let first = if e.tag == "input" { e.attr("value").unwrap_or("").to_string() } else { dom.text_content(n) };
    (*now != first).then(|| now.clone())
}

/// What was typed into the page's forms and may be written down.
pub fn form(dom: &Dom) -> Form {
    let mut out = Form::new();
    let mut size = 0;
    for (key, n) in controls(dom) {
        let (Some(value), Some(e)) = (held(dom, n), dom.element(n)) else { continue };
        if value.len() > MOST_FIELD || size + value.len() > MOST_FORM || secret(dom, n, e, &value) {
            continue;
        }
        size += value.len() + key.len();
        out.push((key, value));
    }
    out
}

impl Page {
    /// Put back what was typed into the page's forms. Answers what there is no field for, or not yet.
    pub fn refill(&mut self, net: &mut Net, fonts: &mut Fonts, form: Form) -> Form {
        let (_, vw, vh) = self.view;
        let fields: HashMap<String, NodeId> = controls(&self.dom).into_iter().collect();
        let mut left = Form::new();
        for (key, value) in form {
            let Some(&n) = fields.get(&key) else {
                left.push((key, value));
                continue;
            };
            if held(&self.dom, n).as_ref() == Some(&value) || self.dom.element(n).is_none() {
                continue;
            }
            let Some(e) = self.dom.element(n) else { continue };
            let mut changed = vec![n];
            if e.tag == "select" {
                let on: Vec<usize> = value.split(',').filter_map(|i| i.parse().ok()).collect();
                let options = forms::options(&self.dom, n);
                for (i, o) in options.into_iter().enumerate() {
                    self.tick(o, on.contains(&i));
                    changed.push(o);
                }
            } else if matches!(forms::input_type(e).as_str(), "checkbox" | "radio") && e.tag == "input" {
                self.tick(n, value == "1");
            } else {
                self.dom.values.insert(n, value);
            }
            let mut up = self.dom.up(n);
            while let Some(k) = up {
                changed.push(k);
                up = self.dom.up(k);
            }
            changed.sort_unstable();
            self.restyle_states(&changed);
            self.root = None;
            self.repaint = true;
            // Scripts that keep a copy of what the field holds hear of it as if it were typed.
            self.deliver(net, fonts, "input", Some(n), (0.0, 0.0), "", vw, vh);
            self.deliver(net, fonts, "change", Some(n), (0.0, 0.0), "", vw, vh);
        }
        left
    }

    fn tick(&mut self, n: NodeId, on: bool) {
        if let NodeData::Element(e) = &mut self.dom.nodes[n].data {
            e.checked = Some(on);
        }
    }
}

// ---------------------------------------------------------------- the page's thread

/// What a tab's page thread keeps for all this.
#[derive(Default)]
pub struct Keeper {
    /// The load of the page on show; 0 for one that is not kept (the article of a page by itself).
    pub id: u64,
    /// What the next load is to bring back.
    pub next: Option<Resume>,
    /// What of it is still to be done, until when.
    want: Option<(Resume, Instant)>,
    /// When to look at what was typed.
    due: Option<Instant>,
    told: Form,
}

impl Keeper {
    /// What the load with this number is to bring back, if it is one that comes back to a place.
    pub fn take(&mut self, id: u64) -> Option<Resume> {
        self.want = None;
        self.next.take().filter(|r| r.id == id)
    }

    /// The page for a load is there.
    pub fn built(&mut self, id: u64, page: &mut Page, resume: Option<Resume>) {
        (self.id, self.due) = (id, None);
        self.told.clear();
        if let Some(r) = resume {
            if r.scroll.is_some() {
                // Where the page was left comes before what its address names.
                page.pending_scroll = None;
            }
            self.want = Some((r, Instant::now() + PATIENCE));
        }
    }

    /// The user did something to the page: what is in its forms is looked at in a while.
    pub fn touched(&mut self) {
        if self.id != 0 {
            self.due.get_or_insert_with(|| Instant::now() + Duration::from_millis(600));
        }
    }

    /// The user scrolled, or otherwise took the page in hand: it is not moved under them.
    pub fn let_go(&mut self) {
        if let Some((r, _)) = &mut self.want {
            r.scroll = None;
        }
    }

    /// Is a page still being put back as it was?
    pub fn busy(&self) -> bool {
        self.want.is_some()
    }

    /// Go on putting the page back as it was. Answers where it is to be scrolled to, if that has changed.
    pub fn put_back(&mut self, page: &mut Page, net: &mut Net, fonts: &mut Fonts, view: (f32, f32, f32)) -> Option<f32> {
        let (r, until) = self.want.as_mut()?;
        if !r.form.is_empty() {
            r.form = page.refill(net, fonts, std::mem::take(&mut r.form));
            self.told = form(&page.dom);
        }
        let mut to = None;
        if let Some(y) = r.scroll {
            page.layout(net, fonts, view.1, view.2);
            let can = y.min((page.height - view.2).max(0.0));
            if (can - view.0).abs() > 0.5 {
                to = Some(can);
            }
            if can > y - 0.5 {
                r.scroll = None;
            }
        }
        if (r.scroll.is_none() && r.form.is_empty()) || Instant::now() > *until {
            self.want = None;
        }
        to
    }

    /// What is in the forms, if it is time to look and it has changed, with the load of its page.
    /// `leaving`: the page is about to go, so now or never.
    pub fn look(&mut self, page: Option<&Page>, leaving: bool) -> Option<(u64, Form)> {
        let due = self.due?;
        if !leaving && Instant::now() < due {
            return None;
        }
        self.due = None;
        let page = page?;
        // What an input method is still putting together is no part of the form yet.
        if page.input.composing.is_some() {
            self.due = Some(Instant::now() + Duration::from_secs(1));
            return None;
        }
        let now = form(&page.dom);
        if now == self.told {
            return None;
        }
        self.told = now.clone();
        Some((self.id, now))
    }

    /// How long the thread may sleep at most.
    pub fn wait(&self) -> Option<Duration> {
        let due = self.due.map(|d| d.saturating_duration_since(Instant::now()).max(Duration::from_millis(1)));
        let want = self.want.as_ref().map(|_| Duration::from_millis(150));
        due.into_iter().chain(want).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(html: &str) -> (Page, Net, Fonts) {
        let (mut net, mut fonts) = (Net::default(), Fonts::new());
        let page = Page::build(&Url::parse("about:blank").unwrap(), html, &mut net, &mut fonts, 800.0, 600.0, true);
        (page, net, fonts)
    }

    fn of(page: &Page, id: &str) -> NodeId {
        page.dom.descendants(Dom::ROOT).into_iter().find(|&n| page.dom.element(n).is_some_and(|e| e.attr("id") == Some(id))).unwrap()
    }

    /// Type this into every field there is.
    fn fill(page: &mut Page, text: &str) {
        for (_, n) in controls(&page.dom) {
            page.dom.values.insert(n, text.into());
        }
    }

    fn keys(page: &Page) -> Vec<String> {
        form(&page.dom).into_iter().map(|(k, _)| k).collect()
    }

    #[test]
    fn secrets_are_not_written_down() {
        let (mut p, ..) = page(
            "<input name=a><input name=a><textarea name=b></textarea><input type=password name=p><input type=hidden name=h>
             <input name=c autocomplete=off><input name=d autocomplete='section-x cc-number'><input name=e autocomplete=one-time-code>
             <input name=f autocomplete=current-password><input name=card_number><input id=CVV><form autocomplete=OFF><input name=g></form>",
        );
        assert!(form(&p.dom).is_empty(), "nothing was typed yet");
        fill(&mut p, "words");
        assert_eq!(keys(&p), ["text a 0", "text a 1", "textarea b 0"]);
        // What adds up as a card's number is one, whatever the field is called.
        for number in ["4111 1111 1111 1111", "378282246310005", "5555-5555-5555-4444"] {
            fill(&mut p, number);
            assert!(form(&p.dom).is_empty(), "{number}");
        }
        fill(&mut p, "4111 1111 1111 1112");
        assert_eq!(keys(&p).len(), 3);
        fill(&mut p, &"x".repeat(MOST_FIELD + 1));
        assert!(form(&p.dom).is_empty(), "too much to keep");
        fill(&mut p, "");
        assert!(form(&p.dom).is_empty(), "empty again, as it was");
    }

    const KINDS: &str = "<input id=t value=first><input type=checkbox id=c><input type=checkbox id=d checked>
        <input type=radio name=r id=r1 checked><input type=radio name=r id=r2>
        <select id=s><option>1<option>2<option>3</select><textarea id=a>was</textarea><p id=said></p>
        <script>document.addEventListener('input', e => said.textContent += e.target.id + ' ')</script>";

    #[test]
    fn what_was_typed_is_put_back() {
        let (mut p, ..) = page(KINDS);
        assert!(form(&p.dom).is_empty());
        let (t, a) = (of(&p, "t"), of(&p, "a"));
        p.dom.values.insert(t, "second".into());
        p.dom.values.insert(a, "one\ntwo".into());
        for (id, on) in [("c", true), ("d", false), ("r1", false), ("r2", true)] {
            let n = of(&p, id);
            p.tick(n, on);
        }
        let options = forms::options(&p.dom, of(&p, "s"));
        for (i, o) in options.into_iter().enumerate() {
            p.tick(o, i == 2);
        }
        let mut kept = form(&p.dom);
        assert_eq!(kept.len(), 7, "{kept:?}");

        let (mut q, mut net, mut fonts) = page(KINDS);
        kept.push(("text later 0".into(), "x".into()));
        let left = q.refill(&mut net, &mut fonts, kept.clone());
        assert_eq!(left, [("text later 0".to_string(), "x".to_string())], "a field that is not there yet is waited for");
        kept.pop();
        assert_eq!(form(&q.dom), kept);
        let said = q.dom.text_content(of(&q, "said"));
        assert!(said.contains("t ") && said.contains("s ") && said.contains("a "), "{said}");
    }

    #[test]
    fn a_page_is_put_back_as_it_grows() {
        let (mut p, mut net, mut fonts) = page("<input id=t><div style='height:1000px'></div>");
        let mut k = Keeper { next: Some(Resume { id: 4, scroll: Some(300.0), form: vec![("text t 0".into(), "x".into())], ..Resume::default() }), ..Keeper::default() };
        assert_eq!(k.take(3), None, "that was for another load");
        k.next = Some(Resume { id: 4, scroll: Some(300.0), form: vec![("text t 0".into(), "x".into())], ..Resume::default() });
        let r = k.take(4);
        k.built(4, &mut p, r);
        assert!(k.busy() && k.wait().is_some());
        assert_eq!(k.put_back(&mut p, &mut net, &mut fonts, (0.0, 800.0, 600.0)), Some(300.0));
        assert!(!k.busy() && k.wait().is_none());
        // What was put back is no news; what is typed after is.
        k.touched();
        assert_eq!(k.look(Some(&p), false), None, "not at once");
        assert_eq!(k.look(Some(&p), true), None);
        let t = of(&p, "t");
        p.dom.values.insert(t, "xy".into());
        k.touched();
        assert_eq!(k.look(Some(&p), true), Some((4, vec![("text t 0".into(), "xy".into())])));

        // It goes as far as the page does, and stops when the user scrolls.
        k.built(5, &mut p, Some(Resume { id: 5, scroll: Some(9000.0), ..Resume::default() }));
        let to = k.put_back(&mut p, &mut net, &mut fonts, (0.0, 800.0, 600.0)).unwrap();
        assert!((400.0..600.0).contains(&to), "{to}");
        assert!(k.busy());
        k.let_go();
        assert_eq!(k.put_back(&mut p, &mut net, &mut fonts, (0.0, 800.0, 600.0)), None);
        assert!(!k.busy());
    }

    #[test]
    fn moves_are_told_once() {
        let u = Url::parse("https://a.example/").unwrap();
        arriving(Some(&Resume { state: Some("1".into()), manual: true, ..Resume::default() }));
        let first = Url::parse("https://a.example/first").unwrap();
        assert_eq!(found(&first), (Some("1".into()), true));
        assert_eq!(found(&first), (None, false));
        assert_eq!(loaded_at(), None);
        moved(0, 0, Some("2".into()), &u, false);
        moved(1, 0, Some("3".into()), &u, true);
        moved(1, 0, Some("x".repeat(MOST_STATE + 1)), &u, true);
        moved(2, -1, None, &u, false);
        moved(3, -2, None, &u, false);
        assert_eq!(loaded_at(), Some(first));
        let here = Move::Here { push: true, url: u.clone(), state: None, manual: true };
        assert_eq!(moves(), [here, Move::By(-1), Move::Lost(-2)]);
        assert!(moves().is_empty());
        moved(1, 0, None, &u, false);
        assert_eq!(loaded_at(), Some(u));
    }
}
