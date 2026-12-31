//! The console as the window shows it: what the page said, piece by piece, with the values among
//! it that open to show what is inside them; filters over it; and the line to ask the page on,
//! which offers what could come next as one types.

use super::field::{Typed, byte_at, type_key};
use super::*;
use crate::devtools::{Kind, Part};

/// What a press on a piece of a line does.
#[derive(Clone, PartialEq, Debug)]
pub(super) enum Hot {
    /// Open a held value, or close it.
    Open(u32),
    /// Call a getter of a held value.
    Getter(u32, String),
    /// Show a node in the tree.
    Node(NodeId),
    /// Go to a place in the sources: `file:line`.
    Source(String),
}

pub(super) struct Seg {
    pub text: String,
    pub ink: Color,
    pub hot: Option<Hot>,
}

/// A line of the console: which message it is of, whether it is that message's first, how far in it stands.
pub(super) struct CLine {
    pub msg: usize,
    pub first: bool,
    pub indent: usize,
    pub segs: Vec<Seg>,
}

impl CLine {
    #[cfg(test)]
    pub fn text(&self) -> String {
        self.segs.iter().map(|s| s.text.as_str()).collect()
    }
}

/// What could come next where the typing stands.
pub(super) struct Hints {
    /// How much of the end of what is typed they begin with.
    pub at: usize,
    pub list: Vec<String>,
    pub chosen: usize,
    /// One was chosen with the arrows: Enter then takes it.
    pub moved: bool,
}

/// The switches over the console: what is shown of each, and where it lies in the bar.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Switch {
    Filter,
    Level(usize),
    Preserve,
}

const LEVELS: [&str; 4] = ["Errors", "Warnings", "Info", "Verbose"];

fn level_ink(level: Level) -> Color {
    match level {
        Level::Error => RED,
        Level::Warn => AMBER,
        Level::Debug => MUTED,
        Level::Asked => BLUE,
        _ => TEXT,
    }
}

fn kind_ink(kind: Kind, plain: Color) -> Color {
    match kind {
        Kind::Text => plain,
        Kind::String => Color { r: 196, g: 26, b: 22, a: 255 },
        Kind::Number => BLUE,
        Kind::Word | Kind::Getter | Kind::Note => MUTED,
        Kind::Node => PURPLE,
        Kind::Error => RED,
        Kind::Object | Kind::Array | Kind::Function => TEXT,
    }
}

impl Panel {
    /// Whether a message is shown, with the switches as they are.
    fn passes(&self, m: &Message) -> bool {
        let on = match m.level {
            Level::Error => self.levels[0],
            Level::Warn => self.levels[1],
            Level::Debug => self.levels[3],
            Level::Asked | Level::Answer => true,
            _ => self.levels[2],
        };
        on && (self.filter.is_empty() || m.text.to_lowercase().contains(&self.filter.to_lowercase()))
    }

    /// The pieces a value is shown in: an arrow if it opens, and its words.
    fn part_segs(&self, part: &Part, plain: Color, segs: &mut Vec<Seg>) {
        let opens = part.handle > 0 && part.kind != Kind::Getter;
        if opens {
            let arrow = if self.opened.contains(&part.handle) { "\u{25be} " } else { "\u{25b8} " };
            segs.push(Seg { text: arrow.into(), ink: MUTED, hot: Some(Hot::Open(part.handle)) });
        }
        let hot = match part.kind {
            Kind::Node => part.node.map(Hot::Node),
            Kind::Getter => Some(Hot::Getter(part.handle, part.name.clone())),
            _ => opens.then_some(Hot::Open(part.handle)),
        };
        segs.push(Seg { text: part.text.clone(), ink: kind_ink(part.kind, plain), hot });
    }

    /// The lines that show what is inside an opened value, and inside what is opened in it.
    fn inside(&self, part: &Part, msg: usize, indent: usize, cols: usize, depth: usize, out: &mut Vec<CLine>) {
        if part.handle == 0 || part.kind == Kind::Getter || !self.opened.contains(&part.handle) || depth > 40 {
            return;
        }
        let Some(list) = self.props.get(&part.handle) else {
            out.push(CLine { msg, first: false, indent, segs: vec![Seg { text: "\u{2026}".into(), ink: MUTED, hot: None }] });
            return;
        };
        for prop in list {
            let mut segs = Vec::new();
            if prop.handle == 0 || prop.kind == Kind::Getter {
                segs.push(Seg { text: "  ".into(), ink: MUTED, hot: None });
            }
            let mut value = Vec::new();
            self.part_segs(prop, TEXT, &mut value);
            // The arrow comes before the name.
            if value.len() == 2 {
                segs.push(value.remove(0));
            }
            if !prop.name.is_empty() {
                segs.push(Seg { text: format!("{}: ", prop.name), ink: if prop.dim { FAINT } else { PURPLE }, hot: None });
            }
            segs.extend(value);
            flow(segs, cols.saturating_sub(indent).max(8), msg, indent, out);
            self.inside(prop, msg, indent + 2, cols, depth + 1, out);
        }
    }

    /// The console as lines, `cols` characters wide.
    pub(super) fn console_lines(&self, cols: usize) -> Vec<CLine> {
        let mut out = Vec::new();
        let mut lines = Vec::new();
        for (i, m) in self.messages.iter().enumerate() {
            if !self.passes(m) {
                continue;
            }
            let (ink, indent) = (level_ink(m.level), m.depth as usize * 2);
            let width = cols.saturating_sub(indent).max(8);
            let before = out.len();
            if m.parts.is_empty() {
                lines.clear();
                wrap(&m.text, width, 300, &mut lines);
                for l in lines.drain(..) {
                    // A line of a stack trace leads to where it speaks of.
                    let hot = Some(crate::devtools::place_of(&l)).filter(|s| !s.is_empty() && l.trim_start().starts_with("at ")).map(Hot::Source);
                    out.push(CLine { msg: i, first: false, indent, segs: vec![Seg { text: l, ink, hot }] });
                }
            } else {
                let mut segs = Vec::new();
                for (k, part) in m.parts.iter().enumerate() {
                    if k > 0 {
                        segs.push(Seg { text: " ".into(), ink, hot: None });
                    }
                    self.part_segs(part, ink, &mut segs);
                }
                flow(segs, width, i, indent, &mut out);
                for part in &m.parts {
                    self.inside(part, i, indent + 2, cols, 0, &mut out);
                }
            }
            if out.len() == before {
                out.push(CLine { msg: i, first: false, indent, segs: Vec::new() });
            }
            out[before].first = true;
        }
        out
    }

    /// Take a message in: one said again and again is counted, not repeated.
    pub(super) fn hear(&mut self, m: Message) {
        let again = self.messages.last().is_some_and(|l| !matches!(m.level, Level::Asked | Level::Answer) && l.level == m.level && l.text == m.text && l.source == m.source && l.depth == m.depth && m.parts.iter().all(|p| p.handle == 0));
        if again {
            *self.counts.last_mut().unwrap() += 1;
        } else {
            self.messages.push(m);
            self.counts.push(1);
        }
    }

    /// Where the console's lines lie: their top and foot, and how many characters and lines fit.
    fn console_room(&self, g: &Geom, cw: f32) -> (f32, f32, usize, usize) {
        let s = g.s;
        let typed = self.input.split('\n').count().clamp(1, 8);
        let foot = g.bottom - ((INPUT - LINE) * s).round() - typed as f32 * g.line;
        let top = g.body + g.line;
        (top, foot, (((g.w - (GUTTER + 14.0) * s) / cw) as usize).max(20), (((foot - top) / g.line) as usize).max(1))
    }
}

/// Lay pieces out in lines of at most `width` characters; a piece that holds a line break goes on after it.
fn flow(segs: Vec<Seg>, width: usize, msg: usize, indent: usize, out: &mut Vec<CLine>) {
    let (mut line, mut used, mut made) = (Vec::new(), 0, 0);
    let mut push = |line: &mut Vec<Seg>, out: &mut Vec<CLine>| {
        if made < 300 {
            out.push(CLine { msg, first: false, indent, segs: std::mem::take(line) });
        }
        made += 1;
    };
    for seg in segs {
        let mut pieces = seg.text.split('\n').peekable();
        while let Some(piece) = pieces.next() {
            let chars: Vec<char> = piece.trim_end_matches('\r').replace('\t', "  ").chars().collect();
            let mut rest = &chars[..];
            loop {
                let take = rest.len().min(width - used.min(width));
                if take > 0 {
                    line.push(Seg { text: rest[..take].iter().collect(), ink: seg.ink, hot: seg.hot.clone() });
                    used += take;
                }
                rest = &rest[take..];
                if rest.is_empty() {
                    break;
                }
                push(&mut line, out);
                used = 0;
            }
            if pieces.peek().is_some() {
                push(&mut line, out);
                used = 0;
            }
        }
    }
    if !line.is_empty() {
        push(&mut line, out);
    }
}

/// Where the switches lie in the console's bar: each with where it begins and ends.
fn switches(fonts: &mut Fonts, ui: usize, g: &Geom) -> Vec<(Switch, f32, f32)> {
    let s = g.s;
    let mut out = vec![(Switch::Filter, GUTTER * s, (GUTTER + 190.0) * s)];
    let mut x = (GUTTER + 210.0) * s;
    let names = LEVELS.iter().enumerate().map(|(i, n)| (Switch::Level(i), *n)).chain([(Switch::Preserve, "Preserve log")]);
    for (what, name) in names {
        let w = fonts.measure(ui, 11.5 * s, name) + 16.0 * s;
        out.push((what, x, x + w));
        x += w + 10.0 * s;
    }
    out
}

impl App {
    /// A press in the console: on a switch, or on a piece of a line that does something.
    pub(super) fn console_press(&mut self, g: Geom, x: f32, y: f32) {
        let s = g.s;
        let bar = switches(&mut self.fonts, self.ui_font, &g);
        let Some(p) = self.tabs[self.active].dev.as_mut() else { return };
        let cw = self.fonts.measure(p.mono, SIZE * s, "0").max(1.0);
        let (top, foot, cols, rows) = p.console_room(&g, cw);
        p.hints = None;
        if y < top {
            match bar.into_iter().find(|b| x >= b.1 && x < b.2).map(|b| b.0) {
                Some(Switch::Filter) => p.edit = Some(Edit { what: What::Filter, caret: p.filter.chars().count(), text: p.filter.clone() }),
                Some(Switch::Level(i)) => p.levels[i] = !p.levels[i],
                Some(Switch::Preserve) => p.preserve = !p.preserve,
                None => {}
            }
            return;
        }
        if y >= foot {
            return;
        }
        let lines = p.console_lines(cols);
        let end = lines.len() - p.back.min(lines.len().saturating_sub(rows));
        let start = end.saturating_sub(rows);
        let Some(l) = lines[start..end].get(((y - top) / g.line) as usize) else { return };
        let m = &p.messages[l.msg];
        // Where the message is from, at the right of its first line.
        let from = (l.first && !m.source.is_empty()).then(|| self.fonts.measure(self.ui_font, 11.5 * s, &m.source)).filter(|w| x >= g.w - w - 26.0 * s);
        let hot = if from.is_some() {
            Some(Hot::Source(m.source.clone()))
        } else {
            let mut col = ((x - GUTTER * s) / cw).floor() as i64 - l.indent as i64;
            l.segs.iter().find_map(|seg| {
                let n = seg.text.chars().count() as i64;
                let hit = col >= 0 && col < n;
                col -= n;
                hit.then(|| seg.hot.clone()).flatten()
            })
        };
        match hot {
            Some(Hot::Open(h)) => {
                if !p.opened.remove(&h) {
                    p.opened.insert(h);
                    if !p.props.contains_key(&h) {
                        self.dev_ask(Ask::Props(h));
                    }
                }
            }
            Some(Hot::Getter(h, name)) => self.dev_ask(Ask::Getter(h, name)),
            Some(Hot::Node(n)) => {
                self.dev_open(Pane::Elements);
                self.dev_ask(Ask::Select(n));
            }
            Some(Hot::Source(place)) => self.dev_goto(None, &place),
            None => {}
        }
    }

    /// A key went down with the console's line in hand. Answers whether it was the console's.
    pub(super) fn console_key(&mut self, g: &Geom, key: &Key, typed: &str, ctrl: bool, shift: bool) -> bool {
        let page = g.rows.saturating_sub(2).max(1);
        let Some(p) = self.tabs[self.active].dev.as_mut() else { return false };
        let mut asks = Vec::new();
        // With names on offer, some keys choose among them.
        let end = p.caret == p.input.chars().count();
        let hint = match (&mut p.hints, key) {
            (Some(_), _) if ctrl => None,
            (Some(h), Key::Named(named @ (NamedKey::ArrowUp | NamedKey::ArrowDown))) => {
                let n = h.list.len();
                h.chosen = if matches!(named, NamedKey::ArrowUp) { (h.chosen + n - 1) % n } else { (h.chosen + 1) % n };
                h.moved = true;
                Some(false)
            }
            (Some(_), Key::Named(NamedKey::Tab)) => Some(true),
            (Some(_), Key::Named(NamedKey::ArrowRight)) if end => Some(true),
            (Some(h), Key::Named(NamedKey::Enter)) if h.moved && !shift => Some(true),
            _ => None,
        };
        match hint {
            Some(true) => {
                let h = p.hints.take().unwrap();
                let from = p.caret - h.at.min(p.caret);
                p.input.replace_range(byte_at(&p.input, from)..byte_at(&p.input, p.caret), &h.list[h.chosen]);
                p.caret = from + h.list[h.chosen].chars().count();
                return true;
            }
            Some(false) => return true,
            None => {}
        }
        let took = match key {
            Key::Named(NamedKey::Enter) if shift => {
                p.input.insert(byte_at(&p.input, p.caret), '\n');
                p.caret += 1;
                p.hints = None;
                true
            }
            Key::Named(NamedKey::Enter) => {
                let code = std::mem::take(&mut p.input);
                (p.caret, p.recall, p.back, p.hints) = (0, None, 0, None);
                if !code.trim().is_empty() {
                    if p.history.last() != Some(&code) {
                        p.history.push(code.clone());
                    }
                    asks.push(Ask::Eval(code));
                }
                true
            }
            Key::Named(NamedKey::PageUp) => {
                p.back += page;
                true
            }
            Key::Named(NamedKey::PageDown) => {
                p.back = p.back.saturating_sub(page);
                true
            }
            _ => match type_key(&mut p.input, &mut p.caret, key, typed, ctrl, true) {
                // What was asked before comes back, the latest first.
                Typed::No if !ctrl && matches!(key, Key::Named(NamedKey::ArrowUp | NamedKey::ArrowDown)) => {
                    let up = matches!(key, Key::Named(NamedKey::ArrowUp));
                    p.recall = match (p.recall, up) {
                        (None, true) => p.history.len().checked_sub(1),
                        (Some(i), true) => Some(i.saturating_sub(1)),
                        (Some(i), false) if i + 1 < p.history.len() => Some(i + 1),
                        _ => None,
                    };
                    p.input = p.recall.map(|i| p.history[i].clone()).unwrap_or_default();
                    p.caret = p.input.chars().count();
                    p.hints = None;
                    true
                }
                Typed::No => false,
                Typed::Moved => {
                    p.hints = None;
                    true
                }
                Typed::Changed => {
                    (p.recall, p.back, p.hints) = (None, 0, None);
                    // What could come next is asked of the page, where a name is being typed.
                    let before: String = p.input.chars().take(p.caret).collect();
                    if before.chars().last().is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '.')) {
                        asks.push(Ask::Complete(before));
                    }
                    true
                }
            },
        };
        for a in asks {
            self.dev_ask(a);
        }
        took
    }
}

pub(super) fn draw_console(pen: &mut Pen, g: &Geom, p: &mut Panel) {
    let s = g.s;
    let (top, foot, cols, rows) = p.console_room(g, pen.cw);
    // The bar: a filter, and what is shown.
    pen.c.fill_rect(0.0, g.body, g.w, top, PAPER);
    pen.c.fill_rect(0.0, top - 1.0, g.w, top, RULE);
    for (what, x0, x1) in switches(pen.fonts, pen.ui, g) {
        match what {
            Switch::Filter => {
                let typing = p.edit.as_ref().filter(|e| e.what == What::Filter);
                let (text, caret) = typing.map_or((p.filter.as_str(), None), |e| (e.text.as_str(), Some(e.caret)));
                pen.field(x0, g.body + 1.0, x1, g.line - 3.0, text, caret, "Filter");
            }
            Switch::Level(_) | Switch::Preserve => {
                let (name, on) = match what {
                    Switch::Level(i) => (LEVELS[i], p.levels[i]),
                    _ => ("Preserve log", p.preserve),
                };
                // A box, ticked if it is on.
                let (bx, by) = (x0, g.body + (g.line - 9.0 * s) / 2.0);
                rrect(pen.c, bx, by, bx + 9.0 * s, by + 9.0 * s, 2.0 * s, if on { EMBER } else { FAINT });
                if !on {
                    rrect(pen.c, bx + s, by + s, bx + 8.0 * s, by + 8.0 * s, 1.5 * s, PAPER);
                }
                pen.label(x0 + 13.0 * s, g.body - 1.0, name, if on { TEXT } else { MUTED }, false);
            }
        }
    }

    let lines = p.console_lines(cols);
    p.back = p.back.min(lines.len().saturating_sub(rows));
    let end = lines.len() - p.back;
    let start = end.saturating_sub(rows);
    let old = pen.c.set_clip(0.0, top, g.w, foot);
    for (i, l) in lines[start..end].iter().enumerate() {
        let m = &p.messages[l.msg];
        let y = top + i as f32 * g.line;
        let (ink, ground, mark) = match m.level {
            Level::Error => (RED, Some(RED_BG), "\u{d7}"),
            Level::Warn => (AMBER, Some(AMBER_BG), "!"),
            Level::Info => (TEXT, None, "i"),
            Level::Debug => (MUTED, None, ""),
            Level::Asked => (BLUE, None, ">"),
            Level::Answer => (TEXT, None, "<"),
            Level::Log => (TEXT, None, ""),
        };
        if let Some(bg) = ground {
            pen.c.fill_rect(0.0, y, g.w, y + g.line, bg);
        }
        if l.first {
            if i > 0 {
                pen.c.fill_rect(0.0, y, g.w, y + 1.0, Color { r: 240, g: 238, b: 232, a: 255 });
            }
            let said = p.counts.get(l.msg).copied().unwrap_or(1);
            if said > 1 {
                // Said so many times over.
                let n = if said > 99 { "99+".to_string() } else { said.to_string() };
                let w = n.len() as f32 * pen.cw * 0.86 + 6.0 * s;
                rrect(pen.c, 3.0 * s, y + 3.0 * s, 3.0 * s + w, y + g.line - 3.0 * s, 6.0 * s, if ground.is_some() { ink } else { MUTED });
                pen.c.text(pen.fonts, pen.bold, 9.5 * s, 6.0 * s, y + g.line * 0.68, &n, Color::WHITE, 0.0);
            } else {
                pen.code(9.0 * s, y, mark, if m.level == Level::Answer { FAINT } else if m.level == Level::Info { BLUE } else { ink });
            }
        }
        let mut x = GUTTER * s + l.indent as f32 * pen.cw;
        for seg in &l.segs {
            let w = seg.text.chars().count() as f32 * pen.cw;
            pen.code(x, y, &seg.text, seg.ink);
            // What leads somewhere is underlined.
            if matches!(seg.hot, Some(Hot::Source(_) | Hot::Node(_))) {
                let lead = (seg.text.len() - seg.text.trim_start().len()) as f32 * pen.cw;
                pen.c.fill_rect(x + lead, y + g.line - 3.0 * s, x + w, y + g.line - 3.0 * s + s.max(1.0), FAINT);
            }
            x += w;
        }
        if l.first && !m.source.is_empty() {
            let w = pen.label_width(&m.source);
            pen.c.fill_rect(g.w - w - 26.0 * s, y + 1.0, g.w, y + g.line, ground.unwrap_or(Color::WHITE));
            pen.label(g.w - w - 16.0 * s, y, &m.source, MUTED, false);
        }
    }
    pen.c.restore_clip(old);
    pen.thumb(g.w, top, foot, start, rows, lines.len());
    if p.messages.is_empty() {
        pen.label(GUTTER * s, top + 4.0 * s, "What the page says with console.log, and what goes wrong in its scripts, shows here.", MUTED, false);
    } else if lines.is_empty() {
        pen.label(GUTTER * s, top + 4.0 * s, "Nothing of what was said passes the filter.", MUTED, false);
    }

    // The line to ask the page on: more than one, if what is typed is.
    pen.c.fill_rect(0.0, foot, g.w, g.bottom, Color::WHITE);
    pen.c.fill_rect(0.0, foot, g.w, foot + 1.0, RULE);
    let typing = p.focus && p.edit.is_none();
    let y0 = foot + ((INPUT - LINE) * s).round() / 2.0;
    pen.code(9.0 * s, y0, ">", if typing { EMBER } else { BLUE });
    let x = GUTTER * s;
    let old = pen.c.set_clip(x, foot, g.w - 8.0 * s, g.bottom);
    if p.input.is_empty() && !typing {
        pen.label(x, y0, "Ask the page: an expression in JavaScript, then Enter (Shift+Enter for a new line)", FAINT, false);
    }
    let typed: Vec<&str> = p.input.split('\n').collect();
    // Of more lines than there is room for, those around the typing show.
    let (mut at, mut left) = (0, p.caret);
    for (i, l) in typed.iter().enumerate() {
        let n = l.chars().count();
        if left <= n {
            at = i;
            break;
        }
        left -= n + 1;
    }
    let first = (at + 1).saturating_sub(8);
    let mut caret_x = x;
    for (i, l) in typed.iter().enumerate().skip(first).take(8) {
        let y = y0 + (i - first) as f32 * g.line;
        // A long line shows its end, where the typing is.
        let skip = if i == at { left.saturating_sub(cols.saturating_sub(2)) } else { 0 };
        let shown: String = l.chars().skip(skip).take(cols + 1).collect();
        pen.code(x, y, &shown, TEXT);
        if i == at {
            caret_x = x + (left - skip) as f32 * pen.cw;
            if typing {
                pen.c.fill_rect(caret_x, y + 2.0 * s, caret_x + (1.5 * s).max(1.0), y + g.line - 2.0 * s, EMBER);
            }
            // The first of what could come next, after the typing.
            if let Some(h) = p.hints.as_ref().filter(|_| p.caret == p.input.chars().count()) {
                let rest: String = h.list[h.chosen].chars().skip(h.at).collect();
                pen.code(caret_x + 2.0 * s, y, &rest, FAINT);
            }
        }
    }
    pen.c.restore_clip(old);
    // The names on offer, over the line.
    if let Some(h) = &p.hints {
        let shown = h.list.len().min(8);
        let from = h.chosen.saturating_sub(shown - 1);
        let wide = h.list.iter().skip(from).take(shown).map(|n| n.chars().count()).max().unwrap_or(1) as f32 * pen.cw + 16.0 * s;
        let x0 = (caret_x - h.at as f32 * pen.cw - 8.0 * s).clamp(0.0, (g.w - wide).max(0.0));
        let y0 = foot - shown as f32 * g.line - 2.0 * s;
        pen.c.fill_rect(x0 - 1.0, y0 - 1.0, x0 + wide + 1.0, foot - 1.0, RULE);
        pen.c.fill_rect(x0, y0, x0 + wide, foot - 2.0, Color::WHITE);
        for (i, name) in h.list.iter().enumerate().skip(from).take(shown) {
            let y = y0 + (i - from) as f32 * g.line;
            if i == h.chosen {
                pen.c.fill_rect(x0, y, x0 + wide, y + g.line, EMBER_TINT);
            }
            pen.code(x0 + 8.0 * s, y, name, TEXT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::*;
    use super::*;

    const SAID: &str = "<!DOCTYPE html><title>Told</title><body><p id=x>text</p><script>\nconsole.log('user', {name: 'Ann', tags: ['a', 'b'], get shout() { return 'HEY'; }});\nfor (let i = 0; i < 3; i++) console.log('again');\nconsole.warn('careful'); console.error('bad'); console.debug('quiet'); console.info('fyi');\nconsole.log(document.getElementById('x'));\nfunction deep() { console.trace('here'); }\ndeep();\n</script>";

    fn lines(app: &mut App) -> Vec<String> {
        let g = app.dev_geom().unwrap();
        let p = app.tabs[0].dev.as_ref().unwrap();
        let cw = app.fonts.measure(p.mono, SIZE * g.s, "0");
        let (.., cols, _) = p.console_room(&g, cw);
        p.console_lines(cols).iter().map(|l| format!("{}{}", " ".repeat(l.indent), l.text())).collect()
    }

    /// Press on the first piece of the console that `want` says yes to, scrolling to it if need be.
    fn hit(app: &mut App, want: impl Fn(&Seg) -> bool) {
        let g = app.dev_geom().unwrap();
        let p = app.tabs[0].dev.as_mut().unwrap();
        let cw = app.fonts.measure(p.mono, SIZE * g.s, "0");
        let (top, _, cols, rows) = p.console_room(&g, cw);
        let all = p.console_lines(cols);
        let (i, col) = all
            .iter()
            .enumerate()
            .find_map(|(i, l)| {
                let mut col = l.indent;
                l.segs.iter().find_map(|seg| {
                    let at = col;
                    col += seg.text.chars().count();
                    want(seg).then_some((i, at))
                })
            })
            .unwrap_or_else(|| panic!("nothing like that in {:?}", all.iter().map(|l| l.text()).collect::<Vec<_>>()));
        p.back = (all.len() - 1 - i).min(all.len().saturating_sub(rows));
        let start = (all.len() - p.back).saturating_sub(rows);
        press(app, GUTTER * g.s + (col as f32 + 0.5) * cw, top + ((i - start) as f32 + 0.5) * g.line);
        app.dev_wait();
    }

    fn switch(app: &mut App, which: Switch) {
        let g = app.dev_geom().unwrap();
        let at = switches(&mut app.fonts, app.ui_font, &g).into_iter().find(|s| s.0 == which).unwrap();
        press(app, at.1 + 4.0, g.body + g.line / 2.0);
    }

    fn ask(app: &mut App, code: &str) -> String {
        typed(app, code);
        assert!(named(app, NamedKey::Enter));
        app.dev_wait();
        panel(app).messages.last().unwrap().text.clone()
    }

    #[test]
    fn what_was_said_opens_and_leads_to_where_it_is_from() {
        crate::devtools::watch_all();
        let mut app = living(SAID);
        chord(&mut app, "j");
        app.dev_wait();
        let said = lines(&mut app);
        assert!(said[0].starts_with("user \u{25b8} {name: \"Ann\""), "{said:?}");
        // Said three times running, it is one line that says so.
        let again = panel(&app).messages.iter().position(|m| m.text == "again").unwrap();
        assert_eq!((panel(&app).counts[again], said.iter().filter(|l| *l == "again").count()), (3, 1));
        // A press on the arrow of an object shows what is in it; what is in that opens too.
        hit(&mut app, |s| matches!(s.hot, Some(Hot::Open(_))));
        let said = lines(&mut app);
        assert!(said[0].starts_with("user \u{25be} {"), "{said:?}");
        assert_eq!(said[1], "    name: \"Ann\"", "{said:?}");
        assert!(said[2].starts_with("  \u{25b8} tags: "), "{said:?}");
        hit(&mut app, |s| matches!(s.hot, Some(Hot::Open(_))) && s.text.starts_with('\u{25b8}'));
        let said = lines(&mut app);
        assert_eq!(said[3..5], ["      0: \"a\"", "      1: \"b\""], "{said:?}");
        // What is worked out only when asked for is, on a press.
        assert!(said.iter().any(|l| l.trim() == "shout: (...)"), "{said:?}");
        hit(&mut app, |s| matches!(s.hot, Some(Hot::Getter(..))));
        let said = lines(&mut app);
        assert!(said.iter().any(|l| l.trim() == "shout: \"HEY\""), "{said:?}");
        app.render(900, 700);
        // A press on the arrow again closes it.
        hit(&mut app, |s| matches!(s.hot, Some(Hot::Open(_))));
        assert!(lines(&mut app)[1].starts_with("again"));
        // A trace says where it was called from, and a line of it leads there.
        let said = lines(&mut app);
        assert!(said.iter().any(|l| l.trim_start().starts_with("at deep")), "{said:?}");
        hit(&mut app, |s| matches!(&s.hot, Some(Hot::Source(_))) && s.text.contains("at deep"));
        app.dev_wait();
        let p = panel(&app);
        assert_eq!((p.pane, p.source, p.mark), (Pane::Sources, Some(0), Some(6)));
        assert!(p.text[5].contains("console.trace"));
        app.render(900, 700);
        // An element that was said leads to itself in the tree.
        show(&mut app, Pane::Console);
        hit(&mut app, |s| matches!(s.hot, Some(Hot::Node(_))));
        let p = panel(&app);
        assert_eq!((p.pane, p.detail.as_ref().map(|d| d.path.as_str())), (Pane::Elements, Some("html > body > p#x")));
        assert!(p.rows.iter().any(|r| r.text() == "<p id=\"x\">text</p>"));
    }

    #[test]
    fn the_console_is_filtered_and_keeps_its_log_if_told_to() {
        crate::devtools::watch_all();
        let mut app = living(&SAID.replace("Told", "Sieve"));
        chord(&mut app, "j");
        app.dev_wait();
        let has = |app: &mut App, what: &str| lines(app).iter().any(|l| l == what);
        assert!(has(&mut app, "bad") && has(&mut app, "careful") && has(&mut app, "quiet") && has(&mut app, "fyi") && has(&mut app, "again"));
        // Each kind of message is shown or not.
        switch(&mut app, Switch::Level(0));
        assert!(!has(&mut app, "bad") && has(&mut app, "careful"));
        switch(&mut app, Switch::Level(1));
        switch(&mut app, Switch::Level(3));
        assert!(!has(&mut app, "careful") && !has(&mut app, "quiet") && has(&mut app, "fyi"));
        switch(&mut app, Switch::Level(2));
        assert_eq!(lines(&mut app), Vec::<String>::new());
        app.render(900, 700);
        for i in 0..4 {
            switch(&mut app, Switch::Level(i));
        }
        // Only what holds the words typed into the filter is shown, whatever their case.
        switch(&mut app, Switch::Filter);
        typed(&mut app, "CARE");
        assert_eq!(lines(&mut app), ["careful"]);
        app.render(900, 700);
        assert!(named(&mut app, NamedKey::Enter));
        assert!(panel(&app).edit.is_none());
        assert_eq!(ask(&mut app, "'care' + 1"), "\"care1\"");
        assert_eq!(lines(&mut app), ["careful", "'care' + 1", "\"care1\""]);
        switch(&mut app, Switch::Filter);
        for _ in 0..4 {
            named(&mut app, NamedKey::Backspace);
        }
        assert!(named(&mut app, NamedKey::Escape));
        assert!(has(&mut app, "bad"));
        // Going to another page clears what was said, unless the log is kept.
        go(&mut app, "<!DOCTYPE html><title>Sieve 2</title><script>console.log('second')</script>");
        assert_eq!(panel(&app).messages.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["second"]);
        switch(&mut app, Switch::Preserve);
        assert!(panel(&app).preserve);
        go(&mut app, "<!DOCTYPE html><title>Sieve 3</title><script>console.log('third')</script>");
        let said: Vec<&str> = panel(&app).messages.iter().map(|m| m.text.as_str()).collect();
        assert_eq!((said[0], said[2], said.len()), ("second", "third", 3), "{said:?}");
        assert!(said[1].starts_with("Navigated to data:text/html"), "{said:?}");
    }

    #[test]
    fn the_line_offers_what_could_come_next_and_knows_the_tools_own_words() {
        crate::devtools::watch_all();
        let mut app = living(&SAID.replace("Told", "Line"));
        chord(&mut app, "j");
        app.dev_wait();
        // Names are offered as they are typed: Tab or Right takes the first.
        typed(&mut app, "docu");
        app.dev_wait();
        let h = panel(&app).hints.as_ref().expect("names are offered");
        assert_eq!((h.list[0].as_str(), h.at), ("document", 4));
        app.render(900, 700);
        assert!(named(&mut app, NamedKey::Tab));
        assert_eq!((panel(&app).input.as_str(), panel(&app).caret), ("document", 8));
        typed(&mut app, ".tit");
        app.dev_wait();
        assert_eq!(panel(&app).hints.as_ref().map(|h| h.list[0].as_str()), Some("title"));
        assert!(named(&mut app, NamedKey::ArrowRight));
        assert_eq!(panel(&app).input, "document.title");
        assert!(named(&mut app, NamedKey::Enter));
        app.dev_wait();
        assert_eq!(panel(&app).messages.last().unwrap().text, "\"Line\"");
        // The arrows choose among them, and then Enter takes the one chosen; Escape puts them away.
        typed(&mut app, "document.query");
        app.dev_wait();
        let list = panel(&app).hints.as_ref().unwrap().list.clone();
        assert_eq!(list[..2], ["querySelector", "querySelectorAll"], "{list:?}");
        assert!(named(&mut app, NamedKey::ArrowDown));
        app.render(900, 700);
        assert!(named(&mut app, NamedKey::Enter));
        assert_eq!(panel(&app).input, "document.querySelectorAll");
        typed(&mut app, "('p').len");
        app.dev_wait();
        assert!(panel(&app).hints.is_some());
        assert!(named(&mut app, NamedKey::Escape));
        assert!(panel(&app).hints.is_none() && panel(&app).focus);
        typed(&mut app, "gth");
        app.dev_wait();
        assert_eq!(ask(&mut app, ""), "1");
        // Shift+Enter makes another line of what is asked.
        typed(&mut app, "1 +");
        app.mods = ModifiersState::SHIFT;
        assert!(named(&mut app, NamedKey::Enter));
        app.mods = ModifiersState::empty();
        assert_eq!(ask(&mut app, "2"), "3");
        let n = panel(&app).messages.len();
        assert_eq!(panel(&app).messages[n - 2].text, "1 +\n2");
        app.render(900, 700);
        // The last answer, the page's elements by selector, and what is awaited.
        assert_eq!(ask(&mut app, "$_ * 2"), "6");
        assert_eq!(ask(&mut app, "$('p').id + $$('p').length"), "\"x1\"");
        assert_eq!(ask(&mut app, "await Promise.resolve(7)"), "7");
        // `copy` puts text where it can be pasted from; `inspect` shows an element in the tree, which is then `$0`.
        ask(&mut app, "copy($('p').id)");
        assert_eq!(panel(&app).copied.as_deref(), Some("x"));
        ask(&mut app, "inspect($('p'))");
        app.dev_wait();
        assert_eq!((panel(&app).pane, panel(&app).detail.as_ref().map(|d| d.path.as_str())), (Pane::Elements, Some("html > body > p#x")));
        show(&mut app, Pane::Console);
        assert_eq!(ask(&mut app, "$0.textContent"), "\"text\"");
        // `clear()` empties it.
        ask(&mut app, "clear()");
        assert!(!panel(&app).messages.iter().any(|m| m.text == "again"), "{:?}", panel(&app).messages.iter().map(|m| &m.text).collect::<Vec<_>>());
    }
}
