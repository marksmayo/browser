//! The storage pane: what the page keeps, by cookies and in its local and session storage, each
//! name and value to be written anew, added to or taken away.

use super::*;

const PLACES: [&str; 4] = ["All", "Cookies", "Local storage", "Session storage"];

/// The kind of place a thing is kept in, as `Kept` names it.
fn place(at: usize) -> &'static str {
    ["", "Cookie", "Local storage", "Session storage"][at]
}

/// What lies in the bar: the places by number, then what adds (4) and what empties (5).
fn bar(fonts: &mut Fonts, ui: usize, g: &Geom) -> Vec<(usize, &'static str, f32, f32)> {
    let s = g.s;
    let mut x = 6.0 * s;
    let mut out = Vec::new();
    for (i, name) in PLACES.into_iter().enumerate() {
        let w = fonts.measure(ui, 11.5 * s, name) + 14.0 * s;
        out.push((i, name, x, x + w));
        x += w + 2.0 * s;
    }
    let mut x = g.w - 10.0 * s;
    for (i, name) in [(5, "Take all away"), (4, "+ add")] {
        let w = fonts.measure(ui, 11.5 * s, name) + 14.0 * s;
        out.push((i, name, x - w, x));
        x -= w + 4.0 * s;
    }
    out
}

/// Where the columns begin: the place, the name, the value and the rest.
fn cols(g: &Geom) -> [f32; 4] {
    let s = g.s;
    let more = (g.w - 300.0 * s).max(g.w * 0.62);
    [12.0 * s, 130.0 * s, (160.0 * s + (more - 160.0 * s) * 0.4).round(), more]
}

impl Panel {
    /// What is shown of what is kept, as places in the list of all.
    fn kept_shown(&self) -> Vec<usize> {
        (0..self.kept.len()).filter(|&i| self.kept_place == 0 || self.kept[i].place == place(self.kept_place)).collect()
    }

    /// Begin to write a name or a value anew.
    fn kept_edit(&mut self, at: usize, name: bool) {
        let Some(k) = self.kept.get(at) else { return };
        let text = if name { k.name.clone() } else { k.value.clone() };
        self.edit = Some(Edit { what: What::Kept { at: k.clone(), name }, caret: text.chars().count(), text });
    }
}

impl App {
    pub(super) fn storage_press(&mut self, g: Geom, x: f32, y: f32) {
        let bar = bar(&mut self.fonts, self.ui_font, &g);
        let Some(p) = self.tabs[self.active].dev.as_mut() else { return };
        let row = g.row_at(y, g.body).unwrap_or(0);
        if row == 0 {
            match bar.into_iter().find(|b| x >= b.2 && x < b.3).map(|b| b.0) {
                Some(4) => p.edit = Some(Edit { what: What::NewKept(place(if p.kept_place == 0 { 2 } else { p.kept_place })), text: String::new(), caret: 0 }),
                Some(5) => {
                    let places: Vec<usize> = if p.kept_place == 0 { vec![1, 2, 3] } else { vec![p.kept_place] };
                    p.kept_at = None;
                    for i in places {
                        self.dev_ask(Ask::Unkeep { place: place(i), at: String::new(), name: None });
                    }
                }
                Some(i) => (p.kept_place, p.kept_top, p.kept_at) = (i, 0, None),
                None => {}
            }
        } else if row >= 2 {
            let shown = p.kept_shown();
            let at = shown.get(p.kept_top + row - 2).copied();
            let now = std::time::Instant::now();
            let twice = at.is_some() && p.last_click.is_some_and(|(t, i)| Some(i) == at && now - t < std::time::Duration::from_millis(450));
            p.last_click = at.map(|i| (now, i));
            p.kept_at = at;
            let c = cols(&g);
            if let Some(i) = at.filter(|_| twice && x >= c[1] && x < c[3]) {
                p.kept_edit(i, x < c[2]);
            }
        }
    }

    /// What was typed is done with: write it where it belongs.
    pub(super) fn storage_commit(&mut self, e: Edit) {
        let ask = match e.what {
            What::Kept { at, name } => {
                let (new, value) = if name { (e.text.trim().to_string(), at.value.clone()) } else { (at.name.clone(), e.text) };
                if (new.as_str(), value.as_str()) == (at.name.as_str(), at.value.as_str()) {
                    return;
                }
                Ask::Keep { place: at.place, at: at.key().to_string(), old: Some(at.name), name: new, value }
            }
            What::NewKept(place) => {
                let (name, value) = e.text.split_once('=').unwrap_or((&e.text, ""));
                if name.trim().is_empty() {
                    return;
                }
                Ask::Keep { place, at: String::new(), old: None, name: name.trim().to_string(), value: value.trim().to_string() }
            }
            _ => return,
        };
        self.dev_ask(ask);
    }

    /// A key went down in the storage pane with nothing being typed. Answers whether it was its.
    pub(super) fn storage_key(&mut self, g: &Geom, key: &Key, typed: &str) -> bool {
        let Some(p) = self.tabs[self.active].dev.as_mut() else { return false };
        let shown = p.kept_shown();
        let at = p.kept_at.and_then(|k| shown.iter().position(|&i| i == k));
        match key {
            Key::Named(NamedKey::ArrowDown | NamedKey::ArrowUp) if !shown.is_empty() => {
                let down = matches!(key, Key::Named(NamedKey::ArrowDown));
                let next = at.map_or(0, |i| if down { (i + 1).min(shown.len() - 1) } else { i.saturating_sub(1) });
                p.kept_at = Some(shown[next]);
                p.kept_top = p.kept_top.min(next).max((next + 1).saturating_sub(g.rows.saturating_sub(2).max(1)));
                true
            }
            Key::Named(NamedKey::Enter | NamedKey::F2) if at.is_some() => {
                p.kept_edit(shown[at.unwrap()], matches!(key, Key::Named(NamedKey::F2)));
                true
            }
            Key::Named(NamedKey::Delete | NamedKey::Backspace) if at.is_some() => {
                let k = &p.kept[shown[at.unwrap()]];
                let ask = Ask::Unkeep { place: k.place, at: k.key().to_string(), name: Some(k.name.clone()) };
                self.dev_ask(ask);
                true
            }
            _ => !typed.is_empty(),
        }
    }
}

pub(super) fn draw_storage(pen: &mut Pen, g: &Geom, p: &mut Panel) {
    let s = g.s;
    let top = g.body + g.line;
    pen.c.fill_rect(0.0, g.body, g.w, top, PAPER);
    for (i, name, x0, x1) in bar(pen.fonts, pen.ui, g) {
        let on = i == p.kept_place;
        if on {
            rrect(pen.c, x0, g.body + 2.0 * s, x1, top - 2.0 * s, 3.0 * s, EMBER_TINT);
        }
        pen.label(x0 + 7.0 * s, g.body, name, if on { TEXT } else if i > 3 { BLUE } else { MUTED }, false);
    }
    let c = cols(g);
    columns(pen, top, g.line, g.w, &[("Kept as", c[0]), ("Name", c[1]), ("Value", c[2]), ("More", c[3])]);
    let mut list = top + g.line;
    if let Some(Edit { what: What::NewKept(place), text, caret }) = &p.edit {
        // Something new is being written: over the rest.
        pen.code(c[0], list, place, MUTED);
        pen.field(c[1], list, c[3] - 10.0 * s, g.line, text, Some(*caret), "");
        pen.label(c[3], list, "name = value, then Enter", FAINT, false);
        list += g.line;
    }
    let rows = (((g.bottom - list) / g.line) as usize).max(1);
    let shown = p.kept_shown();
    p.kept_at = p.kept_at.filter(|k| shown.contains(k));
    p.kept_top = p.kept_top.min(shown.len().saturating_sub(rows));
    for (n, &i) in shown.iter().enumerate().skip(p.kept_top).take(rows + 1) {
        let k = &p.kept[i];
        let y = list + (n - p.kept_top) as f32 * g.line;
        if p.kept_at == Some(i) {
            pen.c.fill_rect(0.0, y, g.w, y + g.line, EMBER_TINT);
        } else if n % 2 == 1 {
            pen.c.fill_rect(0.0, y, g.w, y + g.line, Color { r: 250, g: 249, b: 246, a: 255 });
        }
        let cells = [(k.place, MUTED), (k.name.as_str(), BROWN), (k.value.as_str(), TEXT), (k.more.as_str(), MUTED)];
        for (j, (text, ink)) in cells.into_iter().enumerate() {
            let end = c.get(j + 1).copied().unwrap_or(g.w) - 10.0 * s;
            match &p.edit {
                Some(Edit { what: What::Kept { at, name }, text, caret }) if at == k && (j == 1 && *name || j == 2 && !*name) => pen.field(c[j], y, end, g.line, text, Some(*caret), ""),
                _ => {
                    let clip = pen.c.set_clip(c[j], y, end, y + g.line);
                    let text: String = text.chars().take(400).map(|c| if c == '\n' { ' ' } else { c }).collect();
                    pen.code(c[j], y, &text, ink);
                    pen.c.restore_clip(clip);
                }
            }
        }
    }
    if shown.is_empty() {
        pen.label(12.0 * s, list + 4.0 * s, "The page keeps nothing here.", MUTED, false);
    }
    pen.thumb(g.w, list, g.bottom, p.kept_top, rows, shown.len());
}

#[cfg(test)]
mod tests {
    use super::super::tests::*;
    use super::*;

    fn kept(app: &App) -> Vec<(&str, &str, &str)> {
        panel(app).kept.iter().map(|k| (k.place, k.name.as_str(), k.value.as_str())).collect()
    }

    #[test]
    fn what_a_page_keeps_is_changed_where_it_is_shown() {
        let _alone = crate::cookies::alone();
        crate::devtools::watch_all();
        let base = served("<!DOCTYPE html><title>Keep</title><script>localStorage.a = '1'; sessionStorage.s = 'x'; document.cookie = 'c=2; path=/'</script>");
        let mut app = living_at(base);
        named(&mut app, NamedKey::F12);
        let g = show(&mut app, Pane::Storage);
        assert_eq!(kept(&app), [("Cookie", "c", "2"), ("Local storage", "a", "1"), ("Session storage", "s", "x")]);
        // Twice on a value: it is typed over, and the page has it as written.
        let c = cols(&g);
        let at = |row: usize| g.body + (row as f32 + 2.5) * g.line;
        for _ in 0..2 {
            press(&mut app, c[2] + 5.0, at(1));
        }
        typed(&mut app, "0");
        app.render(900, 700);
        named(&mut app, NamedKey::Enter);
        app.dev_wait();
        assert_eq!(asked(&mut app, "localStorage.a"), "\"10\"");
        // A cookie's name: the old one goes.
        press(&mut app, c[1] + 5.0, at(0));
        assert!(named(&mut app, NamedKey::F2));
        typed(&mut app, "d");
        named(&mut app, NamedKey::Enter);
        app.dev_wait();
        assert_eq!(asked(&mut app, "document.cookie"), "\"cd=2\"");
        // Something new, in the place that is shown.
        let add = |app: &mut App, i: usize| {
            let b = bar(&mut app.fonts, app.ui_font, &g).into_iter().find(|b| b.0 == i).unwrap();
            press(app, (b.2 + b.3) / 2.0, g.body + 0.5 * g.line);
        };
        add(&mut app, 3);
        assert_eq!(panel(&app).kept_shown().len(), 1);
        add(&mut app, 4);
        typed(&mut app, "new = a=b");
        app.render(900, 700);
        named(&mut app, NamedKey::Enter);
        app.dev_wait();
        assert_eq!(asked(&mut app, "sessionStorage.new"), "\"a=b\"");
        // Delete takes the one in hand away; the button all that is shown.
        named(&mut app, NamedKey::ArrowDown);
        assert!(named(&mut app, NamedKey::Delete));
        app.dev_wait();
        assert_eq!(asked(&mut app, "sessionStorage.length + ':' + localStorage.length"), "\"1:1\"");
        add(&mut app, 0);
        add(&mut app, 5);
        app.dev_wait();
        assert_eq!(kept(&app), []);
        assert_eq!(asked(&mut app, "sessionStorage.length + localStorage.length + document.cookie.length"), "0");
        app.render(900, 700);
    }
}
