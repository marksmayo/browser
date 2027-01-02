//! Text that an input method puts together in the fields of a page. What scripts hear, and in what
//! order, was written down from Chrome 2026 with `Input.imeSetComposition`.

use super::tests::Hands;
use crate::select::How;
use super::*;
use crate::ime::{Preedit, Step};

/// Writes down everything there is to hear, with what the field `i` holds and has selected by then.
const ALL: &str = "<script>var log = []; for (const k of ['keydown', 'keyup', 'keypress', 'compositionstart', 'compositionupdate', 'compositionend', 'beforeinput', 'input', 'change', 'blur', 'submit'])
 addEventListener(k, e => { if (k === 'submit') e.preventDefault(); log.push(k + (e.inputType ? ':' + e.inputType : '') + (e.key ? ':' + e.key + ':' + e.keyCode : '') + ('data' in e ? '=' + JSON.stringify(e.data) : '') + (e.isComposing ? ' C' : '') + (e.cancelable ? ' x' : '') + ' [' + i.value + '|' + i.selectionStart + ',' + i.selectionEnd + ']'); }, true); function said() { const l = log.join('\\n'); log = []; return l; }</script>";

fn on(html: &str) -> Hands {
    let mut h = Hands::on(&format!("{html}<input id=other>{ALL}"));
    h.eval("i.focus(); i.setSelectionRange && i.type !== 'email' && i.type !== 'number' && i.setSelectionRange(i.value.length, i.value.length); log = []");
    h
}

impl Hands {
    fn step(&mut self, step: Step) {
        self.page.compose(&mut self.net, &mut self.fonts, step);
    }
    fn pre(&mut self, text: &str) {
        self.step(Step::Preedit(Preedit::new(text, Some((text.len(), text.len())))));
    }
    fn commit(&mut self, text: &str) {
        self.step(Step::Commit(text.into()));
    }
    fn said(&mut self) -> String {
        self.eval("said()")
    }
    fn composing(&self) -> bool {
        self.page.input.composing.is_some()
    }
}

#[test]
fn scripts_hear_of_a_composition_as_chrome_tells_it() {
    let mut h = on("<input id=i value=abcd>");
    h.eval("i.setSelectionRange(1, 3)");
    h.pre("n");
    assert_eq!(h.said(), "compositionstart=\"bc\" x [abcd|1,3]\ncompositionupdate=\"n\" x [abcd|1,3]\nbeforeinput:insertCompositionText=\"n\" C [abcd|1,3]\ninput:insertCompositionText=\"n\" C [and|2,2]");
    h.step(Step::Preedit(Preedit::new("にほ", Some((0, 3)))));
    assert_eq!(h.said(), "compositionupdate=\"にほ\" x [and|1,2]\nbeforeinput:insertCompositionText=\"にほ\" C [and|1,2]\ninput:insertCompositionText=\"にほ\" C [aにほd|2,2]");
    h.commit("日本");
    assert_eq!(h.said(), "compositionupdate=\"日本\" x [aにほd|1,3]\nbeforeinput:insertCompositionText=\"日本\" C [aにほd|1,3]\ninput:insertCompositionText=\"日本\" C [a日本d|3,3]\ncompositionend=\"日本\" x [a日本d|3,3]");
    assert!(!h.composing() && !h.page.input.composed);
    // All of it is one step to undo, and to do again.
    h.key("z", CTRL);
    assert_eq!(h.value("i"), "abcd");
    h.key("y", CTRL);
    assert_eq!(h.value("i"), "a日本d");
}

#[test]
fn a_composition_may_come_to_nothing() {
    let mut h = on("<input id=i value=x>");
    h.pre("ab");
    h.said();
    h.pre("");
    assert_eq!(h.said(), "compositionupdate=\"\" x [xab|1,3]\nbeforeinput:insertCompositionText=\"\" C [xab|1,3]\ninput:insertCompositionText=null C [x|1,1]\ncompositionend=\"\" x [x|1,1]");
    assert!(!h.page.dom.editing.past.has(false), "nothing is left to undo");
    // Without one there is nothing to empty, or to end.
    h.pre("");
    h.commit("");
    h.step(Step::End);
    assert_eq!(h.said(), "");
    // The selection it took the place of is gone, but can be had back.
    h.eval("i.value = 'xyz'; i.select()");
    h.pre("q");
    h.pre("");
    assert_eq!(h.value("i"), "");
    h.key("z", CTRL);
    assert_eq!(h.value("i"), "xyz");
}

#[test]
fn text_for_good_without_a_composition_is_typed() {
    let mut h = on("<input id=i maxlength=3>");
    h.commit("日");
    assert_eq!(h.said(), "beforeinput:insertText=\"日\" x [|0,0]\ninput:insertText=\"日\" [日|1,1]");
    h.commit("本\u{1F600}語");
    assert_eq!(h.value("i").chars().count(), 3, "as much as there is room for");
    h.eval("i.value = ''; i.onbeforeinput = e => e.preventDefault()");
    h.commit("b");
    assert_eq!(h.value("i"), "", "this can be stopped");
    h.pre("b");
    assert_eq!(h.value("i"), "b", "a composition cannot");
    // A field for a password takes what is typed, but nothing is put together in it.
    let mut h = on("<input id=i type=password>");
    assert!(!h.page.takes_text());
    h.pre("ab");
    assert_eq!((h.value("i"), h.said()), (String::new(), String::new()));
    h.commit("c");
    assert_eq!(h.value("i"), "c");
}

#[test]
fn a_field_takes_no_more_than_its_length_in_the_end() {
    let mut h = on("<input id=i maxlength=3 value=x>");
    h.pre("abcdef");
    assert_eq!(h.value("i"), "xabcdef");
    h.said();
    h.commit("abcdef");
    assert_eq!(h.value("i"), "xab");
    assert!(h.said().ends_with("input:insertCompositionText=\"ab\" C [xab|3,3]\ncompositionend=\"abcdef\" x [xab|3,3]"));
    // So too if the field is left.
    h.eval("i.value = ''; i.maxLength = 1");
    h.pre("ab");
    h.click("other");
    assert_eq!(h.value("i"), "a");
}

#[test]
fn what_cannot_be_written_in_takes_nothing() {
    for html in ["<input id=i value=x readonly>", "<input id=i type=checkbox>", "<input id=i type=date>", "<button id=i>b</button>"] {
        let mut h = on(html);
        assert!(!h.page.takes_text(), "{html}");
        let was = h.value("i");
        h.pre("ab");
        h.commit("ab");
        assert_eq!((h.value("i"), h.composing()), (was, false), "{html}");
    }
    // Nor does one that is made so in the middle of it.
    let mut h = on("<input id=i value=x>");
    h.pre("ab");
    h.eval("said(); i.readOnly = true");
    h.pre("abc");
    h.commit("abc");
    assert_eq!((h.value("i"), h.said()), ("xab".into(), String::new()));
    assert!(h.page.input.composed);
}

#[test]
fn leaving_the_field_ends_it_and_keeps_the_text() {
    for how in ["press", "focus", "blur"] {
        let mut h = on("<input id=i value=x>");
        h.pre("ab");
        h.said();
        match how {
            "press" => h.click("other"),
            "focus" => drop(h.eval("other.focus()")),
            _ => drop(h.eval("i.blur()")),
        }
        let said = h.said();
        assert!(said.starts_with("compositionend=\"ab\" x [xab|3,3]"), "{how}: {said}");
        assert_eq!(said.matches("compositionend").count(), 1, "{how}");
        h.page.check_composing();
        assert!(!h.composing() && h.page.input.composed && h.value("i") == "xab", "{how}");
    }
}

#[test]
fn a_press_in_the_field_ends_it_too() {
    let mut h = on("<input id=i value=x>");
    h.pre("ab");
    h.said();
    h.click("i");
    assert_eq!(h.said(), "compositionend=\"ab\" x [xab|3,3]");
    h.pre("c");
    assert!(h.said().starts_with("compositionstart"));
    // Something put in from elsewhere ends it as well.
    h.page.input.clip = "!".into();
    h.page.command(&mut h.net, &mut h.fonts, Edit::SelectAll);
    assert!(!h.composing());
}

#[test]
fn scripts_may_change_the_field_meanwhile() {
    let mut h = on("<input id=i value=x>");
    h.pre("ab");
    h.eval("said(); i.value = 'new'");
    h.page.check_composing();
    assert!(h.page.input.composed && !h.composing());
    assert_eq!(h.said(), "", "it is given up without a word");
    h.pre("abc");
    assert!(h.said().starts_with("compositionstart=\"\" x [new|3,3]"));
    assert_eq!(h.value("i"), "newabc");
    // The same value again, or another selection, is no change.
    h.eval("i.value = i.value; i.setSelectionRange(0, 0)");
    h.pre("z");
    assert_eq!(h.value("i"), "newz");
    // A script that changes it each time.
    let mut h = on("<input id=i value=x>");
    h.eval("i.addEventListener('input', () => { i.value = i.value.toUpperCase(); })");
    h.pre("a");
    h.pre("ab");
    h.commit("ab");
    assert_eq!(h.value("i"), "XAABAB");
    // In the middle of a step: what is put in goes to where the caret is by then.
    let mut h = on("<input id=i value=xyz>");
    h.eval("i.addEventListener('compositionupdate', () => { i.value = 'q'; })");
    h.pre("ab");
    h.pre("abc");
    assert_eq!(h.value("i"), "qabc");
}

#[test]
fn the_field_may_go_away_meanwhile() {
    let mut h = on("<div id=d><input id=i value=x></div>");
    h.pre("ab");
    h.eval("said(); i.remove()");
    h.pre("abc");
    h.commit("abc");
    assert!(!h.composing() && !h.said().contains("composition"));
    // Within a step, too.
    let mut h = on("<input id=i value=x>");
    h.eval("i.addEventListener('compositionstart', () => other.focus())");
    h.pre("ab");
    assert_eq!((h.value("i"), h.value("other"), h.composing()), ("x".into(), String::new(), false));
}

#[test]
fn the_keys_are_the_input_methods_meanwhile() {
    let mut h = on("<form id=f><input id=i value=x></form>");
    h.key("Process", 0);
    h.pre("ab");
    h.said();
    h.key("Process", 0);
    assert_eq!(h.said(), "keydown:Process:229 C x [xab|3,3]\nkeyup:Process:229 C x [xab|3,3]");
    // An Enter that gets through sends no form.
    assert!(h.key("Enter", 0));
    let said = h.said();
    assert!(said.starts_with("keydown:Process:229 C") && !said.contains("submit") && !said.contains("keypress"), "{said}");
    h.key("ArrowLeft", 0);
    assert_eq!(h.span(), (3, 3));
    h.commit("ab");
    h.said();
    h.key("Enter", 0);
    assert!(h.said().contains("submit"));
    // A command of the keyboard's ends it.
    h.pre("c");
    h.key("a", CTRL);
    assert!(!h.composing() && h.span() == (0, 4));
}

#[test]
fn a_textarea_takes_lines_and_a_field_does_not() {
    let mut h = on("<textarea id=i></textarea>");
    h.pre("a\r\nb");
    assert_eq!(h.value("i"), "a\nb");
    h.commit("a\nb");
    assert_eq!(h.value("i"), "a\nb");
    let mut h = on("<input id=i>");
    h.pre("a\nb");
    assert_eq!(h.value("i"), "ab");
}

#[test]
fn a_page_without_scripts_takes_it_too() {
    let mut h = Hands::still("<input id=i value=x><input id=other>");
    h.click("i");
    h.key("End", 0);
    h.pre("に");
    h.commit("日");
    assert_eq!(h.value("i"), "x日");
    h.pre("に");
    h.click("other");
    assert_eq!(h.value("i"), "x日に");
}

#[test]
fn what_is_put_together_is_underlined() {
    let mut h = on("<input id=i value=x style='margin:20px'>");
    let field = |h: &mut Hands| {
        h.rect("i");
        let i = h.id("i");
        layout::box_mut(h.page.root.as_mut().unwrap(), i).unwrap().field.clone().unwrap()
    };
    assert!(field(&mut h).composed.is_empty());
    h.step(Step::Preedit(Preedit::new("abcd", Some((1, 3)))));
    let f = field(&mut h);
    assert_eq!(f.composed.iter().map(|c| c.1).collect::<Vec<_>>(), [false, true, true, false]);
    assert!(!f.bare && f.spot.unwrap().0 == f.composed[1].0.0 && f.caret.0 == f.composed[3].0.0);
    h.step(Step::Preedit(Preedit::new("abcd", None)));
    let f = field(&mut h);
    assert!(f.bare && f.spot.is_none() && f.composed.len() == 4);
    // The line is in the picture, and where the caret is is told.
    let mut c = Canvas::new(800, 600);
    crate::ime::take();
    h.page.paint(&mut c, &mut h.fonts, 0.0, 0.0);
    let r = f.composed[0].0;
    assert_ne!(c.px[(r.3 - 0.5) as usize * 800 + r.0 as usize + 2] & 0xFF_FFFF, 0xFF_FFFF);
    assert!(crate::ime::take().is_some_and(|s| (s.0 - f.caret.0).abs() < 1.0));
    h.commit("abcd");
    assert!(field(&mut h).composed.is_empty());
}

#[test]
fn a_page_that_goes_keeps_nothing_of_it() {
    let mut h = on("<input id=i value=x>");
    h.pre("secret");
    h.page.drop_composing();
    assert_eq!((h.value("i"), h.composing()), ("x".into(), false));
    h.page.drop_composing();
}

#[test]
fn scripts_can_make_such_events() {
    let mut h = Hands::on("");
    assert_eq!(h.eval("const c = new CompositionEvent('compositionstart', { data: 'q' }), d = document.createEvent('CompositionEvent'); d.initCompositionEvent('a', true, false, null, 'z'); [c.data, c instanceof UIEvent, c.isTrusted, new CompositionEvent('a').data === '', d.type, d.data, d.bubbles].join()"), "q,true,false,true,a,z,true");
}

/// The same in an element whose content is edited, where what it holds and the selection are written down.
fn rich(html: &str, from: &str) -> Hands {
    let mut h = Hands::on(&format!("<div id=i contenteditable>{html}</div><input id=other><script>var log = []; const t = (n) => n === i ? 'i' : n.nodeType === 3 ? 't' : n.nodeName;
 for (const k of ['keydown', 'keypress', 'compositionstart', 'compositionupdate', 'compositionend', 'beforeinput', 'input', 'blur'])
 addEventListener(k, e => {{ const s = getSelection(); log.push(k + (e.inputType ? ':' + e.inputType : '') + (e.key ? ':' + e.key + ':' + e.keyCode : '') + ('data' in e ? '=' + JSON.stringify(e.data) : '') + (e.isComposing ? ' C' : '') + (e.cancelable ? ' x' : '') + ' [' + i.innerHTML + '|' + t(s.anchorNode) + s.anchorOffset + ',' + t(s.focusNode) + s.focusOffset + ']'); }}, true); function said() {{ const l = log.join('\\n'); log = []; return l; }}</script>"));
    h.eval(&format!("i.focus(); getSelection().setBaseAndExtent({from}); log = []"));
    h
}

#[test]
fn what_is_edited_hears_of_it_as_in_chrome() {
    let mut h = rich("abcd", "i.firstChild, 1, i.firstChild, 3");
    assert!(h.page.takes_text());
    h.pre("n");
    assert_eq!(h.said(), "compositionstart=\"bc\" x [abcd|t1,t3]\ncompositionupdate=\"n\" x [abcd|t1,t3]\nbeforeinput:insertCompositionText=\"n\" C [abcd|t1,t3]\ninput:insertCompositionText=\"n\" C [and|t2,t2]");
    h.pre("にほ");
    assert_eq!(h.said(), "compositionupdate=\"にほ\" x [and|t1,t2]\nbeforeinput:insertCompositionText=\"にほ\" C [and|t1,t2]\ninput:insertCompositionText=\"にほ\" C [aにほd|t3,t3]");
    h.key("Process", 0);
    h.key("Enter", 0);
    assert_eq!(h.said(), "keydown:Process:229 C x [aにほd|t3,t3]\nkeydown:Process:229 C x [aにほd|t3,t3]");
    h.commit("日本");
    assert_eq!(h.said(), "compositionupdate=\"日本\" x [aにほd|t1,t3]\nbeforeinput:insertCompositionText=\"日本\" C [aにほd|t1,t3]\ninput:insertCompositionText=\"日本\" C [a日本d|t3,t3]\ncompositionend=\"日本\" x [a日本d|t3,t3]");
    assert!(!h.page.composes() && !h.page.input.composed);
    // Another after it is a step of its own, and each goes back as one.
    h.pre("x");
    h.pre("xy");
    h.commit("xy");
    assert_eq!(h.eval("i.innerHTML"), "a日本xyd");
    h.key("z", CTRL);
    assert_eq!(h.eval("i.innerHTML"), "a日本d");
    h.key("z", CTRL);
    assert_eq!(h.eval("i.innerHTML + getSelection()"), "abcdbc");
}

#[test]
fn what_is_edited_may_be_empty_bold_or_blocks() {
    let mut h = rich("", "i, 0, i, 0");
    h.pre("ab");
    assert_eq!(h.eval("i.innerHTML"), "ab");
    h.said();
    h.pre("");
    let said = h.said();
    assert!(said.contains("input:insertCompositionText=null C") && said.ends_with("compositionend=\"\" x [<br>|i0,i0]"), "{said}");
    h.commit("c");
    assert!(h.said().starts_with("beforeinput:insertText=\"c\" x"));
    let mut h = rich("x<b>y</b>", "i.lastChild.firstChild, 1, i.lastChild.firstChild, 1");
    h.pre("a");
    h.pre("ab");
    h.commit("ab");
    assert_eq!(h.eval("i.innerHTML"), "x<b>yab</b>");
    let mut h = rich("<p>ab</p><p>cd</p>", "i.firstChild.firstChild, 1, i.lastChild.firstChild, 1");
    h.pre("q");
    assert_eq!(h.eval("i.innerHTML"), "<p>aqd</p>");
    h.pre("");
    h.key("z", CTRL);
    assert_eq!(h.eval("i.innerHTML"), "<p>ab</p><p>cd</p>");
}

#[test]
fn something_else_ends_it_in_what_is_edited() {
    for how in ["press", "script", "undo"] {
        let mut h = rich("xy", "i.firstChild, 1, i.firstChild, 1");
        h.pre("ab");
        h.said();
        match how {
            "press" => h.click("other"),
            "script" => drop(h.eval("other.focus()")),
            _ => drop(h.page.undo(&mut h.net, &mut h.fonts, false)),
        }
        let said = h.said();
        assert!(said.starts_with("compositionend=\"ab\" x [xaby|t3,t3]") && said.matches("compositionend").count() == 1, "{how}: {said}");
        h.page.check_composing();
        assert!(!h.page.composes() && h.page.input.composed, "{how}");
        assert_eq!(h.eval("i.innerHTML"), if how == "undo" { "xy" } else { "xaby" });
    }
    // A script puts something else there: it is given up without a word.
    let mut h = rich("xy", "i.firstChild, 1, i.firstChild, 1");
    h.pre("ab");
    h.eval("log = []; i.innerHTML = 'new'");
    h.page.check_composing();
    assert!(!h.page.composes() && h.said().is_empty());
    h.pre("abc");
    assert!(h.said().starts_with("compositionstart=\"\" x [new|"));
    assert_eq!(h.eval("i.innerHTML"), "abcnew");
    // It can no longer be edited, or the keyboard goes elsewhere in the middle of a step.
    let mut h = rich("xy", "i.firstChild, 1, i.firstChild, 1");
    h.pre("ab");
    h.eval("i.contentEditable = 'false'");
    h.pre("abc");
    h.commit("abc");
    assert!(!h.page.composes() && h.eval("i.innerHTML") == "xaby");
    let mut h = rich("xy", "i.firstChild, 1, i.firstChild, 1");
    h.eval("i.addEventListener('compositionstart', () => other.focus())");
    h.pre("ab");
    assert_eq!(h.eval("i.innerHTML + other.value"), "xy");
}

#[test]
fn it_is_underlined_in_what_is_edited() {
    let mut h = rich("xy", "i.firstChild, 1, i.firstChild, 1");
    h.step(Step::Preedit(Preedit::new("abcd", Some((1, 3)))));
    let lines = |h: &mut Hands| {
        h.rect("i");
        let marks = h.page.marks(&mut h.fonts);
        let all = crate::select::marked_rects(h.page.root.as_ref().unwrap(), &marks, &mut h.fonts);
        (all.into_iter().filter(|m| matches!(m.0, How::Composed | How::Converted)).collect::<Vec<_>>(), marks.caret.is_some())
    };
    let (all, caret) = lines(&mut h);
    assert!(all.len() == 2 && all[0].0 == How::Composed && all[1].0 == How::Converted && caret, "{all:?}");
    assert!(all[1].1.0 > all[0].1.0 && all[1].1.2 < all[0].1.2);
    let mut c = Canvas::new(800, 600);
    crate::ime::take();
    h.page.paint(&mut c, &mut h.fonts, 0.0, 0.0);
    assert!(crate::ime::take().is_some_and(|r| (r.0 - all[1].1.0).abs() < 1.5), "the list stands at the part in hand");
    h.step(Step::Preedit(Preedit::new("abcd", None)));
    assert!(!lines(&mut h).1, "no caret is wanted");
    h.commit("abcd");
    assert!(lines(&mut h).0.is_empty());
}
