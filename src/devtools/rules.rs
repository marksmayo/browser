//! Stylesheets as the developer tools read them: every rule with where it stands in the text, so
//! that it can be shown with its line and changed where it is written.
//!
//! The style engine has its own reading of a sheet, made for speed and without places. This one
//! keeps the text: a rule is its selector, the conditions around it, and its declarations each
//! with the bytes it takes up. Changing a declaration is then a matter of writing a new text for
//! the sheet, which the page takes in through the CSSOM as it would from a script.

use crate::css::{self, Selector};
use std::cell::OnceCell;

/// A declaration as written.
#[derive(Debug, Clone, PartialEq)]
pub struct SDecl {
    pub name: String,
    pub value: String,
    pub important: bool,
    /// From the first letter of its name to after its semicolon, if it has one.
    pub span: (usize, usize),
}

/// A style rule of a sheet.
#[derive(Debug)]
pub struct SRule {
    /// The conditions around it, outermost first: `@media (min-width: 10px)`.
    pub ctx: Vec<String>,
    pub selector: String,
    /// The line its selector begins on, from one.
    pub line: u32,
    /// Where its block begins (after the brace) and ends (at the brace).
    pub open: usize,
    pub close: usize,
    pub decls: Vec<SDecl>,
    sels: OnceCell<Option<Vec<Selector>>>,
}

impl SRule {
    /// The selectors, read when first asked for.
    pub fn selectors(&self) -> Option<&[Selector]> {
        self.sels.get_or_init(|| css::parse_selector_list(super::trim(&css::tokenize(&self.selector)))).as_deref()
    }
    /// Whether the conditions around it hold: of `@media` this is asked, of the others taken for granted.
    pub fn holds(&self) -> bool {
        self.ctx.iter().all(|c| match c.strip_prefix("@media") {
            Some(cond) => css::media_matches(super::trim(&css::tokenize(cond))),
            None => true,
        })
    }
}

/// Where a comment, a string or a bracketed part that begins at `i` ends: the index after it.
fn skip(b: &[u8], i: usize) -> usize {
    match b[i] {
        b'/' if b.get(i + 1) == Some(&b'*') => {
            let mut j = i + 2;
            while j + 1 < b.len() && !(b[j] == b'*' && b[j + 1] == b'/') {
                j += 1;
            }
            (j + 2).min(b.len())
        }
        q @ (b'"' | b'\'') => {
            let mut j = i + 1;
            while j < b.len() && b[j] != q {
                j += if b[j] == b'\\' { 2 } else { 1 };
            }
            (j + 1).min(b.len())
        }
        open @ (b'(' | b'[' | b'{') => {
            let close = match open {
                b'(' => b')',
                b'[' => b']',
                _ => b'}',
            };
            let mut j = i + 1;
            while j < b.len() && b[j] != close {
                j = skip(b, j);
            }
            (j + 1).min(b.len())
        }
        b'\\' => (i + 2).min(b.len()),
        _ => i + 1,
    }
}

/// Text without its comments, on one line.
fn plain(text: &str) -> String {
    let b = text.as_bytes();
    let (mut out, mut i) = (String::new(), 0);
    while i < b.len() {
        let j = skip(b, i);
        if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
            out.push(' ');
        } else {
            out.push_str(&text[i..j.min(text.len())]);
        }
        i = j;
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The declarations of a block that lies at `from..to` of the text.
pub fn declarations(text: &str, from: usize, to: usize) -> Vec<SDecl> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = from;
    while i < to {
        // One declaration: to the semicolon that is not inside anything.
        let (mut j, mut colon, mut nested) = (i, None, false);
        while j < to && b[j] != b';' {
            if b[j] == b':' && colon.is_none() {
                colon = Some(j);
            }
            nested |= b[j] == b'{';
            j = skip(b, j).min(to);
        }
        let end = if j < to { j + 1 } else { to };
        if let (Some(c), false) = (colon, nested) {
            let lead = text[i..c].len() - text[i..c].trim_start().len();
            // A comment before the name is not part of it.
            let name = plain(&text[i..c]);
            let mut value = plain(&text[c + 1..j]);
            let low = value.to_ascii_lowercase();
            let important = low.replace(' ', "").ends_with("!important");
            if important {
                value.truncate(low.rfind('!').unwrap_or(value.len()));
                value.truncate(value.trim_end().len());
            }
            if !name.is_empty() && !name.contains(' ') && !value.is_empty() {
                let name = if name.starts_with("--") { name } else { name.to_ascii_lowercase() };
                out.push(SDecl { name, value, important, span: (i + lead, end) });
            }
        }
        i = end;
    }
    out
}

fn rules_in(text: &str, from: usize, to: usize, ctx: &mut Vec<String>, out: &mut Vec<SRule>) {
    let b = text.as_bytes();
    let mut i = from;
    while i < to {
        // A statement runs to its block, or to a semicolon.
        let mut j = i;
        while j < to && b[j] != b'{' && b[j] != b';' {
            j = skip(b, j).min(to);
        }
        if j >= to || b[j] == b';' {
            i = j + 1;
            continue;
        }
        let end = skip(b, j).min(to);
        let close = if end > j + 1 && b[end - 1] == b'}' { end - 1 } else { end };
        let prelude = plain(&text[i..j]);
        if let Some(at) = prelude.strip_prefix('@') {
            let name: String = at.chars().take_while(|c| c.is_ascii_alphabetic() || *c == '-').collect::<String>().to_ascii_lowercase();
            if matches!(name.as_str(), "media" | "supports" | "layer" | "container" | "scope" | "starting-style") {
                ctx.push(prelude);
                rules_in(text, j + 1, close, ctx, out);
                ctx.pop();
            }
        } else if !prelude.is_empty() {
            // Its line is that of its first word, after any space and comments before it.
            let mut at = i;
            while at < j && (b[at].is_ascii_whitespace() || (b[at] == b'/' && b.get(at + 1) == Some(&b'*'))) {
                at = if b[at] == b'/' { skip(b, at) } else { at + 1 };
            }
            let line = text[..at.min(j)].bytes().filter(|c| *c == b'\n').count() as u32 + 1;
            out.push(SRule { ctx: ctx.clone(), selector: prelude, line, open: j + 1, close, decls: declarations(text, j + 1, close), sels: OnceCell::new() });
        }
        i = end;
    }
}

/// The style rules of a sheet, in the order they are written, those inside conditions among them.
pub fn scan(text: &str) -> Vec<SRule> {
    let mut out = Vec::new();
    rules_in(text, 0, text.len(), &mut Vec::new(), &mut out);
    out
}

/// How a declaration is written.
pub fn written(name: &str, value: &str, important: bool) -> String {
    format!("{name}: {value}{};", if important { " !important" } else { "" })
}

/// A value as typed, taken apart into what it says and whether it insists.
pub fn typed_value(value: &str) -> (String, bool) {
    let v = value.trim().trim_end_matches(';').trim();
    let low = v.to_ascii_lowercase();
    match low.rfind('!') {
        Some(i) if low[i + 1..].trim() == "important" => (v[..i].trim().to_string(), true),
        _ => (v.to_string(), false),
    }
}

/// The text with one declaration of a block written anew; with nothing to write, taken away.
pub fn replace(text: &str, span: (usize, usize), with: &str) -> String {
    let mut out = String::with_capacity(text.len() + with.len());
    out.push_str(&text[..span.0]);
    out.push_str(with);
    let mut rest = &text[span.1..];
    if with.is_empty() {
        // The space it stood in goes with it.
        rest = rest.trim_start_matches([' ', '\t']);
        if let Some(r) = rest.strip_prefix("\r\n").or_else(|| rest.strip_prefix('\n')) {
            rest = r;
            while out.ends_with([' ', '\t']) {
                out.pop();
            }
        }
    }
    out.push_str(rest);
    out
}

/// The text with a declaration put into a block before the declaration that is now its `at`-th, or at its end.
pub fn insert(text: &str, open: usize, close: usize, decls: &[SDecl], at: usize, what: &str) -> String {
    let mut out = String::with_capacity(text.len() + what.len() + 4);
    match decls.get(at) {
        Some(d) => {
            out.push_str(&text[..d.span.0]);
            out.push_str(what);
            out.push(' ');
            out.push_str(&text[d.span.0..]);
        }
        None => {
            let body = text[open..close].trim_end();
            out.push_str(&text[..open + body.len()]);
            // What was written last may not have been closed.
            if !body.trim().is_empty() && !body.ends_with(';') && !body.ends_with("*/") {
                out.push(';');
            }
            out.push(' ');
            out.push_str(what);
            let rest = text[close..].trim_start_matches([' ', '\t']);
            if !rest.is_empty() {
                out.push(' ');
                out.push_str(rest);
            }
            if open == 0 {
                // A style attribute does not begin with a space.
                out = out.trim_start().to_string();
            }
        }
    }
    out
}

/// The properties that are handed down from an element to what is inside it.
const INHERITED: &[&str] = &[
    "border-collapse", "border-spacing", "caption-side", "color", "cursor", "direction", "empty-cells", "fill", "fill-rule", "font", "font-family", "font-feature-settings", "font-kerning",
    "font-size", "font-stretch", "font-style", "font-variant", "font-variant-caps", "font-variant-numeric", "font-weight", "hyphens", "letter-spacing", "line-height", "list-style",
    "list-style-image", "list-style-position", "list-style-type", "orphans", "overflow-wrap", "pointer-events", "quotes", "stroke", "stroke-width", "tab-size", "text-align",
    "text-align-last", "text-indent", "text-rendering", "text-shadow", "text-transform", "text-wrap", "visibility", "white-space", "widows", "word-break", "word-spacing", "word-wrap",
    "writing-mode", "-webkit-text-size-adjust", "text-size-adjust", "color-scheme", "accent-color", "caret-color",
];

pub fn inherited(name: &str) -> bool {
    name.starts_with("--") || INHERITED.contains(&name)
}

/// Whether a declaration of `over` settles what one of `name` would: the same property, or a shorthand of it.
pub fn covers(over: &str, name: &str) -> bool {
    over == name || (name.len() > over.len() && name.starts_with(over) && name.as_bytes()[over.len()] == b'-' && !over.starts_with("--"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sheet_is_read_with_the_places_of_its_rules() {
        let text = "/* top */\nbody { margin: 0 }\n@import url(x.css);\n@media (min-width: 10px) {\n  p, li { color: red; /* why */ background: url(a;b.png) no-repeat;\n    width: calc(1px + (2px)) !important }\n  @supports (display: grid) { a{b:c} }\n}\n@font-face { font-family: X; src: url(x) }\ndiv::before { content: \"}{;\"; }\n.broken { color: }\n.last{top:0";
        let rules = scan(text);
        let told: Vec<(String, &str, u32, usize)> = rules.iter().map(|r| (r.ctx.join(" "), r.selector.as_str(), r.line, r.decls.len())).collect();
        assert_eq!(
            told,
            [
                (String::new(), "body", 2, 1),
                ("@media (min-width: 10px)".into(), "p, li", 5, 3),
                ("@media (min-width: 10px) @supports (display: grid)".into(), "a", 7, 1),
                (String::new(), "div::before", 10, 1),
                (String::new(), ".broken", 11, 0),
                (String::new(), ".last", 12, 1),
            ]
        );
        let p = &rules[1];
        assert_eq!(p.decls.iter().map(|d| (d.name.as_str(), d.value.as_str(), d.important)).collect::<Vec<_>>(), [("color", "red", false), ("background", "url(a;b.png) no-repeat", false), ("width", "calc(1px + (2px))", true)]);
        assert_eq!(&text[p.decls[0].span.0..p.decls[0].span.1], "color: red;");
        assert_eq!(&text[p.decls[2].span.0..p.decls[2].span.1], "width: calc(1px + (2px)) !important ");
        assert_eq!(rules[3].decls[0].value, "\"}{;\"");
        assert_eq!(&text[rules[0].open..rules[0].close], " margin: 0 ");
        assert_eq!(rules[5].close, text.len(), "a block the sheet ends in is closed by its end");
        assert!(rules[1].selectors().is_some_and(|s| s.len() == 2));
    }

    #[test]
    fn declarations_are_written_anew_put_in_and_taken_away() {
        let text = "a { color: red; top: 0 }\nb{}";
        let rules = scan(text);
        let a = &rules[0];
        assert_eq!(replace(text, a.decls[0].span, &written("color", "blue", true)), "a { color: blue !important; top: 0 }\nb{}");
        assert_eq!(replace(text, a.decls[0].span, ""), "a { top: 0 }\nb{}");
        assert_eq!(replace(text, a.decls[1].span, ""), "a { color: red; }\nb{}");
        assert_eq!(insert(text, a.open, a.close, &a.decls, 0, "left: 1px;"), "a { left: 1px; color: red; top: 0 }\nb{}");
        assert_eq!(insert(text, a.open, a.close, &a.decls, 9, "left: 1px;"), "a { color: red; top: 0; left: 1px; }\nb{}");
        let b = &rules[1];
        assert_eq!(insert(text, b.open, b.close, &b.decls, 0, "left: 1px;"), "a { color: red; top: 0 }\nb{ left: 1px; }");
        // Each on a line of its own: the line goes with it.
        let text = "a {\n  color: red;\n  top: 0;\n}";
        let rules = scan(text);
        assert_eq!(replace(text, rules[0].decls[0].span, ""), "a {\n  top: 0;\n}");
        assert_eq!(typed_value(" red  ! IMPORTANT ;"), ("red".to_string(), true));
        assert_eq!(typed_value("1px solid"), ("1px solid".to_string(), false));
        assert!(covers("margin", "margin-left") && covers("color", "color") && !covers("margin-left", "margin") && !covers("col", "color") && !covers("--a", "--a-b"));
        assert!(inherited("color") && inherited("--x") && !inherited("margin"));
    }
}
