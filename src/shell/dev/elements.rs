//! The elements pane: the document as a tree in which attributes, text and markup are changed
//! where they are shown, and beside it the styles of the element in hand, each declaration to be
//! turned off, rewritten or added to, or what the styles come to and which rule settled it.

use super::*;
use crate::devtools::{Change, Target, ACTIVE, FOCUS, HOVER};

/// What of a row of the tree lies under the pointer.
#[derive(Clone, PartialEq, Debug)]
pub(super) enum Spot {
    Attr(String),
    Text,
    Tag,
    Other,
}

/// What lies at a column of a row, and at which column each attribute, the text and the end of the opening tag begin.
fn spots(row: &Row) -> Vec<(Spot, usize, usize)> {
    let mut out = Vec::new();
    let (mut col, mut attr) = (0, None::<String>);
    for (tint, text) in &row.parts {
        let n = text.chars().count();
        let spot = match tint {
            Tint::Name => {
                attr = Some(text.trim().to_string());
                // The space before the name is not the name.
                out.push((Spot::Other, col, col + 1));
                out.push((Spot::Attr(text.trim().to_string()), col + 1, col + n));
                col += n;
                continue;
            }
            Tint::Value => attr.clone().map_or(Spot::Other, Spot::Attr),
            // The marks around an attribute's value are of the attribute; the tag's own end it.
            Tint::Mark if attr.is_some() && text != ">" => attr.clone().map_or(Spot::Other, Spot::Attr),
            Tint::Mark => {
                attr = None;
                Spot::Other
            }
            Tint::Text => Spot::Text,
            Tint::Tag => Spot::Tag,
            Tint::Note => Spot::Other,
        };
        out.push((spot, col, col + n));
        col += n;
    }
    out
}

/// A line of the side of the pane.
#[derive(Clone, PartialEq, Debug)]
pub(super) enum Side {
    Group(String),
    Media(String),
    Head(usize),
    Decl(usize, usize),
    /// A declaration being written that its rule does not have yet.
    New(usize),
    Close(usize),
    Gap(usize),
    /// The selector of a rule being made.
    NewRule,
    Computed(usize),
    Plain(String),
}

pub(super) fn side_lines(d: &Detail, computed: bool, edit: Option<&What>) -> Vec<Side> {
    let mut out = Vec::new();
    if computed {
        out.extend((0..d.computed.len()).map(Side::Computed));
        if d.computed.is_empty() {
            out.push(Side::Plain("Only elements have a style.".into()));
        }
        return out;
    }
    if edit == Some(&What::NewRule) {
        out.push(Side::NewRule);
    }
    let mut group = "";
    for (i, r) in d.rules.iter().enumerate() {
        if r.group != group {
            group = &r.group;
            out.push(Side::Group(r.group.clone()));
        }
        if !r.media.is_empty() {
            out.push(Side::Media(r.media.clone()));
        }
        out.push(Side::Head(i));
        out.extend((0..r.decls.len()).map(|k| Side::Decl(i, k)));
        if matches!(edit, Some(What::DeclName { rule, decl: None } | What::DeclValue { rule, decl: None, .. }) if *rule == i) {
            out.push(Side::New(i));
        }
        out.push(Side::Close(i));
        out.push(Side::Gap(i));
    }
    if d.rules.is_empty() {
        out.push(Side::Plain("Only elements have styles.".into()));
    }
    out
}

/// Not a state: whether the lines of a container are kept on the page.
const LINES: u8 = 128;

/// The states an element can be taken to be in, and the making of a rule: where each lies over the side.
/// Of a flex or grid container also what keeps its lines on the page.
fn toggles(fonts: &mut Fonts, ui: usize, g: &Geom, container: &'static str) -> Vec<(u8, &'static str, f32, f32)> {
    let mut x = g.w - 12.0 * g.s;
    let mut out = Vec::new();
    for (bit, name) in [(0, "+ rule"), (FOCUS, ":focus"), (ACTIVE, ":active"), (HOVER, ":hover"), (LINES, container)].into_iter().filter(|t| !t.1.is_empty()) {
        let w = fonts.measure(ui, 11.5 * g.s, name);
        out.push((bit, name, x - w - 4.0 * g.s, x + 4.0 * g.s));
        x -= w + 14.0 * g.s;
    }
    out
}

impl Panel {
    /// Where the tree lies under the bar: its top and foot, and how many rows fit. A line over it is for searching, one under it for the way down to the element in hand.
    pub(super) fn tree_room(&self, g: &Geom) -> (f32, f32, usize) {
        let top = g.body + if self.search.is_some() { g.line } else { 0.0 };
        let foot = g.bottom - if self.detail.is_some() { g.line } else { 0.0 };
        (top, foot, (((foot - top) / g.line) as usize).max(1))
    }

    /// Where the lines of the side begin.
    fn side_top_y(&self, g: &Geom) -> f32 {
        let y = g.body + 2.0 * g.line + 6.0 * g.s;
        match &self.detail {
            Some(d) if self.computed && d.rect.is_some() && g.bottom - y > 210.0 * g.s => y + 132.0 * g.s,
            Some(d) if self.computed && (d.rect.is_some() || !d.computed.is_empty()) => y + g.line,
            _ => y,
        }
    }

    /// The crumbs under the tree as they fit in `cols` characters: each with the column it begins at.
    fn crumbs(&self, cols: usize) -> Vec<(NodeId, String, usize)> {
        let Some(d) = &self.detail else { return Vec::new() };
        let mut keep = d.crumbs.len();
        let mut used = 0;
        // Of a way too long to show, its end.
        while keep > 0 {
            let n = d.crumbs[keep - 1].1.chars().count() + 3;
            if used + n > cols && keep < d.crumbs.len() {
                break;
            }
            used += n;
            keep -= 1;
        }
        let mut col = 0;
        d.crumbs[keep..]
            .iter()
            .map(|(n, name)| {
                let at = col;
                col += name.chars().count() + 3;
                (*n, name.clone(), at)
            })
            .collect()
    }
}

impl App {
    /// A press on the elements pane.
    pub(super) fn elements_press(&mut self, g: Geom, x: f32, y: f32) {
        let s = g.s;
        let side = g.side();
        let twice_within = std::time::Duration::from_millis(450);
        let alt = self.mods.alt_key();
        let Some(p) = self.tabs[self.active].dev.as_mut() else { return };
        let over = toggles(&mut self.fonts, self.ui_font, &g, p.detail.as_ref().map_or("", |d| d.container));
        let cw = self.fonts.measure(p.mono, SIZE * s, "0").max(1.0);
        let mut asks = Vec::new();
        let mut goto = None;
        if x < side {
            let (top, foot, _) = p.tree_room(&g);
            if y < top {
                // The line for searching the tree.
                let text = p.search.clone().unwrap_or_default();
                p.edit = Some(Edit { what: What::Search, caret: text.chars().count(), text });
            } else if y >= foot {
                let col = ((x - 12.0 * s) / cw).max(0.0) as usize;
                if let Some((n, ..)) = p.crumbs(((side - 24.0 * s) / cw) as usize).into_iter().rev().find(|c| col >= c.2) {
                    (p.selected, p.reveal) = (Some(n), true);
                    asks.push(Ask::Select(n));
                }
            } else {
                let at = p.tree_top + ((y - top) / g.line) as usize;
                if let Some(r) = p.rows.get(at) {
                    let arrow = 6.0 * s + r.depth as f32 * 12.0 * s;
                    let now = std::time::Instant::now();
                    let twice = p.last_click.is_some_and(|(t, i)| i == at && now - t < twice_within);
                    p.last_click = Some((now, at));
                    let on_arrow = x >= arrow - 4.0 * s && x < arrow + 14.0 * s;
                    // Twice on something that can be changed changes it; twice elsewhere opens the row, as a press on its arrow does.
                    let col = ((x - (21.0 * s + r.depth as f32 * 12.0 * s)) / cw).floor() as i64;
                    let spot = spots(r).into_iter().find(|sp| col >= sp.1 as i64 && col < sp.2 as i64).map_or(Spot::Other, |sp| sp.0);
                    let target = match spot {
                        _ if !twice || r.closing || on_arrow => None,
                        Spot::Attr(name) => Some(Target::Attr(r.node, name)),
                        Spot::Text => Some(Target::Text(r.node)),
                        Spot::Tag => Some(Target::Html(r.node)),
                        Spot::Other => None,
                    };
                    if let Some(t) = target {
                        asks.push(Ask::Begin(t));
                    } else if r.open.is_some() && (twice || on_arrow) {
                        asks.push(if alt { Ask::ToggleAll(r.node) } else { Ask::Toggle(r.node) });
                    }
                    if !r.closing || r.node != crate::dom::Dom::ROOT {
                        p.selected = Some(r.node);
                        asks.push(Ask::Select(r.node));
                    }
                }
            }
        } else if y < g.body + 2.0 * g.line {
            if y >= g.body + g.line {
                // The words over the side: the rules or what they come to, the states, a rule to make.
                let node = p.detail.as_ref().filter(|d| !d.computed.is_empty()).map(|d| d.node);
                match (over.into_iter().find(|t| x >= t.2 && x < t.3), node) {
                    (Some((0, ..)), Some(_)) => {
                        let text = p.detail.as_ref().and_then(|d| d.crumbs.last()).map(|c| c.1.clone()).unwrap_or_default();
                        (p.computed, p.side_top) = (false, 0);
                        p.edit = Some(Edit { what: What::NewRule, caret: text.chars().count(), text });
                    }
                    (Some((LINES, ..)), Some(n)) => asks.push(Ask::Outline(n)),
                    (Some((bit, ..)), Some(n)) => asks.push(Ask::Force(n, bit)),
                    (Some(_), None) => {}
                    (None, _) => {
                        p.computed = x >= side + 76.0 * s;
                        p.side_top = 0;
                    }
                }
            }
        } else if let Some(d) = p.detail.as_deref() {
            let lines = side_lines(d, p.computed, p.edit.as_ref().map(|e| &e.what));
            let top = p.side_top_y(&g);
            let x0 = side + 12.0 * s;
            let line = if y >= top { lines.get(p.side_top + ((y - top) / g.line) as usize) } else { None };
            let can = |r: usize| d.rules[r].key.is_some();
            match line {
                Some(Side::Head(r)) => {
                    let rule = &d.rules[*r];
                    let w = self.fonts.measure(self.ui_font, 11.5 * s, &rule.place());
                    if x >= g.w - w - 20.0 * s && rule.source.is_some() {
                        goto = Some((rule.source, rule.place()));
                    }
                }
                Some(Side::Decl(r, k)) if can(*r) => {
                    let decl = &d.rules[*r].decls[*k];
                    let name_end = x0 + 18.0 * s + (decl.name.chars().count() as f32 + 1.0) * cw;
                    if x < x0 + 15.0 * s {
                        asks.push(Ask::Style(d.node, Change::Toggle { rule: *r, decl: *k }));
                    } else if x < name_end {
                        p.edit = Some(Edit { what: What::DeclName { rule: *r, decl: Some(*k) }, caret: decl.name.chars().count(), text: decl.name.clone() });
                    } else {
                        let text = format!("{}{}", decl.value, if decl.important { " !important" } else { "" });
                        p.edit = Some(Edit { what: What::DeclValue { rule: *r, decl: Some(*k), name: decl.name.clone() }, caret: text.chars().count(), text });
                    }
                }
                Some(Side::Close(r) | Side::Gap(r)) if can(*r) => p.edit = Some(Edit { what: What::DeclName { rule: *r, decl: None }, text: String::new(), caret: 0 }),
                _ => {}
            }
        }
        for a in asks {
            self.dev_ask(a);
        }
        if let Some((source, place)) = goto {
            self.dev_goto(source, &place);
        }
    }

    /// What was typed into a field of the elements pane is done with: write it where it belongs.
    /// With `on`, the next thing to write is begun: after a name its value, after a value another declaration.
    pub(super) fn elements_commit(&mut self, e: Edit, on: bool) {
        let Some(p) = self.tabs[self.active].dev.as_mut() else { return };
        let Some(node) = p.detail.as_ref().map(|d| d.node).or(p.selected) else { return };
        let text = e.text.trim().to_string();
        let raw = if e.what_is_markup() { e.text.clone() } else { text.clone() };
        let mut asks = Vec::new();
        // A name and its value typed in one go.
        let whole = |t: &str| t.split_once(':').map(|(n, v)| (n.trim().to_string(), v.trim().to_string())).filter(|(n, v)| !n.is_empty() && !v.is_empty());
        match e.what {
            What::Tree(target) => {
                let next = match &target {
                    Target::Attr(n, _) | Target::NewAttr(n) if on => Some(*n),
                    _ => None,
                };
                // Attributes to add, of which there are none, add nothing.
                if !(matches!(target, Target::NewAttr(_)) && text.is_empty()) {
                    asks.push(Ask::Commit(target, raw));
                }
                p.edit = next.map(|n| Edit { what: What::Tree(Target::NewAttr(n)), text: String::new(), caret: 0 });
            }
            What::NewRule => {
                if !text.is_empty() {
                    asks.push(Ask::Style(node, Change::NewRule(text)));
                }
            }
            What::DeclName { rule, decl } => match (whole(&text), decl) {
                (Some((name, value)), Some(decl)) => asks.push(Ask::Style(node, Change::Set { rule, decl, name, value })),
                (Some((name, value)), None) => {
                    asks.push(Ask::Style(node, Change::Add { rule, name, value }));
                    if on {
                        p.edit = Some(Edit { what: What::DeclName { rule, decl: None }, text: String::new(), caret: 0 });
                    }
                }
                (None, Some(decl)) => {
                    let old = p.detail.as_ref().and_then(|d| d.rules.get(rule)?.decls.get(decl).cloned());
                    let value = old.map(|o| format!("{}{}", o.value, if o.important { " !important" } else { "" })).unwrap_or_default();
                    if on && !text.is_empty() {
                        // On to its value; both are written when that is done.
                        p.edit = Some(Edit { what: What::DeclValue { rule, decl: Some(decl), name: text }, caret: value.chars().count(), text: value });
                    } else {
                        asks.push(Ask::Style(node, Change::Set { rule, decl, name: text, value }));
                    }
                }
                (None, None) if !text.is_empty() => p.edit = Some(Edit { what: What::DeclValue { rule, decl: None, name: text }, text: String::new(), caret: 0 }),
                (None, None) => {}
            },
            What::DeclValue { rule, decl, name } => {
                match decl {
                    Some(decl) => asks.push(Ask::Style(node, Change::Set { rule, decl, name, value: text })),
                    None if !text.is_empty() => asks.push(Ask::Style(node, Change::Add { rule, name, value: text })),
                    None => {}
                }
                if on {
                    p.edit = Some(Edit { what: What::DeclName { rule, decl: None }, text: String::new(), caret: 0 });
                }
            }
            _ => {}
        }
        for a in asks {
            self.dev_ask(a);
        }
    }

    /// A key went down in the tree with nothing being typed. Answers whether it was the tree's.
    pub(super) fn elements_key(&mut self, g: &Geom, key: &Key, typed: &str, ctrl: bool) -> bool {
        let Some(p) = self.tabs[self.active].dev.as_mut() else { return false };
        let (.., rows) = p.tree_room(g);
        let page = rows.saturating_sub(2).max(1);
        let at = p.row_of_selected();
        let mut asks = Vec::new();
        let step = |from: Option<usize>, down: bool, rows: &[Row]| -> Option<usize> {
            let mut i = from.map_or(Some(0), |i| if down { Some(i + 1) } else { i.checked_sub(1) })?;
            while rows.get(i)?.closing {
                i = if down { i + 1 } else { i.checked_sub(1)? };
            }
            Some(i)
        };
        let mut go = None;
        let took = match key {
            Key::Character(c) if ctrl && c.eq_ignore_ascii_case("f") => {
                let text = p.search.clone().unwrap_or_default();
                p.search = Some(text.clone());
                p.edit = Some(Edit { what: What::Search, caret: text.chars().count(), text });
                true
            }
            _ if ctrl => false,
            Key::Named(NamedKey::ArrowDown) => {
                go = step(at, true, &p.rows);
                true
            }
            Key::Named(NamedKey::ArrowUp) => {
                go = step(at, false, &p.rows);
                true
            }
            Key::Named(NamedKey::ArrowRight) => {
                match at.map(|i| &p.rows[i]) {
                    Some(r) if r.open == Some(false) => asks.push(Ask::Toggle(r.node)),
                    Some(_) => go = step(at, true, &p.rows),
                    None => {}
                }
                true
            }
            Key::Named(NamedKey::ArrowLeft) => {
                match at.map(|i| (i, &p.rows[i])) {
                    Some((_, r)) if r.open == Some(true) => asks.push(Ask::Toggle(r.node)),
                    // On to what it is in.
                    Some((i, r)) => go = p.rows[..i].iter().rposition(|o| o.depth < r.depth && !o.closing),
                    None => {}
                }
                true
            }
            Key::Named(NamedKey::PageDown) => {
                p.tree_top += page;
                true
            }
            Key::Named(NamedKey::PageUp) => {
                p.tree_top = p.tree_top.saturating_sub(page);
                true
            }
            // Enter changes the first thing of the row that can be changed; F2 the whole of it, as markup.
            Key::Named(NamedKey::Enter) => {
                if let Some(r) = at.map(|i| &p.rows[i]) {
                    let first = spots(r).into_iter().find_map(|sp| match sp.0 {
                        Spot::Attr(name) => Some(Target::Attr(r.node, name)),
                        Spot::Text if r.parts.first().is_some_and(|f| f.1 == "\"") => Some(Target::Text(r.node)),
                        _ => None,
                    });
                    match first {
                        Some(t) => asks.push(Ask::Begin(t)),
                        None if r.parts.iter().any(|x| x.0 == Tint::Tag) => p.edit = Some(Edit { what: What::Tree(Target::NewAttr(r.node)), text: String::new(), caret: 0 }),
                        None => {}
                    }
                }
                true
            }
            Key::Named(NamedKey::F2) => {
                asks.extend(p.selected.map(|n| Ask::Begin(Target::Html(n))));
                true
            }
            Key::Named(NamedKey::Delete | NamedKey::Backspace) => {
                if let Some(i) = at {
                    asks.push(Ask::Remove(p.rows[i].node));
                    // What came before it is in hand next.
                    go = step(Some(i), false, &p.rows).filter(|&k| k != i);
                }
                true
            }
            // `s` brings the element into view in the page.
            Key::Character(c) if c.eq_ignore_ascii_case("s") => {
                asks.extend(p.selected.map(Ask::Show));
                true
            }
            _ => !typed.is_empty(),
        };
        if let Some(r) = go.and_then(|i| p.rows.get(i)) {
            (p.selected, p.reveal) = (Some(r.node), true);
            asks.push(Ask::Select(r.node));
        }
        for a in asks {
            self.dev_ask(a);
        }
        took
    }
}

impl Edit {
    /// Markup is written as typed; anything else without the space around it.
    fn what_is_markup(&self) -> bool {
        matches!(self.what, What::Tree(Target::Html(_) | Target::Text(_)))
    }
}

pub(super) fn draw_elements(pen: &mut Pen, g: &Geom, p: &mut Panel) {
    let s = g.s;
    let side = g.side();
    let (top, foot, rows) = p.tree_room(g);
    // The tree.
    p.tree_top = p.tree_top.min(p.rows.len().saturating_sub(rows.min(p.rows.len()).max(1)));
    let chosen = p.row_of_selected();
    if let (true, Some(i)) = (std::mem::take(&mut p.reveal), chosen) {
        if i < p.tree_top || i >= p.tree_top + rows {
            p.tree_top = i.saturating_sub(rows / 3);
        }
    }
    let typing = p.edit.as_ref().and_then(|e| if let What::Tree(t) = &e.what { Some((t, e)) } else { None });
    let old = pen.c.set_clip(0.0, top, side, foot);
    let mut boxed = None;
    for (i, r) in p.rows.iter().enumerate().skip(p.tree_top).take(rows + 1) {
        let y = top + (i - p.tree_top) as f32 * g.line;
        if Some(i) == chosen {
            pen.c.fill_rect(0.0, y, side, y + g.line, EMBER_TINT);
        } else if p.found.contains(&r.node) && !r.closing {
            pen.c.fill_rect(0.0, y, side, y + g.line, AMBER_BG);
        }
        let ax = 12.0 * s + r.depth as f32 * 12.0 * s;
        let mid = y + g.line / 2.0;
        match r.open {
            Some(true) => pen.c.fill_poly(&[(ax - 4.0 * s, mid - 2.5 * s), (ax + 4.0 * s, mid - 2.5 * s), (ax, mid + 3.0 * s)], MUTED),
            Some(false) => pen.c.fill_poly(&[(ax - 2.5 * s, mid - 4.0 * s), (ax + 3.0 * s, mid), (ax - 2.5 * s, mid + 4.0 * s)], MUTED),
            None => {}
        }
        let x0 = ax + 9.0 * s;
        let mut x = x0;
        for (tint, text) in &r.parts {
            let ink = match tint {
                Tint::Mark => MUTED,
                Tint::Tag => PURPLE,
                Tint::Name => BROWN,
                Tint::Value => BLUE,
                Tint::Text => TEXT,
                Tint::Note => GREEN,
            };
            x += pen.code(x, y, text, ink);
            if x > side {
                break;
            }
        }
        // Something of this row is being written anew: where its box goes.
        if let Some((target, _)) = typing.filter(|t| !r.closing && boxed.is_none() && matches!(t.0, Target::Attr(n, _) | Target::NewAttr(n) | Target::Text(n) | Target::Html(n) if *n == r.node)) {
            let at = spots(r).into_iter().find(|sp| match (target, &sp.0) {
                (Target::Attr(_, name), Spot::Attr(a)) => a == name,
                (Target::Text(_), Spot::Text) => true,
                _ => false,
            });
            let end = r.parts.iter().take_while(|part| part.1 != ">").map(|part| part.1.chars().count()).sum::<usize>();
            let col = match target {
                Target::Html(_) => 0,
                Target::NewAttr(_) => end + 1,
                _ => at.map_or(end + 1, |sp| sp.1),
            };
            boxed = Some((x0 + col as f32 * pen.cw, y));
        }
    }
    if p.rows.is_empty() {
        pen.label(12.0 * s, top + 4.0 * s, "There is no document to show yet.", MUTED, false);
    }
    if let (Some((x, y)), Some((target, e))) = (boxed, typing) {
        match target {
            Target::Html(_) => {
                let lines = e.text.split('\n').count().clamp(3, 14) as f32;
                let y1 = (y + lines * g.line + 4.0 * s).min(foot);
                pen.area(x.min(side - 200.0 * s).max(8.0 * s), y1 - lines * g.line - 4.0 * s, side - 8.0 * s, y1, &e.text, e.caret);
            }
            _ => pen.field(x.min(side - 120.0 * s).max(8.0 * s), y, side - 8.0 * s, g.line, &e.text, Some(e.caret), ""),
        }
    }
    pen.c.restore_clip(old);
    pen.thumb(side, top, foot, p.tree_top, rows, p.rows.len());
    // Over the tree, the line to search it with; under it, the way down to the element in hand.
    if let Some(text) = &p.search {
        pen.c.fill_rect(0.0, g.body, side, top, PAPER);
        pen.c.fill_rect(0.0, top - 1.0, side, top, RULE);
        let e = p.edit.as_ref().filter(|e| e.what == What::Search);
        let (text, caret) = e.map_or((text.as_str(), None), |e| (e.text.as_str(), Some(e.caret)));
        pen.field(12.0 * s, g.body + 1.0, side - 110.0 * s, g.line - 3.0, text, caret, "Find by text or selector");
        let said = if text.is_empty() { String::new() } else if p.found.is_empty() { "none".to_string() } else { format!("{} of {}", p.found_at + 1, p.found.len()) };
        pen.label(side - 100.0 * s, g.body, &said, MUTED, false);
    }
    if p.detail.is_some() {
        pen.c.fill_rect(0.0, foot, side, g.bottom, PAPER);
        pen.c.fill_rect(0.0, foot, side, foot + 1.0, RULE);
        let old = pen.c.set_clip(0.0, foot, side, g.bottom);
        let crumbs = p.crumbs(((side - 24.0 * s) / pen.cw) as usize);
        let last = crumbs.len().saturating_sub(1);
        for (i, (_, name, col)) in crumbs.iter().enumerate() {
            let x = 12.0 * s + *col as f32 * pen.cw;
            let w = pen.code(x, foot, name, if i == last { TEXT } else { MUTED });
            if i < last {
                pen.code(x + w + pen.cw, foot, "\u{203a}", FAINT);
            }
        }
        pen.c.restore_clip(old);
    }
    pen.c.fill_rect(side, g.body, side + 1.0, g.bottom, RULE);

    // The side: where the element is, and what its style is.
    let x0 = side + 12.0 * s;
    let old = pen.c.set_clip(side + 1.0, g.body, g.w, g.bottom);
    let Some(d) = p.detail.as_deref() else {
        pen.label(x0, g.body + 4.0 * s, "Choose an element of the tree to see its box and its styles.", MUTED, false);
        pen.label(x0, g.body + 4.0 * s + g.line, "Ctrl+Shift+C, or the ring above, picks one out of the page.", MUTED, false);
        pen.c.restore_clip(old);
        return;
    };
    // The way down to it; of a long one, the end.
    let room = ((g.w - x0 - 12.0 * s) / (pen.label_width("abcdefghij") / 10.0)).max(8.0) as usize;
    let n = d.path.chars().count();
    let path: String = if n > room { format!("\u{2026}{}", d.path.chars().skip(n + 1 - room).collect::<String>()) } else { d.path.clone() };
    pen.label(x0, g.body + 2.0 * s, &path, TEXT, true);
    let y = g.body + g.line + 2.0 * s;
    for (i, name) in ["Styles", "Computed"].into_iter().enumerate() {
        let x = x0 + i as f32 * 64.0 * s;
        let on = (i == 1) == p.computed;
        let w = pen.label(x, y, name, if on { TEXT } else { MUTED }, on);
        if on {
            pen.c.fill_rect(x, y + g.line - 2.0 * s, x + w, y + g.line - 0.5 * s, EMBER);
        }
    }
    // The states it can be taken to be in, and the making of a rule for it.
    if !d.computed.is_empty() {
        for (bit, name, a, b) in toggles(pen.fonts, pen.ui, g, d.container) {
            let on = if bit == LINES { d.outlined } else { bit != 0 && d.forced & bit != 0 };
            if on {
                rrect(pen.c, a, y + 2.0 * s, b, y + g.line - 2.0 * s, 3.0 * s, EMBER_TINT);
            }
            pen.label(a + 4.0 * s, y, name, if on { EMBER } else { MUTED }, on);
        }
    }
    let mut y = y + g.line + 4.0 * s;
    pen.c.fill_rect(side + 1.0, y - 2.0 * s, g.w, y - 2.0 * s + 1.0, RULE);

    // With what the styles come to, the box: margin, border, padding and content, each inside the one before.
    if p.computed && d.rect.is_some() && g.bottom - y > 210.0 * s {
        let (bw, bh) = ((g.w - side - 24.0 * s).min(320.0 * s), 124.0 * s);
        let bx = side + ((g.w - side) - bw) / 2.0;
        // Each is this much inside the one before: more to the sides, where the numbers need room.
        let (ring, wide) = (17.0 * s, (bw / 9.0).min(38.0 * s));
        let num = |v: f32| if v == 0.0 { "-".to_string() } else { ((v * 10.0).round() / 10.0).to_string() };
        let layers = [("margin", d.margin, Color { r: 249, g: 204, b: 157, a: 255 }), ("border", d.border, Color { r: 253, g: 221, b: 155, a: 255 }), ("padding", d.padding, Color { r: 195, g: 222, b: 183, a: 255 })];
        let small = 10.0 * s;
        for (k, (name, sides, col)) in layers.iter().enumerate() {
            let (inset, across) = (k as f32 * ring, k as f32 * wide);
            let (l, t, r, b) = (bx + across, y + inset, bx + bw - across, y + bh - inset);
            pen.c.fill_rect(l, t, r, b, *col);
            pen.c.text(pen.fonts, pen.ui, small, l + 4.0 * s, t + small * 1.15, name, MUTED, 0.0);
            let centred = |pen: &mut Pen, cx: f32, base: f32, text: String| {
                let w = pen.fonts.measure(pen.ui, small, &text);
                pen.c.text(pen.fonts, pen.ui, small, cx - w / 2.0, base, &text, TEXT, 0.0);
            };
            let cx = (l + r) / 2.0;
            centred(pen, cx, t + small * 1.15, num(sides[0]));
            centred(pen, cx, b - small * 0.45, num(sides[2]));
            centred(pen, l + wide / 2.0, (t + b) / 2.0 + small * 0.36, num(sides[3]));
            centred(pen, r - wide / 2.0, (t + b) / 2.0 + small * 0.36, num(sides[1]));
        }
        let (l, t, r, b) = (bx + 3.0 * wide, y + 3.0 * ring, bx + bw - 3.0 * wide, y + bh - 3.0 * ring);
        pen.c.fill_rect(l, t, r, b, Color { r: 160, g: 197, b: 232, a: 255 });
        let size = format!("{} \u{d7} {}", num(d.content.0), num(d.content.1));
        let w = pen.fonts.measure(pen.ui, small, &size);
        pen.c.text(pen.fonts, pen.ui, small, (l + r - w) / 2.0, (t + b) / 2.0 + small * 0.36, &size, TEXT, 0.0);
    } else if let (true, Some(r)) = (p.computed, d.rect) {
        let f = |v: f32| ((v * 10.0).round() / 10.0).to_string();
        pen.label(x0, y, &format!("box {} \u{d7} {} at {}, {}", f(r.2 - r.0), f(r.3 - r.1), f(r.0), f(r.1)), MUTED, false);
    } else if p.computed && !d.computed.is_empty() {
        pen.label(x0, y, "It has no box: it is not shown.", MUTED, false);
    }
    y = p.side_top_y(g);

    let what = p.edit.as_ref().map(|e| &e.what);
    let lines = side_lines(d, p.computed, what);
    let shown = (((g.bottom - y) / g.line) as usize).max(1);
    p.side_top = p.side_top.min(lines.len().saturating_sub(shown));
    let clip = pen.c.set_clip(side + 1.0, y, g.w, g.bottom);
    let (nx, right) = (x0 + 18.0 * s, g.w - 14.0 * s);
    for (i, l) in lines.iter().skip(p.side_top).take(shown + 1).enumerate() {
        let ly = y + i as f32 * g.line;
        match l {
            Side::Group(name) => {
                pen.c.fill_rect(side + 1.0, ly, g.w, ly + g.line, PAPER);
                pen.label(x0, ly, name, MUTED, true);
            }
            Side::Media(m) => drop(pen.code(x0, ly, m, MUTED)),
            Side::Head(r) => {
                let rule = &d.rules[*r];
                let end = x0 + pen.code(x0, ly, &rule.selector, if rule.agent { MUTED } else { PURPLE });
                pen.code(end, ly, " {", MUTED);
                // Where it is written: a way to it, if it is one of the page's sources.
                let place = rule.place();
                let w = pen.label_width(&place);
                pen.c.fill_rect(g.w - w - 20.0 * s, ly, g.w, ly + g.line, Color::WHITE);
                pen.label(g.w - w - 14.0 * s, ly, &place, if rule.source.is_some() { BLUE } else { MUTED }, false);
            }
            Side::Decl(r, k) => {
                let (rule, decl) = (&d.rules[*r], &d.rules[*r].decls[*k]);
                let pale = decl.over || decl.off || decl.dim || rule.agent;
                if rule.key.is_some() && !decl.dim {
                    // A box to turn it off and on with.
                    let (bx, by) = (x0 + 3.0 * s, ly + (g.line - 9.0 * s) / 2.0);
                    rrect(pen.c, bx, by, bx + 9.0 * s, by + 9.0 * s, 2.0 * s, if decl.off { FAINT } else { EMBER });
                    if decl.off {
                        rrect(pen.c, bx + s, by + s, bx + 8.0 * s, by + 8.0 * s, 1.5 * s, Color::WHITE);
                    }
                }
                let value = format!("{}{}", decl.value, if decl.important { " !important" } else { "" });
                let mut end = nx + pen.code(nx, ly, &decl.name, if pale { FAINT } else { RED });
                end += pen.code(end, ly, ": ", MUTED);
                let vx = end;
                end += pen.code(end, ly, &value, if pale { FAINT } else { TEXT });
                end += pen.code(end, ly, ";", MUTED);
                if decl.over {
                    pen.c.fill_rect(nx, ly + g.line * 0.52, end, ly + g.line * 0.52 + s.max(1.0), FAINT);
                }
                match p.edit.as_ref() {
                    Some(e) if e.what == (What::DeclName { rule: *r, decl: Some(*k) }) => pen.field(nx, ly, (nx + (e.text.chars().count().max(10) as f32 + 2.0) * pen.cw).min(right), g.line, &e.text, Some(e.caret), ""),
                    Some(e) if matches!(&e.what, What::DeclValue { rule, decl: Some(decl), .. } if rule == r && decl == k) => pen.field(vx, ly, right, g.line, &e.text, Some(e.caret), ""),
                    _ => {}
                }
            }
            Side::New(_) => match p.edit.as_ref() {
                Some(e) if matches!(e.what, What::DeclName { .. }) => pen.field(nx, ly, (nx + (e.text.chars().count().max(14) as f32 + 2.0) * pen.cw).min(right), g.line, &e.text, Some(e.caret), ""),
                Some(Edit { what: What::DeclValue { name, .. }, text, caret }) => {
                    let mut end = nx + pen.code(nx, ly, name, RED);
                    end += pen.code(end, ly, ": ", MUTED);
                    pen.field(end, ly, right, g.line, text, Some(*caret), "");
                }
                _ => {}
            },
            Side::NewRule => {
                if let Some(e) = p.edit.as_ref() {
                    pen.field(x0, ly, right, g.line, &e.text, Some(e.caret), "selector");
                }
            }
            Side::Close(_) => drop(pen.code(x0, ly, "}", MUTED)),
            Side::Gap(_) => {}
            Side::Computed(k) => {
                let (name, value) = &d.computed[*k];
                let mut end = x0 + pen.code(x0, ly, name, RED);
                end += pen.code(end, ly, ": ", MUTED);
                end += pen.code(end, ly, value, TEXT);
                // The rule that settled it, where one did.
                if let Some((_, won)) = d.won.iter().find(|w| w.0 == *name) {
                    let w = pen.label_width(won);
                    if g.w - w - 14.0 * s > end + 10.0 * s {
                        pen.label(g.w - w - 14.0 * s, ly, won, MUTED, false);
                    }
                }
            }
            Side::Plain(t) => drop(pen.code(x0, ly, t, MUTED)),
        }
    }
    pen.c.restore_clip(clip);
    pen.thumb(g.w, y, g.bottom, p.side_top, shown, lines.len());
    pen.c.restore_clip(old);
}

#[cfg(test)]
mod tests {
    use super::super::tests::*;
    use super::*;

    const DOC: &str = "<!DOCTYPE html><title>Edit</title><style>p { color: red; margin-top: 4px }\n#x:hover { color: blue }</style><body><div id=d><p id=x class=a>text</p><span>more <b>bold</b></span></div>";

    /// Where a piece of a row of the tree is drawn.
    fn place(app: &mut App, g: &Geom, row: &str, piece: &str) -> (f32, f32) {
        let p = app.tabs[0].dev.as_ref().unwrap();
        let i = p.rows.iter().position(|r| r.text().starts_with(row)).unwrap_or_else(|| panic!("no row {row} in {:?}", rows(app)));
        let r = &p.rows[i];
        let col = r.text().find(piece).unwrap();
        let (top, ..) = p.tree_room(g);
        let y = top + ((i - p.tree_top) as f32 + 0.5) * g.line;
        let cw = app.fonts.measure(p.mono, SIZE * g.s, "0");
        (21.0 * g.s + r.depth as f32 * 12.0 * g.s + (col as f32 + 0.5) * cw, y)
    }

    fn rows(app: &App) -> Vec<String> {
        panel(app).rows.iter().map(|r| r.text()).collect()
    }

    fn twice(app: &mut App, at: (f32, f32)) {
        press(app, at.0, at.1);
        press(app, at.0, at.1);
        app.dev_wait();
    }

    fn field(app: &App) -> (String, usize) {
        let e = panel(app).edit.as_ref().expect("something is being typed into");
        (e.text.clone(), e.caret)
    }

    fn rub(app: &mut App, n: usize) {
        for _ in 0..n {
            assert!(named(app, NamedKey::Backspace));
        }
    }

    fn enter(app: &mut App) {
        assert!(named(app, NamedKey::Enter));
        app.dev_wait();
    }

    /// The tools with the tree open as far as the paragraph, which is in hand.
    fn opened(title: &str) -> (App, Geom) {
        crate::devtools::watch_all();
        let mut app = living(&DOC.replace("Edit", title));
        named(&mut app, NamedKey::F12);
        let g = show(&mut app, Pane::Elements);
        let (_, y) = place(&mut app, &g, "<div", "<div");
        press(&mut app, 500.0, y);
        app.dev_wait();
        named(&mut app, NamedKey::ArrowRight);
        app.dev_wait();
        let (_, y) = place(&mut app, &g, "<p", "<p");
        press(&mut app, 500.0, y);
        app.dev_wait();
        assert_eq!(panel(&app).detail.as_ref().unwrap().path, "html > body > div#d > p#x.a");
        (app, g)
    }

    #[test]
    fn what_the_tree_shows_is_changed_where_it_is_shown() {
        let (mut app, g) = opened("Tree");
        // Two presses on an attribute: it is typed over, and Enter writes it into the page.
        let at = place(&mut app, &g, "<p", "id=");
        twice(&mut app, at);
        assert_eq!(field(&app), ("id=\"x\"".to_string(), 6));
        rub(&mut app, 2);
        typed(&mut app, "y\"");
        app.render(900, 700);
        enter(&mut app);
        assert!(panel(&app).edit.is_none());
        assert!(rows(&app).contains(&"<p id=\"y\" class=\"a\">text</p>".to_string()), "{:?}", rows(&app));
        assert_eq!(asked(&mut app, "document.querySelector('p').id"), "\"y\"");
        // Enter changes the first attribute of the row in hand; Tab writes it and goes on to add more.
        enter(&mut app);
        assert_eq!(field(&app).0, "id=\"y\"");
        assert!(named(&mut app, NamedKey::Tab));
        assert_eq!(field(&app), (String::new(), 0));
        typed(&mut app, "title=\"a b\" lang=en");
        app.render(900, 700);
        enter(&mut app);
        assert!(rows(&app).contains(&"<p id=\"y\" class=\"a\" title=\"a b\" lang=\"en\">text</p>".to_string()), "{:?}", rows(&app));
        assert_eq!(asked(&mut app, "document.querySelector('p').title"), "\"a b\"");
        // An attribute typed away is taken away.
        let at = place(&mut app, &g, "<p", "class=");
        twice(&mut app, at);
        assert_eq!(field(&app).0, "class=\"a\"");
        rub(&mut app, 9);
        enter(&mut app);
        assert_eq!(asked(&mut app, "document.querySelector('p').hasAttribute('class')"), "false");
        // Text is changed the same way; Escape leaves it as it was.
        let at = place(&mut app, &g, "<p", ">text<");
        twice(&mut app, (at.0 + 14.0, at.1));
        assert_eq!(field(&app).0, "text");
        typed(&mut app, " gone");
        assert!(named(&mut app, NamedKey::Escape));
        assert!(panel(&app).edit.is_none() && panel(&app).focus);
        twice(&mut app, (at.0 + 14.0, at.1));
        typed(&mut app, " more");
        enter(&mut app);
        assert_eq!(asked(&mut app, "document.querySelector('p').textContent"), "\"text more\"");
        // F2 has the whole element as markup, of as many lines as wanted; Ctrl+Enter writes it.
        assert!(named(&mut app, NamedKey::F2));
        app.dev_wait();
        assert_eq!(field(&app).0, "<p id=\"y\" title=\"a b\" lang=\"en\">text more</p>");
        rub(&mut app, 60);
        typed(&mut app, "<h2 id=h>Head</h2>");
        assert!(named(&mut app, NamedKey::Enter));
        typed(&mut app, "<i>it</i>");
        assert_eq!(field(&app).0, "<h2 id=h>Head</h2>\n<i>it</i>");
        app.render(900, 700);
        assert!(with_ctrl(&mut app, Key::Named(NamedKey::Enter)));
        app.dev_wait();
        assert!(rows(&app).contains(&"<h2 id=\"h\">Head</h2>".to_string()) && rows(&app).contains(&"<i>it</i>".to_string()), "{:?}", rows(&app));
        assert_eq!(asked(&mut app, "document.querySelector('#d').children.length + document.querySelectorAll('p').length"), "3");
        // Delete takes the element in hand out of the page, and what came before it is in hand.
        let (_, y) = place(&mut app, &g, "<i", "<i");
        press(&mut app, 500.0, y);
        app.dev_wait();
        assert!(named(&mut app, NamedKey::Delete));
        app.dev_wait();
        assert!(!rows(&app).iter().any(|r| r.starts_with("<i")), "{:?}", rows(&app));
        assert_eq!(asked(&mut app, "document.querySelector('i')"), "null");
        assert_eq!(panel(&app).row_of_selected().map(|i| rows(&app)[i].clone()).as_deref(), Some("<h2 id=\"h\">Head</h2>"));
        // An element with no attributes: Enter adds one.
        let (_, y) = place(&mut app, &g, "<span", "<span");
        press(&mut app, 500.0, y);
        app.dev_wait();
        enter(&mut app);
        typed(&mut app, "id=s");
        enter(&mut app);
        assert_eq!(asked(&mut app, "document.querySelector('span').id"), "\"s\"");
        // The way down to it is under the tree: a press on a part of it takes that element in hand.
        assert_eq!(panel(&app).crumbs(60).iter().map(|c| c.1.as_str()).collect::<Vec<_>>(), ["html", "body", "div#d", "span#s"]);
        let (_, foot, _) = panel(&app).tree_room(&g);
        let cw = app.fonts.measure(panel(&app).mono, SIZE * g.s, "0");
        press(&mut app, 12.0 + 8.0 * cw, foot + g.line / 2.0);
        app.dev_wait();
        assert_eq!(panel(&app).detail.as_ref().unwrap().path, "html > body");
        app.render(900, 700);
    }

    #[test]
    fn the_tree_is_searched_by_text_and_by_selector() {
        let (mut app, g) = opened("Search");
        assert!(with_ctrl(&mut app, Key::Character("f".into())));
        typed(&mut app, "bold");
        app.dev_wait();
        app.dev_wait();
        // What was found is in hand, and the tree is open as far as it.
        assert_eq!(panel(&app).found.len(), 1);
        assert_eq!(panel(&app).detail.as_ref().unwrap().path, "html > body > div#d > span > b");
        assert!(rows(&app).contains(&"<b>bold</b>".to_string()));
        app.render(900, 700);
        rub(&mut app, 4);
        typed(&mut app, "div > *");
        app.dev_wait();
        app.dev_wait();
        assert_eq!(panel(&app).found.len(), 2);
        assert_eq!(panel(&app).detail.as_ref().unwrap().path, "html > body > div#d > p#x.a");
        // Enter goes on to the next place, and round to the first again.
        enter(&mut app);
        assert_eq!((panel(&app).found_at, panel(&app).detail.as_ref().unwrap().path.as_str()), (1, "html > body > div#d > span"));
        enter(&mut app);
        assert_eq!(panel(&app).found_at, 0);
        // The line for it takes a line from the tree, and Escape puts it away.
        assert_eq!(panel(&app).tree_room(&g).0, g.body + g.line);
        assert!(named(&mut app, NamedKey::Escape));
        assert!(panel(&app).search.is_none() && panel(&app).found.is_empty() && panel(&app).focus);
    }

    /// Where a line of the side is drawn, scrolled to if it is out of sight.
    fn side_y(app: &mut App, g: &Geom, want: Side) -> f32 {
        let p = app.tabs[0].dev.as_mut().unwrap();
        let lines = side_lines(p.detail.as_deref().unwrap(), p.computed, p.edit.as_ref().map(|e| &e.what));
        let i = lines.iter().position(|l| *l == want).unwrap_or_else(|| panic!("no {want:?} in {lines:?}"));
        if i < p.side_top || i >= p.side_top + 6 {
            p.side_top = i.saturating_sub(2);
        }
        p.side_top_y(g) + ((i - p.side_top) as f32 + 0.5) * g.line
    }

    fn rule(app: &App, selector: &str) -> usize {
        let d = panel(app).detail.as_ref().unwrap();
        d.rules.iter().position(|r| r.selector == selector && !r.agent).unwrap_or_else(|| panic!("no rule {selector} in {:?}", d.rules.iter().map(|r| &r.selector).collect::<Vec<_>>()))
    }

    fn decl(app: &App, rule: usize, name: &str) -> (usize, crate::devtools::Decl) {
        let d = panel(app).detail.as_ref().unwrap();
        let k = d.rules[rule].decls.iter().position(|d| d.name == name).unwrap_or_else(|| panic!("no {name} in {:?}", d.rules[rule].decls));
        (k, d.rules[rule].decls[k].clone())
    }

    #[test]
    fn a_declaration_is_turned_off_rewritten_and_added_where_it_is_shown() {
        let (mut app, g) = opened("Style");
        let x0 = g.side() + 12.0 * g.s;
        let cw = app.fonts.measure(panel(&app).mono, SIZE * g.s, "0");
        let colour = |app: &mut App| asked(app, "getComputedStyle(document.querySelector('p')).color");
        assert_eq!(colour(&mut app), "\"rgb(255, 0, 0)\"");
        // The box before a declaration turns it off, and on again.
        let r = rule(&app, "p");
        let (k, _) = decl(&app, r, "color");
        let y = side_y(&mut app, &g, Side::Decl(r, k));
        press(&mut app, x0 + 7.0, y);
        app.dev_wait();
        assert!(decl(&app, r, "color").1.off);
        assert_eq!(colour(&mut app), "\"rgb(0, 0, 0)\"");
        app.render(900, 700);
        press(&mut app, x0 + 7.0, y);
        app.dev_wait();
        assert!(!decl(&app, r, "color").1.off);
        assert_eq!(colour(&mut app), "\"rgb(255, 0, 0)\"");
        // A press on its value: typed over, and written into the sheet it is in.
        let value = x0 + 18.0 * g.s + ("color: ".len() as f32 + 1.5) * cw;
        press(&mut app, value, y);
        assert_eq!(field(&app), ("red".to_string(), 3));
        rub(&mut app, 3);
        typed(&mut app, "green");
        app.render(900, 700);
        enter(&mut app);
        assert_eq!(colour(&mut app), "\"rgb(0, 128, 0)\"");
        assert_eq!(asked(&mut app, "document.styleSheets[0].cssRules[0].style.color"), "\"green\"");
        // A press on its name; Tab goes on to the value, and Enter writes both.
        let (k, _) = decl(&app, r, "margin-top");
        let y = side_y(&mut app, &g, Side::Decl(r, k));
        press(&mut app, x0 + 18.0 * g.s + 2.0 * cw, y);
        assert_eq!(field(&app).0, "margin-top");
        rub(&mut app, 3);
        typed(&mut app, "left");
        assert!(named(&mut app, NamedKey::Tab));
        assert_eq!(field(&app).0, "4px");
        rub(&mut app, 3);
        typed(&mut app, "7px");
        enter(&mut app);
        assert_eq!(asked(&mut app, "getComputedStyle(document.querySelector('p')).marginLeft"), "\"7px\"");
        assert_eq!(decl(&app, r, "margin-left").1.value, "7px");
        // A press on the line that closes a rule adds to it: a name, Tab, a value, Tab, and the next.
        let y = side_y(&mut app, &g, Side::Close(r));
        press(&mut app, x0 + 30.0, y);
        typed(&mut app, "padding-left");
        assert!(named(&mut app, NamedKey::Tab));
        typed(&mut app, "9px");
        app.render(900, 700);
        assert!(named(&mut app, NamedKey::Tab));
        app.dev_wait();
        assert_eq!(panel(&app).edit.as_ref().map(|e| &e.what), Some(&What::DeclName { rule: r, decl: None }));
        typed(&mut app, "border: 1px solid blue !important");
        enter(&mut app);
        assert!(panel(&app).edit.is_none());
        assert_eq!(asked(&mut app, "getComputedStyle(document.querySelector('p')).paddingLeft + getComputedStyle(document.querySelector('p')).borderLeftWidth"), "\"9px1px\"");
        assert!(decl(&app, r, "border").1.important);
        // The element's own style is a rule like the others.
        let own = rule(&app, "element.style");
        let y = side_y(&mut app, &g, Side::Close(own));
        press(&mut app, x0 + 30.0, y);
        typed(&mut app, "color: purple");
        enter(&mut app);
        assert_eq!(asked(&mut app, "$0.getAttribute('style')"), "\"color: purple;\"");
        let r = rule(&app, "p");
        assert!(decl(&app, r, "color").1.over, "what the sheet says of the colour no longer counts");
        // A rule is made for the element, and added to.
        let add = toggles(&mut app.fonts, app.ui_font, &g, "").into_iter().find(|t| t.0 == 0).unwrap();
        press(&mut app, (add.2 + add.3) / 2.0, g.body + 1.5 * g.line);
        assert_eq!(field(&app).0, "p#x.a");
        app.render(900, 700);
        enter(&mut app);
        let made = rule(&app, "p#x.a");
        let y = side_y(&mut app, &g, Side::Close(made));
        press(&mut app, x0 + 30.0, y);
        typed(&mut app, "opacity: 0.5");
        enter(&mut app);
        assert_eq!(asked(&mut app, "getComputedStyle(document.querySelector('p')).opacity"), "\"0.5\"");
        // It is taken to be pointed at: the rules for that count.
        let d = panel(&app).detail.as_ref().unwrap();
        assert!(d.forced == 0 && !d.rules.iter().any(|r| r.selector == "#x:hover"));
        let hover = toggles(&mut app.fonts, app.ui_font, &g, "").into_iter().find(|t| t.0 == HOVER).unwrap();
        press(&mut app, (hover.2 + hover.3) / 2.0, g.body + 1.5 * g.line);
        app.dev_wait();
        let d = panel(&app).detail.as_ref().unwrap();
        assert!(d.forced == HOVER && d.rules.iter().any(|r| r.selector == "#x:hover"));
        app.render(900, 700);
        press(&mut app, (hover.2 + hover.3) / 2.0, g.body + 1.5 * g.line);
        app.dev_wait();
        assert_eq!(panel(&app).detail.as_ref().unwrap().forced, 0);
        // What the styles come to says which rule settled each.
        press(&mut app, g.side() + 90.0, g.body + 1.5 * g.line);
        assert!(panel(&app).computed);
        let d = panel(&app).detail.as_ref().unwrap();
        let won = |name: &str| d.won.iter().find(|w| w.0 == name).map(|w| w.1.clone()).unwrap_or_default();
        assert!(won("opacity").starts_with("p#x.a"), "{}", won("opacity"));
        assert!(won("color").starts_with("element.style"), "{}", won("color"));
        app.render(900, 700);
        // Where a rule is written is a way to it in the sources.
        press(&mut app, g.side() + 20.0, g.body + 1.5 * g.line);
        let r = rule(&app, "p");
        let y = side_y(&mut app, &g, Side::Head(r));
        press(&mut app, g.w - 30.0, y);
        app.dev_wait();
        app.dev_wait();
        let p = panel(&app);
        assert_eq!((p.pane, p.source, p.mark), (Pane::Sources, Some(0), Some(1)));
        app.render(900, 700);
    }

    #[test]
    fn the_lines_of_a_container_are_kept_on_the_page() {
        crate::devtools::watch_all();
        let mut app = living("<!DOCTYPE html><title>Lines</title><style>#g { display: grid; grid-template-columns: 100px 1fr 80px; gap: 10px 20px; margin: 20px } #f { display: flex; gap: 8px; justify-content: center } i { width: 60px; height: 30px; background: #ddd }</style><div id=g><i></i><i></i><i></i><i></i></div><div id=f><i></i><i></i></div>");
        named(&mut app, NamedKey::F12);
        let g = show(&mut app, Pane::Elements);
        let row = |app: &App, id: &str| panel(app).rows.iter().position(|r| r.text().contains(id)).unwrap();
        for (id, kind) in [("id=\"g\"", "grid"), ("id=\"f\"", "flex")] {
            let i = row(&app, id);
            press(&mut app, 300.0, g.body + (i as f32 + 0.5) * g.line);
            app.dev_wait();
            let at = toggles(&mut app.fonts, app.ui_font, &g, kind).into_iter().find(|t| t.0 == LINES).unwrap();
            let d = panel(&app).detail.as_ref().unwrap();
            assert_eq!((d.container, d.outlined), (kind, false));
            press(&mut app, (at.2 + at.3) / 2.0, g.body + 1.5 * g.line);
            app.dev_wait();
            assert!(panel(&app).detail.as_ref().unwrap().outlined);
            app.render(900, 700);
        }
    }
}
