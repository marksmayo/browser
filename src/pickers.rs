//! What opens over the page at a field: the calendar, the clock and the months of a date, the
//! colours, what a list suggests, and the bubble that says what is wrong with a field.
//!
//! Like the list of a `<select>` they are the browser's and not the page's: they are drawn over
//! it, have the keyboard while they are open, and scripts hear only of the value that comes of
//! them: `input` whenever it changes, and `change` once the picker is closed. Where one stands is
//! worked out from its field each time, so it goes along when the page scrolls. What is to be seen
//! is a list of cells; drawing and pressing both go by that list, so that they cannot disagree.

use crate::css::{Color, Cursor, Position};
use crate::dates::{self, Part, Parts, DAY_MS};
use crate::dom::{Dom, NodeId};
use crate::font::Fonts;
use crate::forms;
use crate::interact::{CTRL, SHIFT};
use crate::layout::{self, Rect};
use crate::net::Net;
use crate::page::Page;
use crate::paint::Canvas;

/// A day's room in the calendar, and a row of a clock's.
const DAY: (f32, f32) = (32.0, 28.0);
const PAD: f32 = 8.0;
const HEAD: f32 = 40.0;
const FOOT: f32 = 36.0;
/// A column of a clock.
const COLUMN: f32 = 50.0;
const ROW: f32 = 24.0;
/// The area of a picker of colours, and the track beneath it.
const AREA: (f32, f32) = (216.0, 140.0);

/// An open picker.
pub struct Picker {
    pub node: NodeId,
    kind: String,
    /// What the field held when it was opened.
    before: String,
    /// The year and month on show, counted in months from the year 0.
    month: i64,
    /// The months of a year are shown, to choose one of them.
    months: bool,
    columns: Vec<Column>,
    /// What the keys go to: the calendar is 0 and the columns of the clock follow, or the places of the picker of colours.
    place: usize,
    colour: Colour,
    /// What a list suggests, the one in hand and how many are scrolled past.
    items: Vec<(String, String)>,
    at: Option<usize>,
    first: usize,
    /// The pointer holds this.
    held: Option<Hit>,
    over: Option<Hit>,
}

/// A column of a clock.
struct Column {
    part: Part,
    items: Vec<u32>,
    first: usize,
}

#[derive(Default)]
struct Colour {
    /// From 0 to 1.
    hue: f32,
    sat: f32,
    val: f32,
    /// What is being typed into one of its fields.
    typed: Option<String>,
}

/// What a press on a place of a picker is for.
#[derive(Clone, Debug, PartialEq)]
enum Hit {
    Nothing,
    /// A day, counted from 1970, or the first of a week.
    Day(i64),
    Month(i64),
    /// Go on or back by so many months.
    Turn(i64),
    Title,
    Clear,
    Today,
    /// A value of a column of the clock.
    Time(usize, u32),
    Area,
    Hue,
    Place(usize),
    Swatch(String),
    Item(usize),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Look {
    Plain,
    Faint,
    Strong,
    Chosen,
    /// Within the chosen week.
    Within,
    /// It can be had no more than what is switched off.
    Off,
    Link,
    Edge,
    EdgeChosen,
}

struct Cell {
    r: Rect,
    hit: Hit,
    text: String,
    look: Look,
    /// It is this day, or this month.
    now: bool,
}

/// The bubble at a field that says what is wrong with it.
pub struct Bubble {
    pub node: NodeId,
    lines: Vec<String>,
    /// From this line on it is what the page says of the field (its `title`).
    title: usize,
    until: f64,
}

/// The colours pickers are drawn in.
struct Paints {
    back: Color,
    edge: Color,
    ink: Color,
    faint: Color,
    off: Color,
    over: Color,
    blue: Color,
    within: Color,
    on_blue: Color,
}

const LIGHT: Paints = Paints {
    back: Color::rgb(255, 255, 255),
    edge: Color::rgb(190, 194, 200),
    ink: Color::rgb(32, 33, 36),
    faint: Color::rgb(95, 99, 104),
    off: Color::rgb(176, 180, 186),
    over: Color::rgb(232, 234, 237),
    blue: Color::rgb(26, 115, 232),
    within: Color::rgb(210, 227, 252),
    on_blue: Color::rgb(255, 255, 255),
};
const DARK: Paints = Paints {
    back: Color::rgb(41, 42, 45),
    edge: Color::rgb(95, 99, 104),
    ink: Color::rgb(232, 234, 237),
    faint: Color::rgb(154, 160, 166),
    off: Color::rgb(95, 99, 104),
    over: Color::rgb(60, 64, 67),
    blue: Color::rgb(138, 180, 248),
    within: Color::rgb(57, 73, 99),
    on_blue: Color::rgb(32, 33, 36),
};

/// The picture on the button of a field: a calendar, or a clock.
pub(crate) fn paint_opener(canvas: &mut Canvas, calendar: bool, x: f32, y: f32, c: Color) {
    if calendar {
        canvas.stroke_rrect((x - 6.0, y - 5.0, x + 6.0, y + 6.0), [(1.0, 1.0); 4], [1.5; 4], [c; 4]);
        canvas.fill_rect(x - 6.0, y - 5.0, x + 6.0, y - 1.5, c);
        canvas.fill_rect(x - 4.0, y - 6.5, x - 2.5, y - 4.0, c);
        canvas.fill_rect(x + 2.5, y - 6.5, x + 4.0, y - 4.0, c);
    } else {
        canvas.stroke_rrect((x - 6.5, y - 6.5, x + 6.5, y + 6.5), [(6.5, 6.5); 4], [1.5; 4], [c; 4]);
        canvas.fill_rect(x - 0.75, y - 4.0, x + 0.75, y + 0.75, c);
        canvas.fill_rect(x - 0.75, y - 0.75, x + 3.25, y + 0.75, c);
    }
}

/// What scripts ask the page to open at an element: its picker, or a bubble that says this.
type Asked = (NodeId, Option<String>);

thread_local! {
    static ASKED: std::cell::RefCell<Vec<Asked>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub(crate) fn ask(n: NodeId, text: Option<String>) {
    ASKED.with(|a| a.borrow_mut().push((n, text)));
}

fn hsv(c: Color) -> (f32, f32, f32) {
    let [r, g, b] = [c.r, c.g, c.b].map(|v| v as f32 / 255.0);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let d = most - least;
    let hue = match d {
        0.0 => 0.0,
        _ if most == r => ((g - b) / d).rem_euclid(6.0),
        _ if most == g => (b - r) / d + 2.0,
        _ => (r - g) / d + 4.0,
    };
    (hue / 6.0, if most > 0.0 { d / most } else { 0.0 }, most)
}

fn rgb(hue: f32, sat: f32, val: f32) -> Color {
    let part = |n: f32| {
        let k = (n + hue * 6.0).rem_euclid(6.0);
        ((val - val * sat * k.min(4.0 - k).clamp(0.0, 1.0)) * 255.0).round() as u8
    };
    Color::rgb(part(5.0), part(3.0), part(1.0))
}

fn hex(c: Color) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}

fn unhex(s: &str) -> Color {
    let c = u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0);
    Color::rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

fn inside(r: Rect, x: f32, y: f32) -> bool {
    x >= r.0 && x < r.2 && y >= r.1 && y < r.3
}

/// The year and month a day is in, counted in months from the year 0.
fn month_of(day: i64) -> i64 {
    let (y, m, _) = dates::date_of(day);
    y * 12 + m as i64 - 1
}

fn first_of(month: i64) -> i64 {
    dates::days_from(month.div_euclid(12), month.rem_euclid(12) as u32 + 1, 1)
}

/// The same day of another month, or its last.
fn in_month(day: i64, by: i64) -> i64 {
    let (to, d) = (month_of(day) + by, dates::date_of(day).2 as i64);
    (first_of(to) + d - 1).min(first_of(to + 1) - 1)
}

fn day_of(ms: f64) -> i64 {
    (ms / DAY_MS).floor() as i64
}

impl Picker {
    fn calendar(&self) -> bool {
        matches!(self.kind.as_str(), "date" | "week" | "datetime-local")
    }

    fn dated(&self) -> bool {
        dates::is_date(&self.kind)
    }

    /// How large it is.
    fn size(&self, dom: &Dom, wide: f32) -> (f32, f32) {
        let days = 2.0 * PAD + 7.0 * DAY.0;
        match self.kind.as_str() {
            "month" => (days, HEAD + 3.0 * 40.0 + FOOT),
            _ if self.months => (days + self.beside(), HEAD + 6.0 * DAY.1 + 24.0 + FOOT),
            "date" | "week" | "datetime-local" => (days + self.beside(), HEAD + 24.0 + 6.0 * DAY.1 + FOOT),
            "time" => (self.columns.len() as f32 * COLUMN + 2.0 * PAD, 7.0 * DAY.1 + 2.0 * PAD),
            "color" => {
                let swatches = forms::suggestions(dom, self.node).len().min(27).div_ceil(9) as f32;
                (AREA.0 + 2.0 * PAD, AREA.1 + 104.0 + if swatches > 0.0 { swatches * 24.0 + 6.0 } else { 0.0 })
            }
            _ => (wide, self.items.len().min(10) as f32 * ROW),
        }
    }

    /// What stands beside the days: the numbers of the weeks, or a clock.
    fn beside(&self) -> f32 {
        match self.kind.as_str() {
            "week" => 40.0,
            "datetime-local" => self.columns.len() as f32 * COLUMN + PAD,
            _ => 0.0,
        }
    }

    /// Everything to be seen in it, placed from its upper left corner.
    fn cells(&self, dom: &Dom, (w, h): (f32, f32)) -> Vec<Cell> {
        let mut out = Vec::new();
        let Some(e) = dom.element(self.node) else { return out };
        let value = forms::value(dom, self.node);
        let held = dates::number(&self.kind, &value).filter(|_| !value.is_empty() && self.dated());
        let mut put = |r: Rect, hit: Hit, text: String, look: Look, now: bool| out.push(Cell { r, hit, text, look, now });
        let today = day_of(dates::now());
        if self.calendar() || self.kind == "month" {
            let left = if self.kind == "week" { PAD + 40.0 } else { PAD };
            let right = left + 7.0 * DAY.0;
            let year = self.month.div_euclid(12);
            let months = self.months || self.kind == "month";
            let title = if months { year.to_string() } else { format!("{} {year}", dates::MONTHS[self.month.rem_euclid(12) as usize]) };
            put((PAD, 6.0, right - 64.0, HEAD - 4.0), if self.kind == "month" { Hit::Nothing } else { Hit::Title }, title, Look::Strong, false);
            let turn = if months { 12 } else { 1 };
            put((right - 60.0, 6.0, right - 32.0, HEAD - 4.0), Hit::Turn(-turn), "\u{2191}".into(), Look::Plain, false);
            put((right - 30.0, 6.0, right - 2.0, HEAD - 4.0), Hit::Turn(turn), "\u{2193}".into(), Look::Plain, false);
            if months {
                let (cw, ch) = ((right - PAD) / 4.0, if self.kind == "month" { 40.0 } else { 48.0 });
                let now = if self.kind == "month" { held.map(|m| m as i64 + 1970 * 12) } else { Some(self.month) };
                for i in 0..12 {
                    let (x, y, m) = (PAD + (i % 4) as f32 * cw, HEAD + (i / 4) as f32 * ch, year * 12 + i);
                    let able = self.kind != "month" || dates::allowed(e, (m - 1970 * 12) as f64);
                    let look = if !able { Look::Off } else if now == Some(m) { Look::Chosen } else { Look::Plain };
                    put((x + 2.0, y + 2.0, x + cw - 2.0, y + ch - 2.0), if able { Hit::Month(m) } else { Hit::Nothing }, dates::MONTHS[i as usize][..3].into(), look, m == month_of(today));
                }
            } else {
                let first = if self.kind == "week" { 1 } else { dates::ways().first };
                for i in 0..7 {
                    let x = left + i as f32 * DAY.0;
                    put((x, HEAD, x + DAY.0, HEAD + 24.0), Hit::Nothing, ["S", "M", "T", "W", "T", "F", "S"][(i as usize + first as usize) % 7].into(), Look::Faint, false);
                }
                let start = first_of(self.month);
                let start = start - (dates::weekday(start) as i64 - first as i64).rem_euclid(7);
                for i in 0..42 {
                    let (day, x, y) = (start + i, left + (i % 7) as f32 * DAY.0, HEAD + 24.0 + (i / 7) as f32 * DAY.1);
                    let week = self.kind == "week";
                    let goal = if week { start + i / 7 * 7 } else { day };
                    let able = self.able(dom, goal);
                    let chosen = held.is_some_and(|v| day_of(v) == goal);
                    if week && i % 7 == 0 {
                        put((PAD, y, PAD + 36.0, y + DAY.1), if able { Hit::Day(goal) } else { Hit::Nothing }, dates::week_of(day).1.to_string(), if chosen { Look::Chosen } else { Look::Faint }, false);
                    }
                    let look = match () {
                        _ if !able => Look::Off,
                        _ if chosen && week => Look::Within,
                        _ if chosen => Look::Chosen,
                        _ if month_of(day) != self.month => Look::Faint,
                        _ => Look::Plain,
                    };
                    let gap = if week { 0.0 } else { 1.0 };
                    put((x + gap, y + 1.0, x + DAY.0 - gap, y + DAY.1 - 1.0), if able { Hit::Day(goal) } else { Hit::Nothing }, dates::date_of(day).2.to_string(), look, day == today);
                }
            }
            if e.attr("required").is_none() {
                put((PAD, h - FOOT + 4.0, PAD + 60.0, h - 6.0), Hit::Clear, "Clear".into(), Look::Link, false);
            }
            let (this, name) = match self.kind.as_str() {
                "month" => (dates::allowed(e, (month_of(today) - 1970 * 12) as f64), "This month"),
                "week" => (self.able(dom, dates::monday_of(dates::week_of(today).0, dates::week_of(today).1)), "This week"),
                _ => (self.able(dom, today), "Today"),
            };
            put((right - 80.0, h - FOOT + 4.0, right, h - 6.0), if this { Hit::Today } else { Hit::Nothing }, name.into(), if this { Look::Link } else { Look::Off }, false);
        }
        if !self.columns.is_empty() {
            let from = w - PAD - self.columns.len() as f32 * COLUMN;
            let parts = dates::parts(dom, self.node);
            for (c, column) in self.columns.iter().enumerate() {
                let x = from + c as f32 * COLUMN;
                for (row, &v) in column.items.iter().enumerate().skip(column.first).take(self.rows()) {
                    let y = PAD + (row - column.first) as f32 * DAY.1;
                    let text = match column.part {
                        Part::Half => if v == 0 { dates::ways().am.clone() } else { dates::ways().pm.clone() },
                        Part::Milli => format!("{v:03}"),
                        _ => format!("{v:02}"),
                    };
                    let look = if parts.get(column.part) == Some(v) { Look::Chosen } else if self.hour_off(dom, column.part, v, &parts) { Look::Off } else { Look::Plain };
                    put((x + 2.0, y + 1.0, x + COLUMN - 2.0, y + DAY.1 - 1.0), Hit::Time(c, v), text, look, false);
                }
            }
        }
        if self.kind == "color" {
            let y = AREA.1 + 2.0 * PAD;
            put((PAD, PAD, PAD + AREA.0, PAD + AREA.1), Hit::Area, String::new(), Look::Plain, false);
            put((PAD + 36.0, y, PAD + AREA.0, y + 24.0), Hit::Hue, String::new(), Look::Plain, false);
            let c = self.now();
            let texts = [hex(c), c.r.to_string(), c.g.to_string(), c.b.to_string()];
            let mut x = PAD;
            for (i, (text, name)) in texts.into_iter().zip(["Hex", "R", "G", "B"]).enumerate() {
                let wide = if i == 0 { 84.0 } else { 40.0 };
                let on = self.place == i + 2;
                let text = self.colour.typed.clone().filter(|_| on).unwrap_or(text);
                put((x, y + 32.0, x + wide, y + 56.0), Hit::Place(i + 2), text, if on { Look::EdgeChosen } else { Look::Edge }, false);
                put((x, y + 56.0, x + wide, y + 74.0), Hit::Nothing, name.into(), Look::Faint, false);
                x += wide + 4.0;
            }
            for (i, (v, _)) in forms::suggestions(dom, self.node).into_iter().take(27).enumerate() {
                let (x, y) = (PAD + (i % 9) as f32 * 24.0, y + 78.0 + (i / 9) as f32 * 24.0);
                let v = forms::sanitize(e, &v);
                put((x + 1.0, y + 1.0, x + 23.0, y + 23.0), Hit::Swatch(v), String::new(), Look::Edge, false);
            }
        }
        for (row, (v, _)) in self.items.iter().enumerate().skip(self.first).take(10) {
            let y = (row - self.first) as f32 * ROW;
            put((0.0, y, w, y + ROW), Hit::Item(row), v.clone(), if self.at == Some(row) { Look::Chosen } else { Look::Plain }, false);
        }
        out
    }

    /// How many rows of a clock there is room for.
    fn rows(&self) -> usize {
        if self.kind == "time" { 7 } else { 8 }
    }

    /// The colour in hand.
    fn now(&self) -> Color {
        rgb(self.colour.hue, self.colour.sat, self.colour.val)
    }

    /// May this day be chosen (the first of a week, in a picker of weeks)?
    fn able(&self, dom: &Dom, day: i64) -> bool {
        let Some(e) = dom.element(self.node) else { return false };
        if self.kind == "datetime-local" {
            return dates::limit(e, "min").is_none_or(|m| day >= day_of(m)) && dates::limit(e, "max").is_none_or(|m| day <= day_of(m)) && !dates::text("date", day as f64 * DAY_MS).is_empty();
        }
        dates::allowed(e, day as f64 * DAY_MS) && !dates::text(&self.kind, day as f64 * DAY_MS).is_empty()
    }

    /// Is all of an hour outside of the limits?
    fn hour_off(&self, dom: &Dom, part: Part, hour: u32, held: &Parts) -> bool {
        let Some(e) = dom.element(self.node).filter(|_| part == Part::Hour && self.kind == "time") else { return false };
        let h = if dates::halves(dates::ways()) { hour % 12 + 12 * held.get(Part::Half).unwrap_or(0) } else { hour } as f64 * 3_600_000.0;
        let (min, max) = (dates::limit(e, "min"), dates::limit(e, "max"));
        let (late, early) = (min.is_some_and(|m| h + 3_599_999.0 < m), max.is_some_and(|m| h > m));
        if min.zip(max).is_some_and(|(a, b)| a > b) { late && early } else { late || early }
    }

    /// Scroll the columns so that what the field holds shows in them.
    fn reveal(&mut self, dom: &Dom) {
        let (held, rows) = (dates::parts(dom, self.node), self.rows());
        for c in &mut self.columns {
            if let Some(i) = held.get(c.part).and_then(|v| c.items.iter().position(|&x| x == v)) {
                c.first = c.first.min(i).max((i + 1).saturating_sub(rows));
            }
        }
    }
}

impl Page {
    /// Open what scripts asked for since the last time.
    pub(crate) fn answer(&mut self, net: &mut Net, fonts: &mut Fonts) {
        for (n, text) in ASKED.with(|a| std::mem::take(&mut *a.borrow_mut())) {
            if n >= self.dom.nodes.len() {
                continue;
            }
            self.sync(net, fonts);
            match text {
                Some(text) => self.open_bubble(fonts, n, &text),
                None => self.open_picker(net, fonts, n),
            }
        }
    }

    /// Where an element shows in the page, also if it is in a frame of it.
    pub(crate) fn seen_at(&self, n: NodeId) -> Option<Rect> {
        let root_of = |n: NodeId| {
            let doc = self.dom.top(n);
            if doc == Dom::ROOT { self.root.as_ref() } else { self.frames.get(self.dom.frames.get(&doc)?).map(|f| &*f.root) }
        };
        let mut r = layout::rect_of(root_of(n)?, &self.dom, n)?[0];
        let mut at = n;
        loop {
            let doc = self.dom.top(at);
            if doc == Dom::ROOT {
                break;
            }
            let el = *self.dom.frames.get(&doc)?;
            let p = crate::frames::place(root_of(el)?, el)?;
            let up = p.1 - self.frames.get(&el)?.scroll;
            r = (r.0 + p.0, r.1 + up, r.2 + p.0, r.3 + up);
            at = el;
        }
        // What is fixed in the window is laid out as if the page were not scrolled.
        let styles = self.styles.as_ref()?;
        while let Some(up) = self.dom.up(at) {
            if styles.styles.get(at).and_then(|s| s.as_ref()).is_some_and(|s| s.position == Position::Fixed) {
                r = (r.0, r.1 + self.view.0, r.2, r.3 + self.view.0);
                break;
            }
            at = up;
        }
        (r.2 > r.0 && r.3 > r.1).then_some(r)
    }

    /// Does the page ask for dark controls at an element?
    fn in_dark(&self, n: NodeId) -> bool {
        if let Some(st) = self.styles.as_ref().and_then(|s| s.styles.get(n)?.as_ref()).filter(|s| s.word(crate::css::Prop::ColorScheme) != "normal") {
            return st.dark();
        }
        let meta = self.dom.descendants(Dom::ROOT).into_iter().filter_map(|n| self.dom.element(n)).find(|e| e.tag == "meta" && e.attr("name").is_some_and(|n| n.eq_ignore_ascii_case("color-scheme")));
        meta.and_then(|e| e.attr("content")).is_some_and(|c| c.contains("dark") && (!c.contains("light") || crate::settings::dark()))
    }

    /// Where something of a size goes that belongs to an element: below it, or above if there is more room.
    fn beside(&self, n: NodeId, (w, h): (f32, f32)) -> Option<Rect> {
        let r = self.seen_at(n)?;
        let room = self.room_around();
        let (below, above) = (room.3 - r.3, r.1 - room.1);
        let y = if below < h + 2.0 && above > below { r.1 - h - 2.0 } else { r.3 + 2.0 };
        let x = r.0.min(room.2 - w).max(room.0);
        let y = y.min(room.3 - h).max(room.1);
        Some((x, y, x + w, y + h))
    }

    pub(crate) fn picker_rect(&self) -> Option<Rect> {
        let p = self.input.picker.as_ref()?;
        let wide = self.seen_at(p.node).map_or(0.0, |r| r.2 - r.0);
        self.beside(p.node, p.size(&self.dom, wide))
    }

    /// Open what an input has to choose from, as its button, a key or `showPicker()` does.
    pub(crate) fn open_picker(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId) {
        let Some(e) = self.dom.element(n) else { return };
        let kind = if e.tag == "input" { forms::input_type(e) } else { e.tag.clone() };
        let able = !forms::disabled(&self.dom, n) && (e.attr("readonly").is_none() || kind == "color");
        if !able || self.input.picker.as_ref().is_some_and(|p| p.node == n && p.items.is_empty()) {
            return;
        }
        match kind.as_str() {
            "select" => self.open_list(net, fonts, n),
            "file" => self.ask_files(n),
            k if k == "color" || dates::is_date(k) => {}
            _ if forms::is_text_field(e) => self.suggest(net, fonts, n, true),
            _ => return,
        }
        if kind != "color" && !dates::is_date(&kind) {
            return;
        }
        self.input.popup = None;
        self.input.bubble = None;
        self.close_picker(net, fonts);
        let value = forms::value(&self.dom, n);
        let held = dates::number(&kind, &value).filter(|_| !value.is_empty() && kind != "color");
        let limit = |a: &str| self.dom.element(n).and_then(|e| dates::limit(e, a)).filter(|_| kind != "color");
        // An empty field opens at this day, or at the nearest it can hold.
        let scale = |v: f64| if kind == "month" { v as i64 + 1970 * 12 } else { month_of(day_of(v)) };
        let now = month_of(day_of(dates::now()));
        let month = held.map(scale).unwrap_or(now.min(limit("max").map_or(i64::MAX, scale)).max(limit("min").map_or(i64::MIN, scale)));
        let mut columns = Vec::new();
        if matches!(kind.as_str(), "time" | "datetime-local") {
            for (part, ..) in dates::shown(&self.dom, n).1 {
                if !matches!(part, Part::Hour | Part::Minute | Part::Second | Part::Milli | Part::Half) {
                    continue;
                }
                let held = dates::parts(&self.dom, n).get(part).unwrap_or(0);
                let items: Vec<u32> = dates::range(&self.dom, n, part).map_or(vec![held], |(a, b, by)| (a..=b).step_by(by as usize).collect());
                columns.push(Column { part, items, first: 0 });
            }
        }
        let (hue, sat, val) = hsv(unhex(&value));
        let place = usize::from(kind == "time");
        let mut p = Picker { node: n, kind, before: value, month, months: false, columns, place, colour: Colour { hue, sat, val, typed: None }, items: Vec::new(), at: None, first: 0, held: None, over: None };
        // A clock opens with what is chosen in the middle, or what it is now.
        let (now, rows) = (self.now_parts(&p), p.rows());
        for c in &mut p.columns {
            let i = now.get(c.part).and_then(|v| c.items.iter().rposition(|&x| x <= v)).unwrap_or(0);
            c.first = i.saturating_sub(rows / 2).min(c.items.len().saturating_sub(rows));
        }
        self.input.picker = Some(p);
        self.dom.ui.open = Some(n);
        self.restyle_states(&[n]);
        self.repaint = true;
    }

    /// Show what the list of a text field has for what is typed in it, or close that if there is nothing.
    pub(crate) fn suggest(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId, all: bool) {
        let typed = forms::raw(&self.dom, n).to_lowercase();
        let mut items = if self.writable(n) { forms::suggestions(&self.dom, n) } else { Vec::new() };
        let known = all && items.iter().any(|i| i.0.to_lowercase() == typed);
        items.retain(|i| known || i.0.to_lowercase().contains(&typed) || i.1.to_lowercase().contains(&typed));
        self.repaint |= self.input.picker.is_some() || !items.is_empty();
        if items.is_empty() || (!all && items.len() == 1 && items[0].0.to_lowercase() == typed) {
            self.close_picker(net, fonts);
            return;
        }
        let before = forms::raw(&self.dom, n);
        self.input.picker = Some(Picker { node: n, kind: "list".into(), before, month: 0, months: false, columns: Vec::new(), place: 0, colour: Colour::default(), items, at: None, first: 0, held: None, over: None });
    }

    /// Close the picker, and tell scripts if the field holds something else than when it was opened.
    pub(crate) fn close_picker(&mut self, net: &mut Net, fonts: &mut Fonts) {
        let Some(p) = self.input.picker.take() else { return };
        self.repaint = true;
        self.dom.ui.open = None;
        if p.node < self.dom.nodes.len() && p.items.is_empty() {
            self.restyle_states(&[p.node]);
            if forms::value(&self.dom, p.node) != p.before {
                self.send(net, fonts, "change", Some(p.node), (0.0, 0.0), "");
            }
        }
    }

    /// Is there a picker, and its field still to be seen? One whose field is gone closes.
    fn picker_lives(&mut self, net: &mut Net, fonts: &mut Fonts) -> bool {
        let Some((n, kind, listed)) = self.input.picker.as_ref().map(|p| (p.node, p.kind.clone(), !p.items.is_empty())) else { return false };
        self.sync(net, fonts);
        let same = self.dom.element(n).is_some_and(|e| listed || forms::input_type(e) == kind) && !forms::disabled(&self.dom, n);
        if !same || self.seen_at(n).is_none() {
            self.close_picker(net, fonts);
        }
        self.input.picker.is_some()
    }

    /// Give the field a value that was picked, and say so.
    fn picked(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId, value: String) {
        let Some(e) = self.dom.element(n) else { return };
        let value = forms::sanitize(e, &value);
        if value == forms::value(&self.dom, n) {
            return;
        }
        self.dom.untyped(n);
        self.dom.values.insert(n, value);
        self.value_changed(&[n]);
        if let Some(p) = &mut self.input.picker {
            p.reveal(&self.dom);
        }
        self.send(net, fonts, "input", Some(n), (0.0, 0.0), "");
    }

    /// What the field of a picker holds, and what it lacks as it is just now.
    fn now_parts(&self, p: &Picker) -> Parts {
        let (kind, ways) = (p.kind.as_str(), dates::ways());
        let mut held = dates::parts(&self.dom, p.node);
        let now = Parts::of(kind, &dates::text(kind, (dates::now() / 60_000.0).floor() * 60_000.0), ways);
        for part in [Part::Day, Part::Month, Part::Year, Part::Hour, Part::Minute, Part::Half] {
            if held.get(part).is_none() {
                held.set(part, now.get(part));
            }
        }
        held
    }

    /// Put a date and time together and hold it to the limits of the field.
    fn put_parts(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId, held: &Parts) {
        let Some(e) = self.dom.element(n) else { return };
        let kind = forms::input_type(e);
        let Some(v) = held.value(&kind, dates::ways()).and_then(|v| dates::number(&kind, &v)) else { return };
        let (min, max) = (dates::limit(e, "min"), dates::limit(e, "max"));
        let night = kind == "time" && min.zip(max).is_some_and(|(a, b)| a > b);
        let v = if night { v } else { max.map_or(v, |m| v.min(m)).max(min.unwrap_or(f64::MIN)) };
        self.picked(net, fonts, n, dates::text(&kind, v));
    }

    fn pick_day(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId, day: i64) {
        let Some(p) = &mut self.input.picker else { return };
        p.month = month_of(if p.kind == "week" { day + 3 } else { day });
        if p.kind != "datetime-local" {
            let text = dates::text(&p.kind, day as f64 * DAY_MS);
            self.picked(net, fonts, n, text);
            return;
        }
        let Some(mut held) = self.input.picker.as_ref().map(|p| self.now_parts(p)) else { return };
        let (y, m, d) = dates::date_of(day);
        for (part, v) in [(Part::Year, y as u32), (Part::Month, m), (Part::Day, d)] {
            held.set(part, Some(v));
        }
        self.put_parts(net, fonts, n, &held);
    }

    fn pick_colour(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId) {
        if let Some(c) = self.input.picker.as_ref().map(|p| p.now()) {
            self.repaint = true;
            self.picked(net, fonts, n, hex(c));
        }
    }

    /// The pointer is at a place of the area or the track of colours.
    fn slide_colour(&mut self, net: &mut Net, fonts: &mut Fonts, x: f32, y: f32) {
        let (Some(r), Some(p)) = (self.picker_rect(), &mut self.input.picker) else { return };
        let n = p.node;
        match p.held {
            Some(Hit::Area) => {
                p.colour.sat = ((x - r.0 - PAD) / AREA.0).clamp(0.0, 1.0);
                p.colour.val = 1.0 - ((y - r.1 - PAD) / AREA.1).clamp(0.0, 1.0);
            }
            Some(Hit::Hue) => p.colour.hue = ((x - r.0 - PAD - 42.0) / (AREA.0 - 48.0)).clamp(0.0, 1.0),
            _ => return,
        }
        self.pick_colour(net, fonts, n);
    }

    fn picker_hit(&self, x: f32, y: f32) -> Option<Hit> {
        let (r, p) = (self.picker_rect()?, self.input.picker.as_ref()?);
        if !inside(r, x, y) {
            return None;
        }
        let cells = p.cells(&self.dom, (r.2 - r.0, r.3 - r.1));
        Some(cells.into_iter().find(|c| inside(c.r, x - r.0, y - r.1)).map_or(Hit::Nothing, |c| c.hit))
    }

    /// The pointer moved; the shape it takes, if that is over a picker.
    pub(crate) fn picker_move(&mut self, net: &mut Net, fonts: &mut Fonts, x: f32, y: f32) -> Option<Cursor> {
        if !self.picker_lives(net, fonts) {
            return None;
        }
        if self.input.picker.as_ref().is_some_and(|p| p.held.is_some()) {
            self.slide_colour(net, fonts, x, y);
            return Some(Cursor::Default);
        }
        let hit = self.picker_hit(x, y);
        let p = self.input.picker.as_mut()?;
        if p.over != hit {
            if let Some(Hit::Item(i)) = hit {
                p.at = Some(i);
            }
            p.over = hit.clone();
            self.repaint = true;
        }
        hit.map(|h| if matches!(h, Hit::Place(_)) { Cursor::Text } else { Cursor::Default })
    }

    /// The button went down while a picker was open. Answers whether it was for the picker.
    pub(crate) fn picker_press(&mut self, net: &mut Net, fonts: &mut Fonts, x: f32, y: f32) -> bool {
        if !self.picker_lives(net, fonts) {
            return false;
        }
        let hit = self.picker_hit(x, y);
        let Some(p) = &mut self.input.picker else { return false };
        let n = p.node;
        let Some(hit) = hit else {
            // A press on what opened it only closes it; in a text field it goes on to the field.
            let own = self.seen_at(n).is_some_and(|r| inside(r, x, y));
            let opener = self.dom.element(n).is_some_and(|e| forms::input_type(e) == "color") || self.seen_at(n).is_some_and(|r| x >= r.2 - layout::OPENER - 2.0);
            let listed = self.input.picker.as_ref().is_some_and(|p| !p.items.is_empty());
            self.close_picker(net, fonts);
            return own && opener && !listed;
        };
        self.repaint = true;
        p.colour.typed = None;
        match hit {
            Hit::Nothing => {}
            Hit::Turn(by) => p.month += by,
            Hit::Title => p.months = !p.months,
            Hit::Month(m) if p.kind == "month" => {
                self.picked(net, fonts, n, dates::text("month", (m - 1970 * 12) as f64));
                self.close_picker(net, fonts);
            }
            Hit::Month(m) => (p.month, p.months) = (m, false),
            Hit::Day(d) => {
                let stays = p.kind == "datetime-local";
                p.place = 0;
                self.pick_day(net, fonts, n, d);
                if !stays {
                    self.close_picker(net, fonts);
                }
            }
            Hit::Clear => {
                self.picked(net, fonts, n, String::new());
                self.close_picker(net, fonts);
            }
            Hit::Today => {
                let (kind, now) = (p.kind.clone(), dates::now());
                match kind.as_str() {
                    "month" => self.picked(net, fonts, n, dates::text("month", (month_of(day_of(now)) - 1970 * 12) as f64)),
                    "datetime-local" => {
                        let held = Parts::of(&kind, &dates::text(&kind, (now / 60_000.0).floor() * 60_000.0), dates::ways());
                        self.put_parts(net, fonts, n, &held);
                    }
                    _ => self.picked(net, fonts, n, dates::text(&kind, day_of(now) as f64 * DAY_MS)),
                }
                self.close_picker(net, fonts);
            }
            Hit::Time(c, v) => {
                p.place = c + 1;
                self.pick_time(net, fonts, n, c, v);
            }
            Hit::Area | Hit::Hue => {
                p.place = usize::from(hit == Hit::Hue);
                p.held = Some(hit);
                self.slide_colour(net, fonts, x, y);
            }
            Hit::Place(i) => p.place = i,
            Hit::Swatch(v) => {
                (p.colour.hue, p.colour.sat, p.colour.val) = hsv(unhex(&v));
                self.picked(net, fonts, n, v);
            }
            Hit::Item(i) => self.take_item(net, fonts, n, i),
        }
        true
    }

    fn pick_time(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId, column: usize, v: u32) {
        let Some((mut held, part)) = self.input.picker.as_ref().and_then(|p| Some((self.now_parts(p), p.columns.get(column)?.part))) else { return };
        // What was not chosen yet is as it is now, but on a step.
        for c in self.input.picker.iter().flat_map(|p| &p.columns) {
            if let Some(now) = held.get(c.part).filter(|now| !c.items.contains(now)) {
                held.set(c.part, c.items.iter().rev().find(|&&x| x <= now).or(c.items.first()).copied());
            }
        }
        held.set(part, Some(v));
        self.put_parts(net, fonts, n, &held);
    }

    /// A suggestion goes into the field.
    fn take_item(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId, i: usize) {
        let Some(v) = self.input.picker.take().and_then(|p| p.items.get(i).map(|v| v.0.clone())) else { return };
        self.repaint = true;
        if v != forms::raw(&self.dom, n) {
            let end = v.chars().count();
            self.put(net, fonts, n, v.clone(), end, &format!("insertReplacementText:{v}"));
            self.commit(net, fonts, n);
        }
        self.close_picker(net, fonts);
    }

    /// The button went up. Answers whether a picker had hold of the pointer.
    pub(crate) fn picker_release(&mut self) -> bool {
        self.input.picker.as_mut().is_some_and(|p| p.held.take().is_some())
    }

    /// The wheel turned over a picker.
    pub(crate) fn picker_wheel(&mut self, net: &mut Net, fonts: &mut Fonts, x: f32, y: f32, dy: f32) -> bool {
        if !self.picker_lives(net, fonts) {
            return false;
        }
        let Some(hit) = self.picker_hit(x, y) else { return false };
        let right = self.picker_rect().map_or(0.0, |r| r.2);
        let Some(p) = &mut self.input.picker else { return false };
        let beside = !p.columns.is_empty() && x > right - p.columns.len() as f32 * COLUMN - PAD;
        self.repaint = true;
        let roll = |first: usize, len: usize, rows: usize| if dy > 0.0 { (first + 2).min(len.saturating_sub(rows)) } else { first.saturating_sub(2) };
        let rows = p.rows();
        match hit {
            Hit::Time(c, _) => p.columns[c].first = roll(p.columns[c].first, p.columns[c].items.len(), rows),
            Hit::Item(_) => p.first = roll(p.first, p.items.len(), 10),
            // Beside the days there is a clock, perhaps with room below it.
            _ if beside => {}
            _ if p.calendar() || p.kind == "month" => p.month += (if dy > 0.0 { 1 } else { -1 }) * (if p.months || p.kind == "month" { 12 } else { 1 }),
            _ => {}
        }
        true
    }

    /// A key for the list of a text field, which keeps the rest of them for itself.
    pub(crate) fn suggest_key(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId, name: &str) -> bool {
        let Some(p) = self.input.picker.as_mut().filter(|p| !p.items.is_empty()) else {
            let opens = matches!(name, "ArrowDown" | "ArrowUp") && self.dom.element(n).is_some_and(|e| e.attr("list").is_some() && forms::input_type(e) != "number");
            if opens {
                self.suggest(net, fonts, n, true);
            }
            return opens && self.input.picker.is_some();
        };
        self.repaint = true;
        let last = p.items.len() - 1;
        match name {
            "ArrowDown" => p.at = Some(p.at.map_or(0, |a| if a == last { 0 } else { a + 1 })),
            "ArrowUp" => p.at = Some(p.at.map_or(last, |a| if a == 0 { last } else { a - 1 })),
            "Escape" => self.close_picker(net, fonts),
            "Enter" if p.at.is_some() => {
                let i = p.at.unwrap_or(0);
                self.take_item(net, fonts, n, i);
            }
            _ => return false,
        }
        if let Some(p) = &mut self.input.picker {
            let a = p.at.unwrap_or(0);
            p.first = p.first.min(a).max((a + 1).saturating_sub(10));
        }
        true
    }

    /// A key pressed while a picker is open, which has the keyboard then. False if there is none.
    pub(crate) fn picker_key(&mut self, net: &mut Net, fonts: &mut Fonts, name: &str, mods: u32) -> bool {
        if self.input.picker.as_ref().is_none_or(|p| !p.items.is_empty()) || !self.picker_lives(net, fonts) {
            return false;
        }
        self.repaint = true;
        let Some(p) = &mut self.input.picker else { return false };
        let n = p.node;
        match name {
            "Escape" => {
                // First the value goes back to what it was, and only then does the picker close.
                let before = p.before.clone();
                if forms::value(&self.dom, n) == before {
                    self.close_picker(net, fonts);
                } else {
                    (p.colour.hue, p.colour.sat, p.colour.val) = hsv(unhex(&before));
                    p.colour.typed = None;
                    self.picked(net, fonts, n, before);
                }
                return true;
            }
            "Enter" | "F4" => {
                if p.calendar() && name == "Enter" && forms::value(&self.dom, n).is_empty() {
                    let day = self.day_in_hand();
                    if self.input.picker.as_ref().is_some_and(|p| p.able(&self.dom, day)) {
                        self.pick_day(net, fonts, n, day);
                    }
                }
                self.close_picker(net, fonts);
                return true;
            }
            _ => {}
        }
        match p.kind.as_str() {
            "color" => self.colour_key(net, fonts, n, name, mods),
            "month" => {
                let by: i32 = match name {
                    "ArrowLeft" => -1,
                    "ArrowRight" => 1,
                    "ArrowUp" => -4,
                    "ArrowDown" => 4,
                    "PageUp" => -12,
                    "PageDown" => 12,
                    _ => return true,
                };
                let now = dates::number("month", &forms::value(&self.dom, n)).unwrap_or((month_of(day_of(dates::now())) - 1970 * 12) as f64);
                let Some(e) = self.dom.element(n) else { return true };
                // What cannot be had is gone over.
                let to = (0..240).map(|i| now + (by + by.signum() * i) as f64).find(|&m| dates::allowed(e, m) && !dates::text("month", m).is_empty());
                if let Some(m) = to {
                    p.month = m as i64 + 1970 * 12;
                    self.picked(net, fonts, n, dates::text("month", m));
                }
            }
            _ if name == "Tab" && p.calendar() => {
                let k = p.columns.len() + 1;
                p.place = (if mods & SHIFT != 0 { p.place + k - 1 } else { p.place + 1 }) % k;
            }
            _ if p.place == 0 => self.day_key(net, fonts, n, name),
            _ => self.clock_key(net, fonts, n, name, mods),
        }
        true
    }

    /// The day the keys go from: the one chosen, or this day.
    fn day_in_hand(&self) -> i64 {
        let Some(p) = &self.input.picker else { return 0 };
        let day = dates::number(&p.kind, &forms::value(&self.dom, p.node)).map(day_of).unwrap_or(day_of(dates::now()));
        if p.kind == "week" { day - (dates::weekday(day) as i64 + 6) % 7 } else { day }
    }

    fn day_key(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId, name: &str) {
        let day = self.day_in_hand();
        let Some(p) = &mut self.input.picker else { return };
        p.months = false;
        let week = p.kind == "week";
        let monday = |d: i64| if week { d - (dates::weekday(d) as i64 + 6) % 7 } else { d };
        let to = match name {
            "ArrowLeft" => day - if week { 7 } else { 1 },
            "ArrowRight" => day + if week { 7 } else { 1 },
            "ArrowUp" => day - 7,
            "ArrowDown" => day + 7,
            "PageUp" => monday(in_month(day, -1)),
            "PageDown" => monday(in_month(day, 1)),
            "Home" => monday(first_of(month_of(day))),
            "End" => monday(first_of(month_of(day) + 1) - 1),
            _ => return,
        };
        // A day that cannot be chosen is gone over, to the next one beyond; from an end of a month, back.
        let on = (to - day).signum() * (if matches!(name, "Home" | "End") { -1 } else { 1 }) * (if week { 7 } else { 1 });
        if let Some(d) = (0..800).map(|i| to + on * i).find(|&d| p.able(&self.dom, d)).filter(|_| to != day) {
            self.pick_day(net, fonts, n, d);
        }
    }

    fn clock_key(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId, name: &str, mods: u32) {
        let Some(p) = &mut self.input.picker else { return };
        let (c, k) = (p.place - 1, p.columns.len());
        let back = name == "ArrowLeft" || (name == "Tab" && mods & SHIFT != 0);
        match name {
            "ArrowLeft" | "ArrowRight" | "Tab" => p.place = if back { c.max(1) } else { (c + 2).min(k) },
            "ArrowUp" | "ArrowDown" | "Home" | "End" => {
                let Some(now) = self.input.picker.as_ref().map(|p| self.now_parts(p)) else { return };
                let Some(column) = self.input.picker.as_ref().and_then(|p| p.columns.get(c)) else { return };
                let len = column.items.len();
                let at = now.get(column.part).and_then(|v| column.items.iter().rposition(|&x| x <= v)).unwrap_or(0);
                let to = column.items[match name {
                    "ArrowUp" => (at + len - 1) % len,
                    "ArrowDown" => (at + 1) % len,
                    "Home" => 0,
                    _ => len - 1,
                }];
                self.pick_time(net, fonts, n, c, to);
            }
            _ => {}
        }
    }

    fn colour_key(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId, name: &str, mods: u32) {
        let clip = self.input.clip.clone();
        let Some(p) = &mut self.input.picker else { return };
        if name == "Tab" {
            p.place = (if mods & SHIFT != 0 { p.place + 5 } else { p.place + 1 }) % 6;
            p.colour.typed = None;
            return;
        }
        let way = match name {
            "ArrowLeft" => (-1.0, 0.0),
            "ArrowRight" => (1.0, 0.0),
            "ArrowUp" => (0.0, 1.0),
            "ArrowDown" => (0.0, -1.0),
            _ => (0.0, 0.0),
        };
        if p.place < 2 {
            if way == (0.0, 0.0) {
                return;
            }
            let far = if mods & CTRL != 0 { 10.0 } else { 1.0 };
            if p.place == 1 {
                p.colour.hue = (p.colour.hue + (way.0 + way.1) * far / 360.0).clamp(0.0, 1.0);
            } else {
                p.colour.sat = (p.colour.sat + way.0 * far / 255.0).clamp(0.0, 1.0);
                p.colour.val = (p.colour.val + way.1 * far / 255.0).clamp(0.0, 1.0);
            }
            self.pick_colour(net, fonts, n);
            return;
        }
        // One of the fields: what is typed takes the place of what stood there, and counts once it is a colour.
        let now = p.now();
        let mut parts = [now.r, now.g, now.b];
        let which = p.place;
        let stood = if which == 2 { hex(now) } else { parts[which - 3].to_string() };
        if which > 2 && way.1 != 0.0 {
            parts[which - 3] = parts[which - 3].saturating_add_signed(way.1 as i8);
            p.colour.typed = None;
        } else {
            let text = match name {
                "Backspace" => {
                    let mut t = p.colour.typed.take().unwrap_or(stood);
                    t.pop();
                    t
                }
                "v" | "V" if mods & CTRL != 0 => crate::interact::paste(&clip).trim().to_string(),
                _ if name.chars().count() == 1 && mods & CTRL == 0 && (name.as_bytes()[0].is_ascii_digit() || (which == 2 && (name == "#" || name.as_bytes()[0].is_ascii_hexdigit()))) => p.colour.typed.take().unwrap_or_default() + name,
                _ => return,
            };
            let text: String = text.chars().take(if which == 2 { 7 } else { 3 }).collect();
            p.colour.typed = Some(text.clone());
            if which > 2 {
                let Ok(v) = text.parse::<u8>() else { return };
                parts[which - 3] = v;
            } else {
                let digits: Vec<u8> = text.trim_start_matches('#').bytes().filter_map(|b| (b as char).to_digit(16)).map(|d| d as u8).collect();
                parts = match digits[..] {
                    [r, g, b] => [r * 17, g * 17, b * 17],
                    [a, b, c, d, e, f] => [a * 16 + b, c * 16 + d, e * 16 + f],
                    _ => return,
                };
            }
        }
        let c = Color::rgb(parts[0], parts[1], parts[2]);
        (p.colour.hue, p.colour.sat, p.colour.val) = hsv(c);
        self.picked(net, fonts, n, hex(c));
    }

    // ───────────────────────────── the bubble ─────────────────────────────

    /// Say at a field what is wrong with it, for a while or until the user does something about it.
    pub(crate) fn open_bubble(&mut self, fonts: &mut Fonts, n: NodeId, text: &str) {
        let title = self.dom.element(n).filter(|_| forms::validity(&self.dom, n).is_some_and(|f| f & forms::PATTERN_MISMATCH != 0)).and_then(|e| e.attr("title")).unwrap_or("").to_string();
        let font = fonts.resolve(&["sans-serif".to_string()], 400, false);
        let room = (self.view.1 - 80.0).clamp(80.0, 320.0);
        let mut wrap = |text: &str| {
            let mut lines = vec![String::new()];
            for line in text.lines() {
                for word in line.split_whitespace() {
                    let last = lines.last().cloned().unwrap_or_default();
                    let longer = if last.is_empty() { word.to_string() } else { format!("{last} {word}") };
                    if last.is_empty() || fonts.measure(font, 13.0, &longer) <= room {
                        *lines.last_mut().unwrap() = longer;
                    } else {
                        lines.push(word.to_string());
                    }
                }
                lines.push(String::new());
            }
            lines.retain(|l| !l.is_empty());
            lines
        };
        let mut lines = wrap(text);
        let own = lines.len();
        lines.extend(wrap(&title));
        let long = (text.chars().count() + title.chars().count()) as f64 * 50.0;
        self.input.bubble = Some(Bubble { node: n, lines, title: own, until: self.now() + long.max(5000.0) });
        self.repaint = true;
    }

    /// The bubble goes when its time is up. Answers how long that is.
    pub(crate) fn bubble_wait(&mut self) -> Option<std::time::Duration> {
        let left = self.input.bubble.as_ref()?.until - self.now();
        if left <= 0.0 {
            self.input.bubble = None;
            self.repaint = true;
            return None;
        }
        Some(std::time::Duration::from_secs_f64(left / 1000.0))
    }

    // ───────────────────────────── drawing ─────────────────────────────

    /// Draw what is open over the page.
    pub(crate) fn paint_picker(&self, canvas: &mut Canvas, fonts: &mut Fonts, by: (f32, f32)) {
        self.paint_bubble(canvas, fonts, by);
        let (Some(p), Some(r)) = (&self.input.picker, self.picker_rect()) else { return };
        let paints = if self.in_dark(p.node) { DARK } else { LIGHT };
        let r = moved(r, by);
        sheet(canvas, r, if p.items.is_empty() { 6.0 } else { 2.0 }, &paints);
        let (plain, bold) = (fonts.resolve(&["sans-serif".to_string()], 400, false), fonts.resolve(&["sans-serif".to_string()], 700, false));
        for c in p.cells(&self.dom, (r.2 - r.0, r.3 - r.1)) {
            let b = (c.r.0 + r.0, c.r.1 + r.1, c.r.2 + r.0, c.r.3 + r.1);
            match &c.hit {
                Hit::Area => {
                    self.paint_area(canvas, b, p);
                    continue;
                }
                Hit::Hue => {
                    paint_hue(canvas, b, p, &paints);
                    continue;
                }
                Hit::Swatch(v) => {
                    canvas.fill_rrect(b, [(4.0, 4.0); 4], unhex(v));
                    canvas.stroke_rrect(b, [(4.0, 4.0); 4], [1.0; 4], [paints.edge; 4]);
                    continue;
                }
                _ => {}
            }
            let over = p.over.as_ref() == Some(&c.hit) && c.hit != Hit::Nothing;
            let list = matches!(c.hit, Hit::Item(_));
            let round = if list { [(0.0, 0.0); 4] } else { [(4.0, 4.0); 4] };
            let (back, ink) = match c.look {
                Look::Chosen => (Some(paints.blue), paints.on_blue),
                Look::Within => (Some(paints.within), paints.ink),
                _ if over => (Some(paints.over), if c.look == Look::Link { paints.blue } else { paints.ink }),
                Look::Faint => (None, paints.faint),
                Look::Off => (None, paints.off),
                Look::Link => (None, paints.blue),
                _ => (None, paints.ink),
            };
            if let Some(back) = back {
                canvas.fill_rrect(b, if c.look == Look::Within { [(0.0, 0.0); 4] } else { round }, back);
            }
            if c.now && c.look != Look::Chosen {
                canvas.stroke_rrect(b, round, [1.0; 4], [paints.blue; 4]);
            }
            if matches!(c.look, Look::Edge | Look::EdgeChosen) {
                let on = c.look == Look::EdgeChosen;
                canvas.stroke_rrect(b, round, [if on { 2.0 } else { 1.0 }; 4], [if on { paints.blue } else { paints.edge }; 4]);
            }
            let font = if c.look == Look::Strong { bold } else { plain };
            let wide = fonts.measure(font, 13.0, &c.text);
            let x = if matches!(c.look, Look::Strong) || list || c.hit == Hit::Clear { b.0 + 8.0 } else { (b.0 + b.2 - wide) / 2.0 };
            let line = (b.1 + b.3) / 2.0 + 4.5;
            if let Hit::Turn(by) = c.hit {
                arrow(canvas, (b.0 + b.2) / 2.0, (b.1 + b.3) / 2.0, by < 0, ink);
                continue;
            }
            canvas.text(fonts, font, 13.0, x, line, &c.text, ink, 0.0);
            if c.hit == Hit::Title {
                canvas.fill_poly(&[(x + wide + 6.0, line - 6.0), (x + wide + 14.0, line - 6.0), (x + wide + 10.0, line - 2.0)], ink);
            }
            if let Hit::Item(i) = c.hit {
                let name = &p.items[i].1;
                let w = fonts.measure(plain, 12.0, name);
                if x + wide + w + 16.0 < b.2 {
                    canvas.text(fonts, plain, 12.0, b.2 - w - 8.0, line, name, if c.look == Look::Chosen { ink } else { paints.faint }, 0.0);
                }
            }
        }
        // What the keys go to has a line about it, where that is not plain from what is chosen.
        if p.place > 0 && p.kind != "color" {
            let x = r.2 - PAD - (p.columns.len() + 1 - p.place) as f32 * COLUMN;
            canvas.stroke_rrect((x, r.1 + PAD - 3.0, x + COLUMN, r.1 + PAD + p.rows() as f32 * DAY.1 + 3.0), [(6.0, 6.0); 4], [1.0; 4], [paints.blue; 4]);
        }
    }

    fn paint_area(&self, canvas: &mut Canvas, b: Rect, p: &Picker) {
        let (w, h) = (AREA.0 as usize, AREA.1 as usize);
        for i in 0..w {
            for j in 0..h {
                let c = rgb(p.colour.hue, i as f32 / (w - 1) as f32, 1.0 - j as f32 / (h - 1) as f32);
                let (x, y) = (b.0 + i as f32, b.1 + j as f32);
                canvas.fill_rect(x, y, x + 1.0, y + 1.0, c);
            }
        }
        let (x, y) = (b.0 + p.colour.sat * (b.2 - b.0), b.1 + (1.0 - p.colour.val) * (b.3 - b.1));
        ring(canvas, x, y, p.now(), p.place == 0);
    }

    /// Where the message about a field is, its point and all.
    pub(crate) fn bubble_rect(&self, fonts: &mut Fonts) -> Option<Rect> {
        let b = self.input.bubble.as_ref()?;
        let font = fonts.resolve(&["sans-serif".to_string()], 400, false);
        let wide = b.lines.iter().map(|l| fonts.measure(font, 13.0, l)).fold(0.0, f32::max);
        self.beside(b.node, (wide + 56.0, (b.lines.len() as f32 * 18.0 + 16.0).max(40.0) + 8.0))
    }

    fn paint_bubble(&self, canvas: &mut Canvas, fonts: &mut Fonts, by: (f32, f32)) {
        let Some(b) = &self.input.bubble else { return };
        let Some(at) = self.seen_at(b.node) else { return };
        let paints = if self.in_dark(b.node) { DARK } else { LIGHT };
        let font = fonts.resolve(&["sans-serif".to_string()], 400, false);
        let Some(r) = self.bubble_rect(fonts) else { return };
        let (at, r) = (moved(at, by), moved(r, by));
        // The point of the bubble is at the field, on the side it is on.
        let under = r.1 >= at.1;
        let r = if under { (r.0, r.1 + 8.0, r.2, r.3) } else { (r.0, r.1, r.2, r.3 - 8.0) };
        sheet(canvas, r, 4.0, &paints);
        let x = (at.0 + (at.2 - at.0).min(60.0) / 2.0).clamp(r.0 + 12.0, r.2 - 12.0);
        let (y, tip) = if under { (r.1, r.1 - 8.0) } else { (r.3, r.3 + 8.0) };
        canvas.fill_poly(&[(x - 9.0, y), (x, tip), (x + 9.0, y)], paints.edge);
        let on = if under { 1.5 } else { -1.5 };
        canvas.fill_poly(&[(x - 9.0, y + on), (x, tip + on), (x + 9.0, y + on)], paints.back);
        canvas.fill_rrect((r.0 + 10.0, r.1 + 9.0, r.0 + 32.0, r.1 + 31.0), [(3.0, 3.0); 4], Color::rgb(244, 144, 12));
        canvas.fill_rrect((r.0 + 19.5, r.1 + 12.5, r.0 + 22.5, r.1 + 22.5), [(1.0, 1.0); 4], Color::WHITE);
        canvas.fill_rrect((r.0 + 19.5, r.1 + 24.5, r.0 + 22.5, r.1 + 27.5), [(1.0, 1.0); 4], Color::WHITE);
        let top = (r.1 + r.3) / 2.0 - b.lines.len() as f32 * 9.0;
        for (i, l) in b.lines.iter().enumerate() {
            canvas.text(fonts, font, 13.0, r.0 + 42.0, top + i as f32 * 18.0 + 13.5, l, if i < b.title { paints.ink } else { paints.faint }, 0.0);
        }
    }
}

fn moved(r: Rect, by: (f32, f32)) -> Rect {
    (r.0 + by.0, r.1 + by.1, r.2 + by.0, r.3 + by.1)
}

/// The sheet something is drawn on, with its shadow.
fn sheet(canvas: &mut Canvas, r: Rect, round: f32, paints: &Paints) {
    for i in 0..6 {
        let k = i as f32;
        canvas.fill_rrect((r.0 - k, r.1 - k + 3.0, r.2 + k, r.3 + k + 3.0), [(round + k, round + k); 4], Color { r: 0, g: 0, b: 0, a: 10 });
    }
    canvas.fill_rrect((r.0 - 1.0, r.1 - 1.0, r.2 + 1.0, r.3 + 1.0), [(round + 1.0, round + 1.0); 4], paints.edge);
    canvas.fill_rrect(r, [(round, round); 4], paints.back);
}

fn arrow(canvas: &mut Canvas, x: f32, y: f32, up: bool, c: Color) {
    let d = if up { -1.0 } else { 1.0 };
    canvas.fill_rect(x - 0.75, y - 5.0, x + 0.75, y + 5.0, c);
    for s in [-1.0, 1.0] {
        canvas.fill_poly(&[(x + 4.5 * s, y + 0.5 * d), (x + 4.5 * s, y + 2.0 * d), (x, y + 6.0 * d), (x, y + 4.5 * d)], c);
    }
}

fn ring(canvas: &mut Canvas, x: f32, y: f32, c: Color, held: bool) {
    canvas.fill_circle(x, y, if held { 9.0 } else { 8.0 }, if held { Color::rgb(26, 115, 232) } else { Color::rgb(95, 99, 104) });
    canvas.fill_circle(x, y, 7.0, Color::WHITE);
    canvas.fill_circle(x, y, 5.0, c);
}

/// The colour in hand, and the track of all there are.
fn paint_hue(canvas: &mut Canvas, b: Rect, p: &Picker, paints: &Paints) {
    let (from, to, y) = (b.0 + 6.0, b.2 - 6.0, (b.1 + b.3) / 2.0);
    for i in 0..96 {
        let (a, z) = (i as f32 / 96.0, (i + 1) as f32 / 96.0);
        canvas.fill_rect(from + a * (to - from), y - 5.0, from + z * (to - from), y + 5.0, rgb(a, 1.0, 1.0));
    }
    ring(canvas, from + p.colour.hue * (to - from), y, rgb(p.colour.hue, 1.0, 1.0), p.place == 1);
    canvas.fill_circle(b.0 - 22.0, y, 12.0, paints.edge);
    canvas.fill_circle(b.0 - 22.0, y, 11.0, p.now());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interact::tests::Hands;

    const HEAR: &str = "<script>var heard = []; for (const k of ['input','change','invalid','submit']) addEventListener(k, e => heard.push(k), true)</script>";

    fn page(html: &str) -> Hands {
        Hands::of(&format!("<!DOCTYPE html><body style='margin:0'>{HEAR}{html}"), true)
    }

    /// Press the middle of the first place of the open picker that is for this.
    #[track_caller]
    fn take(h: &mut Hands, of: impl Fn(&Cell) -> bool) {
        h.page.layout(&mut h.net, &mut h.fonts, 800.0, 600.0);
        let r = h.page.picker_rect().expect("a picker is open");
        let cells = h.page.input.picker.as_ref().unwrap().cells(&h.page.dom, (r.2 - r.0, r.3 - r.1));
        let c = cells.iter().find(|c| of(c)).expect("there is such a place").r;
        h.press(r.0 + (c.0 + c.2) / 2.0, r.1 + (c.1 + c.3) / 2.0, 1);
    }

    #[track_caller]
    fn named(h: &mut Hands, text: &str) {
        take(h, |c| c.text == text && !matches!(c.look, Look::Faint | Look::Off));
    }

    fn open(h: &Hands) -> bool {
        h.page.input.picker.is_some()
    }

    /// Press the button at the end of a field.
    fn opener(h: &mut Hands, id: &str) {
        let (_, t, r, b) = h.rect(id);
        h.press(r - 9.0, (t + b) / 2.0, 1);
    }

    #[test]
    fn a_day_is_chosen_from_the_calendar() {
        let mut h = page("<style>input:open { color: red }</style><input type=date id=i value=2024-02-10 min=2024-02-05 step=1><p id=p>x");
        opener(&mut h, "i");
        assert!(open(&h) && h.eval("i.matches(':open')") == "true");
        named(&mut h, "20");
        assert_eq!((h.value("i").as_str(), open(&h), h.heard().as_str()), ("2024-02-20", false, "input, change"));
        // What is before the least cannot be had, and another month is a press away.
        opener(&mut h, "i");
        take(&mut h, |c| c.text == "4" && c.look == Look::Off);
        assert!(open(&h) && h.value("i") == "2024-02-20");
        take(&mut h, |c| c.hit == Hit::Turn(1));
        named(&mut h, "31");
        assert_eq!(h.value("i"), "2024-03-31");
        // By way of the months of the year.
        opener(&mut h, "i");
        named(&mut h, "March 2024");
        named(&mut h, "Jul");
        named(&mut h, "1");
        assert_eq!(h.value("i"), "2024-07-01");
        opener(&mut h, "i");
        named(&mut h, "Today");
        assert_eq!(h.value("i"), "2026-05-14");
        opener(&mut h, "i");
        named(&mut h, "Clear");
        assert_eq!((h.value("i").as_str(), open(&h)), ("", false));
        // A press beside it, or on what opened it, closes it.
        h.heard();
        opener(&mut h, "i");
        opener(&mut h, "i");
        assert!(!open(&h));
        opener(&mut h, "i");
        let (x, y) = h.middle("p");
        h.press(x + 500.0, y, 1);
        assert_eq!((open(&h), h.heard().as_str()), (false, ""));
    }

    #[test]
    fn the_calendar_goes_by_the_keys() {
        let mut h = page("<input type=date id=i value=2024-01-31 step=2 min=2024-01-01>");
        h.click("i");
        h.keys(&["F4", "ArrowRight"]);
        // Every other day only: the next is gone over.
        assert_eq!((h.value("i").as_str(), h.heard().as_str()), ("2024-02-02", "input"));
        h.keys(&["PageDown", "ArrowDown", "Home"]);
        assert_eq!(h.value("i"), "2024-03-01");
        h.keys(&["End", "ArrowUp", "ArrowLeft"]);
        assert_eq!(h.value("i"), "2024-03-21");
        // Escape takes it back first, and closes then.
        h.heard();
        h.keys(&["Escape"]);
        assert_eq!((h.value("i").as_str(), open(&h), h.heard().as_str()), ("2024-01-31", true, "input"));
        h.keys(&["Escape"]);
        assert_eq!((open(&h), h.heard().as_str()), (false, ""));
        h.key("ArrowDown", crate::interact::ALT);
        h.keys(&["ArrowRight", "Enter"]);
        assert_eq!((open(&h), h.heard().as_str()), (false, "input, change"));
        // Nothing chosen: Enter takes this day.
        let mut h = page("<input type=date id=i>");
        h.click("i");
        h.keys(&["F4", "Enter"]);
        assert_eq!(h.value("i"), "2026-05-14");
    }

    #[test]
    fn weeks_months_and_times() {
        let mut h = page("<input type=week id=w value=2024-W10><input type=month id=m value=2024-03 max=2024-08><input type=time id=t value=10:30><input type=time id=s step=1800 min=09:00 max=17:00><input type=datetime-local id=l>");
        opener(&mut h, "w");
        named(&mut h, "20");
        assert_eq!(h.value("w"), "2024-W12");
        opener(&mut h, "w");
        h.keys(&["ArrowLeft", "ArrowDown", "PageDown", "Enter"]);
        assert_eq!(h.value("w"), "2024-W16");
        opener(&mut h, "m");
        take(&mut h, |c| c.text == "Sep" && c.look == Look::Off);
        named(&mut h, "May");
        assert_eq!(h.value("m"), "2024-05");
        opener(&mut h, "m");
        h.keys(&["ArrowRight", "ArrowUp", "Enter"]);
        assert_eq!(h.value("m"), "2024-02");
        opener(&mut h, "m");
        h.keys(&["PageDown", "ArrowDown", "ArrowDown", "Enter"]);
        assert_eq!(h.value("m"), "2024-06");
        opener(&mut h, "t");
        named(&mut h, "PM");
        named(&mut h, "11");
        assert!(open(&h), "a time is put together from several");
        h.keys(&["ArrowRight", "ArrowDown", "Enter"]);
        assert_eq!(h.value("t"), "23:31");
        opener(&mut h, "s");
        h.keys(&["ArrowDown", "ArrowRight", "End", "Enter"]);
        assert_eq!(h.value("s"), "10:30");
        opener(&mut h, "l");
        h.keys(&["ArrowRight"]);
        assert_eq!(h.value("l"), "2026-05-15T09:41");
        h.keys(&["Tab", "ArrowDown", "Enter"]);
        assert_eq!(h.value("l"), "2026-05-15T10:41");
        // The wheel goes through the months, and through the hours.
        opener(&mut h, "l");
        h.page.layout(&mut h.net, &mut h.fonts, 800.0, 600.0);
        let r = h.page.picker_rect().unwrap();
        assert!(h.page.wheel(&mut h.net, &mut h.fonts, r.0 + 40.0, r.1 + 80.0, 100.0));
        assert!(h.page.wheel(&mut h.net, &mut h.fonts, r.2 - 20.0, r.1 + 80.0, 100.0));
        named(&mut h, "3");
        assert_eq!(h.value("l"), "2026-06-03T10:41");
        named(&mut h, "Today");
        assert_eq!(h.value("l"), "2026-05-14T09:41");
    }

    #[test]
    fn a_colour_is_mixed_or_typed() {
        let mut h = page("<input type=color id=i value='#336699' list=c><datalist id=c><option value='#ff0000'><option>#00FF00<option>nonsense</datalist>");
        h.click("i");
        h.settle();
        take(&mut h, |c| c.hit == Hit::Swatch("#00ff00".into()));
        assert_eq!((h.value("i").as_str(), open(&h), h.heard().as_str()), ("#00ff00", true, "input"));
        take(&mut h, |c| c.hit == Hit::Area);
        assert_eq!(h.value("i"), "#408040");
        take(&mut h, |c| c.hit == Hit::Hue);
        assert_eq!(h.value("i"), "#408080");
        // Hex and the three numbers, by the keyboard.
        h.keys(&["Tab", "1", "2", "3"]);
        assert_eq!(h.value("i"), "#112233");
        h.keys(&["Tab", "2", "5", "5", "Tab", "ArrowUp"]);
        assert_eq!(h.value("i"), "#ff2333");
        h.keys(&["Backspace", "Tab", "Tab", "ArrowDown"]);
        assert_eq!(h.value("i").len(), 7);
        h.heard();
        h.keys(&["Enter"]);
        assert_eq!(h.heard(), "change");
        // Without scripts of the page's own it opens all the same.
        let mut h = Hands::still("<input type=color id=i>");
        h.click("i");
        assert!(open(&h));
    }

    #[test]
    fn a_list_suggests_what_to_type() {
        let mut h = page("<input id=i list=l><datalist id=l><option>Oslo<option>Osaka<option value=Lima label='Peru: Lima'></datalist>");
        h.click("i");
        h.type_in("os");
        assert_eq!(h.page.input.picker.as_ref().unwrap().items.len(), 2);
        h.heard();
        h.keys(&["ArrowDown", "ArrowDown", "Enter"]);
        assert_eq!((h.value("i").as_str(), open(&h), h.heard().as_str()), ("Osaka", false, "input, change"));
        h.eval("i.value = ''; 1");
        h.type_in("p");
        named(&mut h, "Lima");
        assert_eq!(h.value("i"), "Lima");
        // All of them show by the arrow; Escape, or what fits none, puts them away.
        h.keys(&["ArrowDown"]);
        assert_eq!(h.page.input.picker.as_ref().unwrap().items.len(), 3);
        h.keys(&["Escape"]);
        assert!(!open(&h));
        h.type_in("zz");
        assert!(!open(&h));
    }

    #[test]
    fn a_picker_stays_within_the_window_and_by_its_field() {
        let mut h = page("<input type=date id=i style='position:absolute;right:0;top:570px'><div style='height:3000px'></div>");
        opener(&mut h, "i");
        h.page.layout(&mut h.net, &mut h.fonts, 800.0, 600.0);
        let (at, r) = (h.rect("i"), h.page.picker_rect().unwrap());
        assert!(r.2 <= 800.0 && r.3 <= at.1 + 1.0 && r.1 >= 0.0, "above it, as there is no room below: {r:?}");
        // With the page scrolled it goes along, and its room is that of the view.
        h.page.view.0 = 300.0;
        assert!(h.page.picker_rect().unwrap().1 >= at.3 - 1.0);
        // A field that is taken out of the page takes its picker with it, as one switched off does.
        h.eval("i.disabled = true; 1");
        h.keys(&["ArrowDown"]);
        assert!(!open(&h));
    }

    #[test]
    fn a_script_opens_one_only_for_the_user() {
        let mut h = page("<input type=date id=i><input type=date id=r readonly><button id=b onclick='i.showPicker()'>open</button><input type=button id=t>");
        let ask = |h: &mut Hands, id: &str| h.eval(&format!("try {{ {id}.showPicker(); 'yes' }} catch (e) {{ e.name + ': ' + e.message }}"));
        assert_eq!(ask(&mut h, "i"), "NotAllowedError: Failed to execute 'showPicker' on 'HTMLInputElement': HTMLInputElement::showPicker() requires user activation.");
        assert_eq!(ask(&mut h, "r"), "InvalidStateError: Failed to execute 'showPicker' on 'HTMLInputElement': HTMLInputElement::showPicker() cannot be used on immutable controls.");
        h.click("b");
        h.settle();
        assert!(open(&h));
    }

    #[test]
    fn the_first_wrong_field_says_what_is_wrong() {
        let mut h = page("<form id=f><input id=a><input id=i required><input id=j required pattern=x title='Only an x'><button id=b>Send</button></form><div style='height:2000px'></div><form><input id=far required></form>");
        h.click("b");
        h.settle();
        let says = |h: &Hands| h.page.input.bubble.as_ref().map(|b| b.lines.join("|")).unwrap_or_default();
        assert_eq!((says(&h).as_str(), h.focused().as_str(), h.heard().as_str()), ("Please fill out this field.", "i", "invalid, invalid"));
        // Typing makes it go.
        h.type_in("x");
        assert_eq!(says(&h), "");
        h.eval("j.value = 'y'; 1");
        h.click("b");
        h.settle();
        assert_eq!(says(&h), "Please match the requested format.|Only an x");
        h.keys(&["Escape"]);
        assert_eq!(says(&h), "");
        // So does its time, and so does going elsewhere.
        h.eval("f.reportValidity()");
        h.settle();
        assert!(h.page.bubble_wait().is_some());
        h.click("a");
        assert_eq!(says(&h), "");
        h.eval("f.reportValidity()");
        h.settle();
        h.page.input.bubble.as_mut().unwrap().until = 0.0;
        assert!(h.page.bubble_wait().is_none() && says(&h).is_empty());
        // What the page sees to itself is left to it, and what it says itself is said.
        h.eval("j.addEventListener('invalid', e => e.preventDefault(), {once: true}); f.reportValidity()");
        h.settle();
        assert_eq!(says(&h), "");
        h.eval("a.setCustomValidity('Not that one'); a.reportValidity()");
        h.settle();
        assert_eq!(says(&h), "Not that one");
        // Without scripts just the same.
        let mut h = Hands::still("<form><input type=email id=i value=a@><button id=b>Send</button></form>");
        h.click("b");
        assert!(h.page.input.bubble.is_some() && h.page.pending_nav.is_none());
    }

    #[test]
    fn inputs_turn_into_others_and_radio_buttons_keep_company() {
        let mut h = Hands::on("<form id=f><input type=radio name=r id=a checked><input type=radio name=r id=b checked></form><input id=x><input type=checkbox id=c disabled>");
        // What an input held goes along, as far as the new type allows.
        assert_eq!(h.eval("x.value = 'one'; x.type = 'hidden'; const was = x.getAttribute('value'); x.type = 'text'; [was, x.value, x.selectionStart]"), "one,one,0");
        assert_eq!(h.eval("x.value = 'two'; x.type = 'file'; x.type = 'text'; x.value"), "one");
        assert_eq!(h.eval("x.value = ' me@b\u{fc}cher.example '; x.type = 'email'; x.value"), "me@xn--bcher-kva.example");
        assert_eq!(h.eval("x.type = 'date'; x.value = '2024-02-30'; x.type = 'checkbox'; x.removeAttribute('value'); [x.value, x.type]"), "on,checkbox");
        // One of a group is ticked, in a page, a form of no page and a loose tree.
        assert_eq!(h.eval("[a.checked, b.checked]"), "false,true");
        assert_eq!(h.eval("const d = document.createElement('div'); d.innerHTML = '<input type=radio name=r required><input type=radio name=r>'; [window.p, window.q] = d.children; const before = p.validity.valueMissing; q.checked = true; [before, p.validity.valueMissing, b.checked]"), "true,false,true");
        assert_eq!(h.eval("q.required = true; f.append(q); [a.checked, b.checked, q.checked, p.validity.valueMissing]"), "false,false,true,true");
        // A click that comes to nothing leaves all as it was, and what it does is told as from the browser.
        assert_eq!(h.eval("const told = []; f.oninput = f.onchange = (e) => told.push(e.type, e.isTrusted); a.onclick = (e) => e.preventDefault(); a.click(); const held = [a.checked, q.checked]; b.click(); [held, b.checked, told]"), "false,true,true,input,true,change,true");
        assert_eq!(h.eval("c.click(); const off = c.checked; c.disabled = false; c.indeterminate = true; c.onclick = (e) => { c.seen = c.indeterminate; e.preventDefault(); }; c.click(); [off, c.seen, c.indeterminate, c.checked]"), "false,false,true,false");
        // Of what is switched off a script can still learn what is wrong with it.
        assert_eq!(h.eval("const n = document.createElement('input'); n.type = 'number'; n.max = 3; n.value = 9; n.disabled = true; [n.validity.rangeOverflow, n.validity.valid, n.willValidate, n.checkValidity()]"), "true,false,false,true");
    }

    #[test]
    fn steps_and_lists_for_scripts() {
        let mut h = page("<input type=time id=t step=1 value=10:00><input type=range id=r step=.1 value=.1><input type=checkbox id=c list=l><input id=x list=l><datalist id=l></datalist>");
        assert_eq!(h.eval("t.stepDown(60); r.stepUp(2); [t.value, r.value, c.list, x.list === l]"), "09:59:00,0.3,,true");
        // A field beyond its limits is not stepped further from them, and a copy of one holds the same.
        assert_eq!(h.eval("t.min = '11:00'; t.stepDown(); c.checked = c.indeterminate = true; x.value = 'kept'; [t.value, c.cloneNode().checked, c.cloneNode().indeterminate, x.cloneNode().value]"), "09:59:00,true,true,kept");
        h.eval("t.min = ''; 1");
        assert_eq!(h.eval("const was = x.maxLength; x.maxLength = 5; try { x.minLength = -2 } catch (e) { [was, x.maxLength, x.minLength, e.name].join() }"), "-1,5,-1,IndexSizeError");
        assert_eq!(h.eval("x.style.colorScheme = 'dark light'; getComputedStyle(x).colorScheme"), "dark light");
        assert_eq!(h.eval("t.valueAsDate = new Date(Date.UTC(1970, 0, 1, 5, 6, 7)); t.value + t.valueAsNumber"), "05:06:0718367000");
    }

    #[test]
    fn they_are_drawn_light_and_dark() {
        for scheme in ["light", "dark"] {
            let html = format!("<style>:root {{ color-scheme: {scheme} }}</style><input type=date id=d value=2024-02-10><input type=datetime-local id=l><input type=month id=m><input type=week id=w value=2024-W10><input type=color id=c><input id=t list=x required><datalist id=x><option>one</datalist>");
            let mut h = page(&html);
            for id in ["d", "l", "m", "w", "c", "t"] {
                let n = h.id(id);
                h.page.layout(&mut h.net, &mut h.fonts, 800.0, 600.0);
                h.page.open_picker(&mut h.net, &mut h.fonts, n);
                let r = h.page.picker_rect().unwrap();
                let mut c = Canvas::new(800, 600);
                h.page.paint(&mut c, &mut h.fonts, 0.0, 0.0);
                let at = c.px[(r.3 as usize - 3) * 800 + r.0 as usize + 3];
                assert_eq!(at & 0xFF > 128, scheme == "light", "{id} {scheme} {at:x}");
                h.page.close_picker(&mut h.net, &mut h.fonts);
            }
            let n = h.id("t");
            h.page.open_bubble(&mut h.fonts, n, "Please fill in this field.");
            let (mut with, mut without) = (Canvas::new(800, 600), Canvas::new(800, 600));
            h.page.paint(&mut with, &mut h.fonts, 0.0, 0.0);
            h.page.input.bubble = None;
            h.page.paint(&mut without, &mut h.fonts, 0.0, 0.0);
            assert!(with.px != without.px);
        }
    }
}
