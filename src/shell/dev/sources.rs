//! The sources pane: the scripts and sheets of the page, coloured by what their words are, with
//! a search in the one on show or in all of them, and a line to go to.

use super::*;

/// What a stretch of a source is, for its colour.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Word {
    Plain,
    Comment,
    Text,
    Number,
    Key,
}

/// A line's stretches: where each ends, in characters, and what it is.
type Inks = Vec<(u32, Word)>;

const KEYS: &str = " async await break case catch class const continue debugger default delete do else export extends false finally for from function get if import in instanceof let new null of return set static super switch this throw true try typeof undefined var void while with yield ";

/// Tell the words of a script or a sheet apart, line by line.
fn inks(lines: &[String], css: bool) -> Vec<Inks> {
    let mut out = Vec::with_capacity(lines.len());
    // Inside a comment; inside template strings, each with the braces open in the code within it.
    let (mut comment, mut templates, mut in_template) = (false, Vec::<u32>::new(), false);
    // The last thing seen that is not space, by which a `/` begins a pattern or divides.
    let mut before = ' ';
    let mut depth = 0u32;
    for l in lines {
        let c: Vec<char> = l.chars().collect();
        let mut runs: Inks = Vec::new();
        let mut put = |end: usize, w: Word| match runs.last_mut() {
            Some(last) if last.1 == w => last.0 = end as u32,
            _ => runs.push((end as u32, w)),
        };
        let mut i = 0;
        while i < c.len() {
            let next = c.get(i + 1).copied().unwrap_or(' ');
            if comment {
                while i < c.len() && comment {
                    comment = !(c[i] == '*' && c.get(i + 1) == Some(&'/'));
                    i += if comment { 1 } else { 2 };
                }
                put(i, Word::Comment);
            } else if in_template {
                while i < c.len() && in_template {
                    if c[i] == '\\' {
                        i += 1;
                    } else if c[i] == '`' {
                        in_template = false;
                    } else if c[i] == '$' && c.get(i + 1) == Some(&'{') {
                        templates.push(0);
                        in_template = false;
                        i += 1;
                    }
                    i += 1;
                }
                i = i.min(c.len());
                put(i, Word::Text);
                before = '`';
            } else if c[i] == '/' && next == '*' {
                comment = true;
                i += 2;
                put(i, Word::Comment);
            } else if !css && c[i] == '/' && next == '/' {
                i = c.len();
                put(i, Word::Comment);
            } else if c[i] == '"' || c[i] == '\'' {
                let q = c[i];
                i += 1;
                while i < c.len() && c[i] != q {
                    i += if c[i] == '\\' { 2 } else { 1 };
                }
                i = (i + 1).min(c.len());
                put(i, Word::Text);
                before = q;
            } else if !css && c[i] == '`' {
                in_template = true;
                i += 1;
                put(i, Word::Text);
            } else if !css && c[i] == '/' && "(,=:[!&|?{};+-*%~^<> ".contains(before) {
                let mut set = false;
                i += 1;
                while i < c.len() && (set || c[i] != '/') {
                    match c[i] {
                        '\\' => i += 1,
                        '[' => set = true,
                        ']' => set = false,
                        _ => {}
                    }
                    i += 1;
                }
                i = (i + 1).min(c.len());
                put(i, Word::Text);
                before = '/';
            } else if c[i].is_ascii_digit() || (css && c[i] == '#' && depth > 0 && next.is_ascii_hexdigit()) {
                i += 1;
                while i < c.len() && (c[i].is_alphanumeric() || matches!(c[i], '.' | '%')) {
                    i += 1;
                }
                put(i, Word::Number);
                before = '0';
            } else if c[i].is_alphabetic() || matches!(c[i], '_' | '$' | '@') || (css && c[i] == '-') {
                let from = i;
                i += 1;
                while i < c.len() && (c[i].is_alphanumeric() || matches!(c[i], '_' | '$') || (css && c[i] == '-')) {
                    i += 1;
                }
                let word: String = c[from..i].iter().collect();
                // In a sheet: the names of properties, and what begins with `@`. In `a:hover {` the `a` is none.
                let key = if css { c[from] == '@' || (depth > 0 && c[i..].iter().find(|c| !c.is_whitespace()) == Some(&':') && !matches!(before, ':' | '.') && c[i..].iter().find(|c| matches!(c, ';' | '{' | '}')) != Some(&'{')) } else { before != '.' && KEYS.contains(&format!(" {word} ")) };
                put(i, if key { Word::Key } else { Word::Plain });
                // After `return` and its like a pattern may stand; after a name, only division.
                before = if key && !css && !matches!(word.as_str(), "this" | "super" | "null" | "true" | "false") { ' ' } else { 'a' };
            } else {
                match c[i] {
                    '{' => {
                        depth += 1;
                        templates.iter_mut().last().into_iter().for_each(|d| *d += 1);
                    }
                    '}' => {
                        depth = depth.saturating_sub(1);
                        match templates.last_mut() {
                            Some(0) => {
                                templates.pop();
                                in_template = true;
                            }
                            Some(d) => *d -= 1,
                            None => {}
                        }
                    }
                    _ => {}
                }
                if !c[i].is_whitespace() {
                    before = c[i];
                }
                i += 1;
                put(i, Word::Plain);
            }
        }
        out.push(runs);
    }
    out
}

/// A place where something looked for in all the sources was found.
pub(super) struct Hit {
    pub source: usize,
    pub line: u32,
    pub text: String,
}

/// The source on show, and what is looked for in it.
#[derive(Default)]
pub(super) struct Shown {
    inks: Vec<Inks>,
    /// How far the list of sources is scrolled.
    pub list_top: usize,
    /// What is looked for: the line for it shows.
    pub seek: Option<String>,
    /// It is looked for in all the sources rather than in the one on show.
    pub all: bool,
    /// Where it is in the source on show, by line and character, and which of those is in hand.
    pub found: Vec<(usize, usize)>,
    pub at: usize,
    /// Where it is in all of them, once that is known, for these words.
    pub hits: Option<(String, Vec<Hit>)>,
    /// A line to bring into view.
    pub to_line: Option<usize>,
}

impl Panel {
    /// Take in the text of a source.
    pub(super) fn source_text(&mut self, text: &str) {
        self.text = text.split('\n').map(|l| l.trim_end_matches('\r').replace('\t', "  ")).collect();
        let name = self.source.and_then(|i| self.sources.get(i)).map_or("", |s| s.as_str());
        let css = name.contains(".css") || name.starts_with("(inline style") || (!name.contains(".js") && text.trim_start().starts_with(['.', '#', '@', ':']));
        // One too long to be read by anybody is shown plain.
        self.shown.inks = if text.len() < 4_000_000 { inks(&self.text, css) } else { Vec::new() };
        self.source_seek();
    }

    /// Find in the source on show what is looked for, whatever its case.
    pub(super) fn source_seek(&mut self) {
        let sh = &mut self.shown;
        (sh.found, sh.at) = (Vec::new(), 0);
        let lower = |c: char| c.to_lowercase().next().unwrap_or(c);
        let q: Vec<char> = sh.seek.iter().flat_map(|q| q.chars()).map(lower).collect();
        if q.is_empty() || sh.all {
            return;
        }
        for (n, l) in self.text.iter().enumerate() {
            let c: Vec<char> = l.chars().map(lower).collect();
            let mut i = 0;
            while i + q.len() <= c.len() {
                if c[i..i + q.len()] == q[..] {
                    sh.found.push((n, i));
                    i += q.len();
                } else {
                    i += 1;
                }
            }
            if sh.found.len() > 10000 {
                break;
            }
        }
        sh.to_line = sh.found.first().map(|f| f.0);
    }

    /// On to the next place it was found, or back to the one before.
    pub(super) fn source_step(&mut self, back: bool) {
        let n = self.shown.found.len();
        if n > 0 {
            self.shown.at = if back { (self.shown.at + n - 1) % n } else { (self.shown.at + 1) % n };
            self.shown.to_line = Some(self.shown.found[self.shown.at].0);
        }
    }

    /// Where the text begins: under the line to look for something on, if that shows.
    fn source_top(&self, g: &Geom) -> f32 {
        g.body + if self.shown.seek.is_some() || self.edit.as_ref().is_some_and(|e| e.what == What::GoLine) { g.line } else { 0.0 }
    }

    /// Show the line to look for something on, with the typing in it.
    fn source_find(&mut self, all: bool) {
        let text = self.shown.seek.clone().unwrap_or_default();
        self.shown.seek = Some(text.clone());
        self.shown.all = all;
        self.edit = Some(Edit { what: What::Seek, caret: text.chars().count(), text });
        self.source_seek();
    }
}

/// Where the switch between the source on show and all of them lies.
fn all_switch(g: &Geom) -> (f32, f32) {
    (g.w - 210.0 * g.s, g.w - 110.0 * g.s)
}

impl App {
    pub(super) fn sources_press(&mut self, g: Geom, x: f32, y: f32) {
        let Some(p) = self.tabs[self.active].dev.as_mut() else { return };
        let mut ask = None;
        if x < g.list() {
            let row = p.shown.list_top + g.row_at(y, g.body).unwrap_or(0);
            if row < p.sources.len() {
                ask = Some(Ask::Source(row));
                p.shown.hits = None;
            }
        } else if y < p.source_top(&g) {
            let (a, b) = all_switch(&g);
            let all = p.shown.all != (x >= a && x < b);
            p.source_find(all);
            p.shown.hits = p.shown.hits.take().filter(|_| all);
        } else if let Some((_, hits)) = p.shown.hits.as_ref() {
            // A place it was found in: there it is shown.
            let at = p.text_top + ((y - p.source_top(&g)) / g.line) as usize;
            if let Some(h) = hits.get(at) {
                p.goto = Some((Some(h.source), String::new(), h.line));
                ask = Some(Ask::Source(h.source));
                p.shown.hits = None;
            }
        }
        if let Some(a) = ask {
            self.dev_ask(a);
        }
    }

    /// A key went down in the sources with nothing being typed. Answers whether it was theirs.
    pub(super) fn sources_key(&mut self, g: &Geom, key: &Key, typed: &str, ctrl: bool, shift: bool) -> bool {
        let Some(p) = self.tabs[self.active].dev.as_mut() else { return false };
        let page = g.rows.saturating_sub(2).max(1);
        let mut ask = None;
        let took = match key {
            Key::Character(c) if ctrl && c.eq_ignore_ascii_case("f") => {
                p.source_find(shift);
                true
            }
            Key::Character(c) if ctrl && c.eq_ignore_ascii_case("g") => {
                p.edit = Some(Edit { what: What::GoLine, text: String::new(), caret: 0 });
                true
            }
            Key::Named(NamedKey::Home | NamedKey::End) if ctrl => {
                p.text_top = if matches!(key, Key::Named(NamedKey::Home)) { 0 } else { usize::MAX / 2 };
                true
            }
            _ if ctrl => false,
            Key::Named(NamedKey::F3) => {
                p.source_step(shift);
                true
            }
            Key::Named(NamedKey::ArrowDown | NamedKey::ArrowUp) => {
                let next = match p.source {
                    None => 0,
                    Some(i) if matches!(key, Key::Named(NamedKey::ArrowDown)) => i + 1,
                    Some(i) => i.saturating_sub(1),
                };
                if next < p.sources.len() && Some(next) != p.source {
                    p.shown.hits = None;
                    p.shown.list_top = p.shown.list_top.min(next).max((next + 1).saturating_sub(g.rows));
                    ask = Some(Ask::Source(next));
                }
                true
            }
            Key::Named(NamedKey::PageDown) => {
                p.text_top += page;
                true
            }
            Key::Named(NamedKey::PageUp) => {
                p.text_top = p.text_top.saturating_sub(page);
                true
            }
            _ => !typed.is_empty(),
        };
        if let Some(a) = ask {
            self.dev_ask(a);
        }
        took
    }
}

pub(super) fn draw_sources(pen: &mut Pen, g: &Geom, p: &mut Panel) {
    let s = g.s;
    let list = g.list();
    p.shown.list_top = p.shown.list_top.min(p.sources.len().saturating_sub(g.rows));
    let old = pen.c.set_clip(0.0, g.body, list, g.bottom);
    pen.c.fill_rect(0.0, g.body, list, g.bottom, Color { r: 250, g: 249, b: 246, a: 255 });
    for (i, name) in p.sources.iter().enumerate().skip(p.shown.list_top).take(g.rows + 1) {
        let y = g.body + (i - p.shown.list_top) as f32 * g.line;
        if Some(i) == p.source {
            pen.c.fill_rect(0.0, y, list, y + g.line, EMBER_TINT);
        }
        pen.code(12.0 * s, y, name, TEXT);
    }
    pen.c.restore_clip(old);
    pen.thumb(list, g.body, g.bottom, p.shown.list_top, g.rows, p.sources.len());
    pen.c.fill_rect(list, g.body, list + 1.0, g.bottom, RULE);
    if p.sources.is_empty() {
        pen.label(list + 12.0 * s, g.body + 4.0 * s, "The page has no scripts and no stylesheets.", MUTED, false);
        return;
    }
    // The line to look for something on, or to say which line to go to.
    let top = p.source_top(g);
    if top > g.body {
        pen.c.fill_rect(list + 1.0, g.body, g.w, top, PAPER);
        pen.c.fill_rect(list + 1.0, top - 1.0, g.w, top, RULE);
        let x0 = list + 12.0 * s;
        match p.edit.as_ref() {
            Some(e) if e.what == What::GoLine => pen.field(x0, g.body + 1.0, x0 + 120.0 * s, g.line - 3.0, &e.text, Some(e.caret), ""),
            e => {
                let e = e.filter(|e| e.what == What::Seek);
                let text = p.shown.seek.as_deref().unwrap_or("");
                pen.field(x0, g.body + 1.0, g.w - 226.0 * s, g.line - 3.0, text, e.map(|e| e.caret), "Find");
                pen.tick(all_switch(g).0, g.body, "In all sources", p.shown.all);
                let said = match (&p.shown.hits, p.shown.all) {
                    _ if text.is_empty() => String::new(),
                    (Some((_, h)), true) => format!("{} lines", h.len()),
                    (None, true) => "Enter looks".into(),
                    _ if p.shown.found.is_empty() => "none".into(),
                    _ => format!("{} of {}", p.shown.at + 1, p.shown.found.len()),
                };
                pen.label(g.w - 92.0 * s, g.body, &said, MUTED, false);
            }
        }
    }
    let rows = (((g.bottom - top) / g.line) as usize).max(1);
    let old = pen.c.set_clip(list + 1.0, top, g.w, g.bottom);
    // Where it is in all the sources.
    if let Some((q, hits)) = &p.shown.hits {
        p.text_top = p.text_top.min(hits.len().saturating_sub(rows));
        for (i, h) in hits.iter().enumerate().skip(p.text_top).take(rows + 1) {
            let y = top + (i - p.text_top) as f32 * g.line;
            let name = p.sources.get(h.source).map_or("", |n| n.as_str());
            let x = list + 12.0 * s;
            let x = x + pen.code(x, y, &format!("{name}:{}", h.line), BLUE);
            pen.code(x + 2.0 * pen.cw, y, &h.text, TEXT);
        }
        if hits.is_empty() {
            pen.label(list + 12.0 * s, top + 4.0 * s, &format!("None of the sources has \u{201c}{q}\u{201d}."), MUTED, false);
        }
        pen.c.restore_clip(old);
        return pen.thumb(g.w, top, g.bottom, p.text_top, rows, hits.len());
    }
    // The text, with its lines numbered; a long line goes on under its number.
    let gutter = 6.0 * pen.cw;
    let x0 = list + gutter + 14.0 * s;
    let cols = (((g.w - x0 - 14.0 * s) / pen.cw) as usize).max(20);
    let takes = |l: &String| l.chars().count().max(1).div_ceil(cols);
    let count: usize = p.text.iter().map(takes).sum();
    if let Some(to) = p.shown.to_line.take() {
        let at: usize = p.text.iter().take(to).map(takes).sum();
        // Where it is in sight already, nothing moves.
        if at < p.text_top || at + 1 >= p.text_top + rows {
            p.text_top = at.saturating_sub(3);
        }
    }
    p.text_top = p.text_top.min(count.saturating_sub(rows));
    let (mut before, mut drawn) = (0, 0);
    let wide = p.shown.seek.as_ref().map_or(0, |q| q.chars().count());
    for (n, l) in p.text.iter().enumerate() {
        let here = takes(l);
        if before + here <= p.text_top {
            before += here;
            continue;
        }
        let chars: Vec<char> = l.chars().collect();
        for k in p.text_top.saturating_sub(before)..here {
            let y = top + drawn as f32 * g.line;
            drawn += 1;
            if p.mark == Some(n as u32 + 1) {
                pen.c.fill_rect(list + 1.0, y, g.w, y + g.line, EMBER_TINT);
            }
            if k == 0 {
                let label = (n + 1).to_string();
                pen.code(list + gutter + 4.0 * s - label.len() as f32 * pen.cw, y, &label, FAINT);
            }
            let (a, b) = (k * cols, ((k + 1) * cols).min(chars.len()));
            let first = p.shown.found.partition_point(|f| *f < (n, a.saturating_sub(wide)));
            for (i, &(_, col)) in p.shown.found.iter().enumerate().skip(first).take_while(|(_, f)| f.0 == n && f.1 < b) {
                let (from, to) = (col.max(a) - a, (col + wide).min(b).saturating_sub(a));
                if to > from {
                    pen.c.fill_rect(x0 + from as f32 * pen.cw, y + s, x0 + to as f32 * pen.cw, y + g.line - s, if i == p.shown.at { Color { r: 255, g: 190, b: 90, a: 255 } } else { Color { r: 255, g: 236, b: 160, a: 255 } });
                }
            }
            let mut at = a;
            for &(end, word) in p.shown.inks.get(n).map_or(&[(u32::MAX, Word::Plain)][..], |r| r) {
                let end = (end as usize).min(b);
                if end <= at {
                    continue;
                }
                let piece: String = chars[at..end].iter().collect();
                let ink = match word {
                    Word::Plain => TEXT,
                    Word::Comment => GREEN,
                    Word::Text => Color { r: 196, g: 26, b: 22, a: 255 },
                    Word::Number => BLUE,
                    Word::Key => PURPLE,
                };
                pen.code(x0 + (at - a) as f32 * pen.cw, y, &piece, ink);
                at = end;
            }
        }
        before += here;
        if drawn > rows {
            break;
        }
    }
    pen.c.restore_clip(old);
    pen.thumb(g.w, top, g.bottom, p.text_top, rows, count);
}

#[cfg(test)]
mod tests {
    use super::super::tests::*;
    use super::*;

    fn words(src: &str, css: bool) -> Vec<(String, Word)> {
        let lines: Vec<String> = src.split('\n').map(str::to_string).collect();
        let all = inks(&lines, css);
        let mut out = Vec::new();
        for (l, runs) in lines.iter().zip(all) {
            let mut at = 0;
            for (end, w) in runs {
                let t: String = l.chars().skip(at).take(end as usize - at).collect();
                at = end as usize;
                if w != Word::Plain {
                    out.push((t, w));
                }
            }
            assert_eq!(at, l.chars().count(), "every character is in a stretch");
        }
        out
    }

    #[test]
    fn the_words_of_a_source_are_told_apart() {
        let said = words("let a = 10 / b / 2; // half\nx = /[/\"]+/g.test('it\\'s');\nreturn /re/; /* over\nlines */ o.new;", false);
        let want = [("let", Word::Key), ("10", Word::Number), ("2", Word::Number), ("// half", Word::Comment), ("/[/\"]+/", Word::Text), ("'it\\'s'", Word::Text), ("return", Word::Key), ("/re/", Word::Text), ("/* over", Word::Comment), ("lines */", Word::Comment)];
        assert_eq!(said, want.map(|(t, w)| (t.to_string(), w)));
        // Code inside a template string is code, and after it the string goes on.
        let said = words("`a ${ {b: 1}.b } c` + if", false);
        assert_eq!(said.iter().map(|w| (w.0.as_str(), w.1)).collect::<Vec<_>>(), [("`a ${", Word::Text), ("1", Word::Number), (" c`", Word::Text), ("if", Word::Key)]);
        let said = words("@media x { a:hover { margin-top: 4px; color: #fff } }", true);
        assert_eq!(said.iter().map(|w| w.0.as_str()).collect::<Vec<_>>(), ["@media", "margin-top", "4px", "color", "#fff"]);
    }

    #[test]
    fn the_sources_are_searched_and_a_line_gone_to() {
        crate::devtools::watch_all();
        let long: String = (0..60).map(|i| format!("var v{i} = {i};\n")).collect();
        let mut app = living(&format!("<!DOCTYPE html><title>Seek</title><style>p {{ color: red }}</style><script>{long}var needle = 1;\n</script><script>// a Needle here\nneedle++;</script>"));
        named(&mut app, NamedKey::F12);
        show(&mut app, Pane::Sources);
        app.dev_wait();
        named(&mut app, NamedKey::ArrowDown);
        app.dev_wait();
        assert_eq!(panel(&app).source, Some(1));
        // In the source on show: found as it is typed, whatever its case, and brought into view.
        assert!(with_ctrl(&mut app, Key::Character("f".into())));
        typed(&mut app, "V5");
        assert_eq!(panel(&app).shown.found.len(), 11, "v5 and v50 to v59");
        app.render(900, 700);
        assert_eq!(panel(&app).text_top, 0, "the first is in sight");
        assert!(named(&mut app, NamedKey::Enter));
        app.render(900, 700);
        assert_eq!((panel(&app).shown.at, panel(&app).text_top > 30), (1, true));
        // In all of them, once Enter is pressed: a press on a line shows it.
        for _ in 0..2 {
            named(&mut app, NamedKey::Backspace);
        }
        let g = app.dev_geom().unwrap();
        press(&mut app, all_switch(&g).0 + 4.0, g.body + 0.5 * g.line);
        assert!(panel(&app).shown.all);
        typed(&mut app, "needle");
        assert!(named(&mut app, NamedKey::Enter));
        app.dev_wait();
        let hits: Vec<(usize, u32, String)> = panel(&app).shown.hits.as_ref().unwrap().1.iter().map(|h| (h.source, h.line, h.text.clone())).collect();
        assert_eq!(hits, [(1, 61, "var needle = 1;".to_string()), (2, 1, "// a Needle here".to_string()), (2, 2, "needle++;".to_string())]);
        app.render(900, 700);
        press(&mut app, g.list() + 60.0, g.body + 3.5 * g.line);
        app.dev_wait();
        let p = panel(&app);
        assert_eq!((p.source, p.mark, p.shown.hits.is_none()), (Some(2), Some(2), true));
        app.render(900, 700);
        // Escape puts the line away; Ctrl+G asks for a line.
        with_ctrl(&mut app, Key::Character("f".into()));
        assert!(named(&mut app, NamedKey::Escape));
        assert!(panel(&app).shown.seek.is_none() && panel(&app).focus);
        assert!(named(&mut app, NamedKey::ArrowUp));
        app.dev_wait();
        assert!(with_ctrl(&mut app, Key::Character("g".into())));
        typed(&mut app, "40");
        app.render(900, 700);
        assert!(named(&mut app, NamedKey::Enter));
        app.render(900, 700);
        assert_eq!((panel(&app).mark, panel(&app).text_top), (Some(40), 36));
    }
}
