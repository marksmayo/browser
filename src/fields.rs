//! Typing into the field of a date or a time, one part after the other (see `dates`).
//!
//! As in Chrome every key that changes the value says so at once, with `input` and `change`; while
//! a part is missing, or there is no such day, the field has no value.

use crate::dates::{self, Part, Parts};
use crate::dom::{Dom, NodeId};
use crate::font::Fonts;
use crate::forms;
use crate::interact::{ALT, CTRL, SHIFT};
use crate::layout::{self, LBox};
use crate::net::Net;
use crate::page::Page;

/// Show which part of the focused field is in hand, as text that is selected.
pub(crate) fn mark(root: &mut LBox, dom: &Dom, fonts: &mut Fonts) {
    let Some(n) = dom.ui.focus.filter(|&n| dates::kind_of(dom, n).is_some()) else { return };
    let (text, parts) = dates::shown(dom, n);
    if let Some(&(_, from, to)) = parts.get(dom.ui.part) {
        layout::place_caret(root, n, &text, to, from, &mut (0.0, 0.0), fonts);
    }
}

impl Page {
    /// The field of a date that has the focus.
    pub(crate) fn dated(&self) -> Option<NodeId> {
        self.dom.ui.focus.filter(|&n| dates::kind_of(&self.dom, n).is_some())
    }

    /// Take another part in hand.
    fn take_part(&mut self, part: usize) {
        if self.dom.ui.part != part {
            self.dom.ui.part = part;
            self.root = None;
            self.repaint = true;
        }
        self.input.typing.clear();
    }

    /// The Tab key goes from part to part, and to the button at the end. False if it leaves the field.
    pub(crate) fn tab_part(&mut self, back: bool) -> bool {
        let Some(n) = self.dated() else { return false };
        let (now, last) = (self.dom.ui.part, self.last_part(n));
        if if back { now == 0 } else { now >= last } {
            return false;
        }
        self.dom.ui.ring = true;
        self.take_part(if back { now - 1 } else { now + 1 });
        true
    }

    /// The button of a field counts as the part after the last, unless the page did away with it.
    fn last_part(&self, n: NodeId) -> usize {
        let bare = self.laid(self.dom.top(n)).and_then(|(r, _)| layout::box_of(r, n)).is_some_and(|b| b.opener.is_none());
        dates::shown(&self.dom, n).1.len() - usize::from(bare)
    }

    /// The focus came to a field backwards: to its end.
    pub(crate) fn enter_last_part(&mut self) {
        if let Some(n) = self.dated() {
            let last = self.last_part(n);
            self.take_part(last);
        }
    }

    /// The field of a date was pressed: its button opens the picker, and a part is taken in hand.
    pub(crate) fn press_part(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId, x: f32, y: f32) {
        self.sync(net, fonts);
        let doc = self.dom.top(n);
        let (Some((root, _)), Some((x, y))) = (self.laid(doc), self.within(doc, x, y)) else { return };
        let Some(b) = layout::box_of(root, n) else { return };
        if b.opener.is_some() && x >= b.x + b.w - layout::OPENER {
            self.open_picker(net, fonts, n);
            return;
        }
        let (text, parts) = dates::shown(&self.dom, n);
        let Some(at) = self.laid_mut(doc).and_then(|r| layout::caret_at(r, n, &text, x, y, fonts)) else { return };
        let away = |p: &(Part, usize, usize)| p.1.saturating_sub(at).max(at.saturating_sub(p.2));
        if let Some(i) = (0..parts.len()).min_by_key(|&i| away(&parts[i])) {
            self.take_part(i);
        }
    }

    /// A key pressed in the field of a date. Answers whether it was of use.
    pub(crate) fn part_key(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId, name: &str, mods: u32) -> bool {
        if name == "F4" || (name == "ArrowDown" && mods & ALT != 0) {
            self.open_picker(net, fonts, n);
            return true;
        }
        if mods & (ALT | CTRL) != 0 {
            return false;
        }
        let parts = dates::shown(&self.dom, n).1;
        let now = self.dom.ui.part.min(parts.len());
        match name {
            "Enter" if now < parts.len() => {
                self.enter(net, fonts, n);
                return true;
            }
            " " | "Enter" if now == parts.len() => {
                self.open_picker(net, fonts, n);
                return true;
            }
            "ArrowLeft" => {
                self.take_part(now.saturating_sub(1));
                return true;
            }
            "ArrowRight" => {
                self.take_part((now + 1).min(parts.len() - 1).max(now));
                return true;
            }
            _ => {}
        }
        let Some(&(part, ..)) = parts.get(now) else { return false };
        let typed = name.chars().next().filter(|c| name.chars().count() == 1 && c.is_alphanumeric());
        if !matches!(name, "ArrowUp" | "ArrowDown" | "Backspace" | "Delete") && typed.is_none() {
            return false;
        }
        let Some((least, most, by)) = dates::range(&self.dom, n, part).filter(|_| self.writable(n)) else { return true };
        let mut held = dates::parts(&self.dom, n);
        match (name, typed) {
            ("Backspace" | "Delete", _) => {
                self.input.typing.clear();
                held.set(part, None);
            }
            ("ArrowUp" | "ArrowDown", _) => {
                self.input.typing.clear();
                step(&mut held, part, (least, most, by), name == "ArrowUp", self.dom.element(n).map(|e| ["min", "max"].map(|a| e.attr(a).is_some())).unwrap_or_default());
            }
            (_, Some(c)) => {
                let Some(on) = self.type_in(&mut held, part, c, (least, most)) else { return true };
                self.set_parts(net, fonts, n, held);
                // A full part hands on to the next; the script may have moved the focus meanwhile.
                if on && self.dom.ui.focus == Some(n) && now + 1 < parts.len() {
                    self.take_part(now + 1);
                }
                return true;
            }
            _ => {}
        }
        self.set_parts(net, fonts, n, held);
        true
    }

    /// A letter or digit for a part. Answers whether the part can take no more, or nothing if it has no use for it.
    fn type_in(&mut self, held: &mut Parts, part: Part, c: char, (least, most): (u32, u32)) -> Option<bool> {
        let ways = dates::ways();
        let typing = &mut self.input.typing;
        match part {
            Part::Half => {
                let begins = |s: &str| s.chars().next().is_some_and(|f| f.to_lowercase().eq(c.to_lowercase()));
                let half = if begins(&ways.am) || c.eq_ignore_ascii_case(&'a') { 0 } else if begins(&ways.pm) || c.eq_ignore_ascii_case(&'p') { 1 } else { return None };
                held.set(part, Some(half));
                Some(false)
            }
            Part::Named => {
                let find = |s: &str| dates::MONTHS.iter().position(|m| m.to_lowercase().starts_with(s));
                typing.extend(c.to_lowercase());
                if find(typing).is_none() {
                    *typing = c.to_lowercase().collect();
                }
                held.set(part, Some(find(typing)? as u32 + 1));
                Some(false)
            }
            _ => {
                if !c.is_ascii_digit() {
                    return None;
                }
                typing.push(c);
                let (low, high) = match part {
                    Part::Day => (1, 31),
                    Part::Month => (1, 12),
                    Part::Year => (1, dates::LAST_YEAR),
                    Part::Week => (1, 53),
                    Part::Hour if dates::halves(ways) => (1, 12),
                    Part::Hour => (0, 23),
                    Part::Milli => (0, 999),
                    _ => (0, 59),
                };
                let v: u32 = typing.parse().unwrap_or(0);
                let full = typing.len() >= part.digits();
                held.set(part, (v >= low || full).then(|| v.clamp(low, high)));
                let most = if part == Part::Year || least > 1 { most } else { high.min(most.max(low)) };
                let on = full || v * 10 > most;
                if on {
                    typing.clear();
                }
                Some(on)
            }
        }
    }

    /// Give a field what is in its parts, and tell scripts if that is another value.
    fn set_parts(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId, held: Parts) {
        let kind = dates::kind_of(&self.dom, n).unwrap_or_default();
        let old = forms::value(&self.dom, n);
        let new = held.value(&kind, dates::ways()).and_then(|v| self.dom.element(n).map(|e| forms::sanitize(e, &v))).unwrap_or_default();
        if new.is_empty() {
            self.dom.parts.insert(n, held);
        } else {
            self.dom.parts.remove(&n);
        }
        self.dom.typed.insert(n);
        let other = new != old;
        self.dom.values.insert(n, new);
        self.value_changed(&[n]);
        if other {
            self.send(net, fonts, "input", Some(n), (0.0, 0.0), "");
            self.send(net, fonts, "change", Some(n), (0.0, 0.0), "");
        }
    }

    /// Typing with Shift held is still typing.
    pub(crate) fn plain(mods: u32) -> bool {
        mods & !SHIFT == 0
    }
}

/// Move a part up or down by a step, and round from its end to its start.
fn step(held: &mut Parts, part: Part, (least, most, by): (u32, u32, u32), up: bool, limits: [bool; 2]) {
    // The hour takes noon and midnight with it, so that it goes round the whole day.
    if let (Part::Hour, Some(h), Some(half), true) = (part, held.get(Part::Hour), held.get(Part::Half), dates::halves(dates::ways())) {
        let now = h % 12 + 12 * half;
        let to = if up { (now / by + 1) * by % 24 } else { (now + 24 - 1) / by * by % 24 };
        held.set(Part::Hour, Some((to + 11) % 12 + 1));
        held.set(Part::Half, Some(to / 12));
        return;
    }
    let last = least + (most - least) / by * by;
    let to = match held.get(part) {
        // A year begins with this one, or at the limit there is.
        None if part == Part::Year && !limits[usize::from(!up)] => (dates::date_of((dates::now() / dates::DAY_MS).floor() as i64).0 as u32).clamp(least, most),
        None => if up { least } else { last },
        Some(v) if up => if v < least { least } else if v >= last { least } else { least + ((v - least) / by + 1) * by },
        Some(v) => if v <= least { last } else { (least + (v - least - 1) / by * by).min(last) },
    };
    held.set(part, Some(to));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interact::tests::Hands;

    /// A page with one field that has the focus.
    fn field(attrs: &str) -> Hands {
        let mut h = Hands::of(&format!("<!DOCTYPE html><form id=f><input id=i {attrs}><input id=next></form><script>var heard = []; for (const k of ['input','change','focus','blur','invalid','submit']) i.addEventListener(k, () => heard.push(k))</script>"), true);
        h.eval("i.focus(); heard.length = 0; 1");
        h
    }

    fn says(h: &Hands) -> String {
        dates::shown(&h.page.dom, h.id("i")).0
    }

    #[test]
    fn a_date_is_typed_part_by_part() {
        let mut h = field("type=date");
        assert_eq!(says(&h), "mm/dd/yyyy");
        h.keys(&["2", "3", "/", "x"]);
        // A month that can take no second digit hands on to the day, and so does a day that is full.
        assert_eq!((says(&h).as_str(), h.page.dom.ui.part), ("02/03/yyyy", 1));
        h.keys(&["0", "2", "0", "2", "4"]);
        assert_eq!((says(&h).as_str(), h.value("i").as_str()), ("02/30/2024", ""));
        // There is no such day: no value, and the field says it is wrong.
        assert_eq!(h.eval("i.validity.badInput + i.validationMessage.slice(0, 26)"), "truePlease enter a valid value");
        assert_eq!(h.heard(), "");
        h.keys(&["ArrowLeft", "ArrowDown"]);
        assert_eq!((says(&h).as_str(), h.value("i").as_str()), ("02/29/2024", "2024-02-29"));
        h.keys(&["Backspace"]);
        assert_eq!((says(&h).as_str(), h.value("i").as_str(), h.heard().as_str()), ("02/dd/2024", "", "input, change, input, change"));
        // A value from a script does away with what was typed.
        h.eval("i.value = ''; 1");
        assert_eq!(says(&h), "mm/dd/yyyy");
    }

    #[test]
    fn the_arrows_go_round_within_a_part() {
        let mut h = field("type=date value=2024-12-31");
        h.keys(&["ArrowUp", "ArrowRight", "ArrowUp"]);
        assert_eq!(h.value("i"), "2024-01-01");
        h.keys(&["ArrowDown", "ArrowRight", "ArrowDown", "ArrowRight"]);
        assert_eq!((h.value("i").as_str(), h.page.dom.ui.part), ("2023-01-31", 2));
        // An empty part begins at its end, and a year with this one.
        let mut h = field("type=date");
        h.keys(&["ArrowDown", "ArrowRight", "ArrowUp", "ArrowRight", "ArrowUp"]);
        assert_eq!(h.value("i"), "2026-12-01");
        // Limits hold a part where they leave it a choice, and let it be where they do not.
        let mut h = field("type=date min=2024-03-10 max=2024-03-12 value=2024-03-12");
        h.keys(&["ArrowUp", "ArrowRight", "ArrowUp", "ArrowRight", "ArrowDown"]);
        assert_eq!(h.value("i"), "2024-03-10");
        let mut h = field("type=date min=2020-01-01 max=2022-01-01");
        h.keys(&["1", "ArrowRight", "ArrowUp", "ArrowRight", "ArrowDown"]);
        assert_eq!(says(&h), "01/01/2022");
    }

    #[test]
    fn a_time_goes_by_its_steps() {
        let mut h = field("type=time value=11:30");
        h.keys(&["ArrowUp"]);
        assert_eq!(h.value("i"), "12:30");
        h.keys(&["ArrowDown", "ArrowRight", "ArrowRight", "p"]);
        assert_eq!((h.value("i").as_str(), says(&h).as_str()), ("23:30", "11:30 PM"));
        h.keys(&["5", "ArrowLeft", "ArrowLeft", "ArrowUp", "1", "2"]);
        assert_eq!(h.value("i"), "00:30");
        let mut h = field("type=time step=900 value=10:15");
        h.keys(&["ArrowRight", "ArrowDown", "ArrowDown"]);
        assert_eq!(h.value("i"), "10:45");
        // Whole hours only: the minutes stay, and seconds show where they can be had.
        let mut h = field("type=time step=3600 value=10:00");
        h.keys(&["ArrowRight", "ArrowUp"]);
        assert_eq!(h.value("i"), "10:00");
        let mut h = field("type=time step=0.5 value=10:00:01");
        assert_eq!(says(&h), "10:00:01.000 AM");
        h.keys(&["ArrowRight", "ArrowRight", "ArrowRight", "ArrowUp"]);
        assert_eq!(h.value("i"), "10:00:01.500");
        // "0" is no hour of a clock with twelve, but "00" is taken for the first.
        let mut h = field("type=time value=10:00");
        h.keys(&["0"]);
        assert_eq!(says(&h), "--:00 AM");
        h.keys(&["0"]);
        assert_eq!(h.value("i"), "01:00");
    }

    #[test]
    fn months_go_by_name_and_weeks_by_number() {
        let mut h = field("type=month");
        assert_eq!(says(&h), "--------- ----");
        h.keys(&["5", "m", "a", "y", "ArrowRight", "2", "0", "2", "4"]);
        assert_eq!((h.value("i").as_str(), says(&h).as_str()), ("2024-05", "May 2024"));
        h.keys(&["ArrowLeft", "d", "q"]);
        assert_eq!(h.value("i"), "2024-12");
        let mut h = field("type=week");
        h.keys(&["5", "3", "2", "0", "2", "0"]);
        assert_eq!((h.value("i").as_str(), says(&h).as_str()), ("2020-W53", "Week 53, 2020"));
        // That year had no week 53.
        h.keys(&["ArrowUp"]);
        assert_eq!(h.value("i"), "");
    }

    #[test]
    fn tab_goes_through_the_parts_and_the_button() {
        let mut h = field("type=date");
        h.keys(&["Tab", "Tab", "Tab"]);
        assert_eq!((h.page.dom.ui.part, h.page.dom.ui.focus), (3, Some(h.id("i"))));
        h.keys(&["ArrowUp", "Tab"]);
        assert_eq!(h.page.dom.ui.focus, Some(h.id("next")));
        h.key("Tab", SHIFT);
        assert_eq!((h.page.dom.ui.part, h.page.dom.ui.focus), (3, Some(h.id("i"))));
        h.key("Tab", SHIFT);
        assert_eq!(h.page.dom.ui.part, 2);
        // Pressed, the part under the pointer is taken, or the one next to it.
        let (l, t, r, b) = h.rect("i");
        h.press(l + 4.0, (t + b) / 2.0, 1);
        assert_eq!(h.page.dom.ui.part, 0);
        h.press(r - 40.0, (t + b) / 2.0, 1);
        assert_eq!(h.page.dom.ui.part, 2);
        // What cannot be written in is not, and Ctrl and letters are left to the window.
        let mut h = field("type=date readonly value=2024-01-01");
        h.keys(&["ArrowUp", "5", "Delete"]);
        assert_eq!((h.value("i").as_str(), h.heard().as_str()), ("2024-01-01", ""));
        assert!(!h.key("r", CTRL));
        // Enter sends the form.
        let mut h = field("type=date required");
        h.keys(&["Enter"]);
        assert_eq!(h.heard(), "invalid");
    }
}
