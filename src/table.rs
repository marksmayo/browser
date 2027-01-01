//! Tables: putting cells on a grid, resolving shared borders, and sizing columns and rows.

use super::*;
use crate::css::BorderStyle;

/// What a table box keeps besides its rows.
#[derive(Clone, Default)]
pub struct Table {
    /// The room captions take above and below the box that has the border.
    pub above: f32,
    pub below: f32,
    pub edges: Option<Edges>,
}

/// A piece of the borders that cells share.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Edge {
    pub w: f32,
    pub style: BorderStyle,
    pub color: Color,
}
const NO_EDGE: Edge = Edge { w: 0.0, style: BorderStyle::None, color: Color::TRANSPARENT };

#[derive(Clone, Default)]
pub struct Edges {
    cols: usize,
    rows: usize,
    /// For each row, the lines before, between and after its cells.
    upright: Vec<Edge>,
    /// For each line, what is above each column.
    level: Vec<Edge>,
    /// Where the lines are, from the table's content box.
    xs: Vec<f32>,
    ys: Vec<f32>,
}

impl Edges {
    /// Every stretch of border as a rectangle from the table's content box, the widest last.
    pub fn pieces(&self) -> Vec<((f32, f32, f32, f32), Edge, bool)> {
        let mut out = Vec::new();
        if self.xs.len() <= self.cols || self.ys.len() <= self.rows {
            return out;
        }
        let up = |r: usize, c: usize| self.upright[r * (self.cols + 1) + c];
        let level = |r: usize, c: usize| self.level[r * self.cols + c];
        for c in 0..=self.cols {
            let mut r = 0;
            while r < self.rows {
                let e = up(r, c);
                let from = r;
                while r < self.rows && up(r, c) == e {
                    r += 1;
                }
                if e.w > 0.0 {
                    let x = self.xs[c] - e.w / 2.0;
                    out.push(((x, self.ys[from], x + e.w, self.ys[r]), e, true));
                }
            }
        }
        for r in 0..=self.rows {
            let mut c = 0;
            while c < self.cols {
                let e = level(r, c);
                let from = c;
                while c < self.cols && level(r, c) == e {
                    c += 1;
                }
                if e.w > 0.0 {
                    // Corners are filled up to the outer side of the lines that meet there.
                    let reach = |c: usize| {
                        let a = if r > 0 { up(r - 1, c).w } else { 0.0 };
                        let b = if r < self.rows { up(r, c).w } else { 0.0 };
                        a.max(b) / 2.0
                    };
                    let y = self.ys[r] - e.w / 2.0;
                    out.push(((self.xs[from] - reach(from), y, self.xs[c] + reach(c), y + e.w), e, false));
                }
            }
        }
        out.sort_by(|a, b| a.1.w.total_cmp(&b.1.w));
        out
    }
}

/// A cell: which one it is, and the first column and row it covers and how many.
#[derive(Clone, Copy)]
struct Slot {
    group: usize,
    row: usize,
    cell: usize,
    at: [usize; 2],
    span: [usize; 2],
}

struct Slots {
    cells: Vec<Slot>,
    cols: usize,
    /// Where each row is: its group among the table's children, and its place in there.
    rows: Vec<(usize, usize)>,
}

fn is_group(b: &LBox) -> bool {
    matches!(b.style.display, Display::TableRowGroup | Display::TableHeaderGroup | Display::TableFooterGroup)
}
fn is_columns(b: &LBox) -> bool {
    matches!(b.style.display, Display::TableColumn | Display::TableColumnGroup)
}

/// The columns that `<col>` elements describe: first column, how many, and the element's box as
/// its place among the table's children and in its group.
fn described(b: &LBox) -> Vec<(usize, usize, usize, Option<usize>)> {
    let mut out = Vec::new();
    let mut at = 0;
    for (i, c) in b.children.iter().enumerate().filter(|(_, c)| is_columns(c)) {
        if c.style.display == Display::TableColumnGroup && !c.children.is_empty() {
            let from = at;
            let mut own = Vec::new();
            for (k, col) in c.children.iter().enumerate() {
                own.push((at, col.colspan, i, Some(k)));
                at += col.colspan;
            }
            out.push((from, at - from, i, None));
            out.append(&mut own);
        } else {
            out.push((at, c.colspan, i, None));
            at += c.colspan;
        }
    }
    out
}

fn slots(b: &LBox) -> Slots {
    let mut cells: Vec<Slot> = Vec::new();
    let mut rows = Vec::new();
    for (g, group) in b.children.iter().enumerate().filter(|(_, c)| is_group(c)) {
        // How many more rows each column is covered for; cells do not reach out of their group.
        let mut busy: Vec<usize> = Vec::new();
        for (r, row) in group.children.iter().enumerate() {
            let mut col = 0;
            for (i, cell) in row.children.iter().enumerate() {
                while busy.get(col).is_some_and(|n| *n > 0) {
                    col += 1;
                }
                let left = group.children.len() - r;
                let down = if cell.rowspan == 0 { left } else { cell.rowspan.min(left) };
                let across = cell.colspan;
                if busy.len() < col + across {
                    busy.resize(col + across, 0);
                }
                busy[col..col + across].fill(down);
                cells.push(Slot { group: g, row: r, cell: i, at: [col, rows.len()], span: [across, down] });
                col += across;
            }
            busy.iter_mut().for_each(|n| *n = n.saturating_sub(1));
            rows.push((g, r));
        }
    }
    let told = described(b).last().map_or(0, |d| d.0 + d.1);
    let mut cols = cells.iter().map(|c| c.at[0] + c.span[0]).max().unwrap_or(0);
    if told == 0 && !b.style.table_fixed {
        // Columns in which no cell starts are part of the one before.
        let mut starts: Vec<usize> = cells.iter().map(|c| c.at[0]).collect();
        starts.sort_unstable();
        starts.dedup();
        let rank = |c: usize| starts.partition_point(|s| *s < c);
        for c in &mut cells {
            let (a, z) = (rank(c.at[0]), rank(c.at[0] + c.span[0]));
            (c.at[0], c.span[0]) = (a, z - a);
        }
        cols = starts.len();
    }
    Slots { cells, cols: cols.max(told), rows }
}

fn blank(c: &LBox) -> bool {
    matches!(&c.kind, Kind::Text(t) if t.trim().is_empty())
}

impl Builder<'_> {
    /// Sort a table's children: captions, columns, and groups of rows of cells.
    pub(super) fn build_table(&self, b: &mut LBox) {
        let kids = std::mem::take(&mut b.children);
        let (mut caps, mut cols, mut head, mut body, mut foot) = (vec![], vec![], vec![], vec![], vec![]);
        let mut loose: Vec<LBox> = Vec::new();
        let flush = |loose: &mut Vec<LBox>, body: &mut Vec<LBox>, st: &Rc<Style>| {
            if !loose.is_empty() {
                let mut group = self.anon(st, Display::TableRowGroup);
                group.children = std::mem::take(loose);
                body.push(group);
            }
        };
        for c in kids {
            if blank(&c) {
                continue;
            }
            match c.style.display {
                Display::TableCaption => caps.push(c),
                Display::TableColumn | Display::TableColumnGroup => cols.push(c),
                Display::TableRowGroup | Display::TableHeaderGroup | Display::TableFooterGroup => {
                    flush(&mut loose, &mut body, &b.style);
                    match c.style.display {
                        Display::TableHeaderGroup if head.is_empty() => head.push(c),
                        Display::TableFooterGroup if foot.is_empty() => foot.push(c),
                        _ => body.push(c),
                    }
                }
                _ => loose.push(c),
            }
        }
        flush(&mut loose, &mut body, &b.style);
        for c in &mut cols {
            c.children.retain(|k| k.style.display == Display::TableColumn);
        }
        let mut groups = head;
        groups.append(&mut body);
        groups.append(&mut foot);
        for g in &mut groups {
            let mut stray: Vec<LBox> = Vec::new();
            let mut rows: Vec<LBox> = Vec::new();
            let wrap = |stray: &mut Vec<LBox>, rows: &mut Vec<LBox>, st: &Rc<Style>| {
                if !stray.is_empty() {
                    let mut row = self.anon(st, Display::TableRow);
                    row.children = std::mem::take(stray);
                    rows.push(row);
                }
            };
            for r in std::mem::take(&mut g.children).into_iter().filter(|r| !blank(r)) {
                if r.style.display == Display::TableRow {
                    wrap(&mut stray, &mut rows, &g.style);
                    rows.push(r);
                } else {
                    stray.push(r);
                }
            }
            wrap(&mut stray, &mut rows, &g.style);
            for row in &mut rows {
                self.build_row(row);
            }
            g.children = rows;
        }
        b.children = caps;
        b.children.append(&mut cols);
        b.children.append(&mut groups);
        b.table = Some(Box::default());
        if b.style.border_collapse {
            self.share_borders(b);
        }
    }

    fn build_row(&self, row: &mut LBox) {
        let mut run: Vec<LBox> = Vec::new();
        let mut cells: Vec<LBox> = Vec::new();
        let close = |run: &mut Vec<LBox>, cells: &mut Vec<LBox>, st: &Rc<Style>| {
            if run.iter().any(|x| !blank(x)) {
                let mut cell = self.anon(st, Display::TableCell);
                cell.children = std::mem::take(run);
                self.fixup(&mut cell);
                cells.push(cell);
            }
            run.clear();
        };
        for c in std::mem::take(&mut row.children) {
            if c.style.display == Display::TableCell {
                close(&mut run, &mut cells, &row.style);
                cells.push(c);
            } else {
                run.push(c);
            }
        }
        close(&mut run, &mut cells, &row.style);
        for c in &mut cells {
            if c.style.empty_hide && !c.style.border_collapse && c.children.is_empty() {
                c.style = self.with_style(&c.style, |s| s.visibility = Visibility::Hidden);
            }
        }
        row.children = cells;
    }

    /// `border-collapse: collapse`: the strongest border wins each line between cells, and cells
    /// and table keep half of it as an invisible border of their own.
    fn share_borders(&self, b: &mut LBox) {
        let s = slots(b);
        let (nc, nr) = (s.cols, s.rows.len());
        let mut owner: Vec<Option<usize>> = vec![None; nc * nr];
        for (k, c) in s.cells.iter().enumerate() {
            for r in c.at[1]..c.at[1] + c.span[1] {
                owner[r * nc + c.at[0]..r * nc + c.at[0] + c.span[0]].fill(Some(k));
            }
        }
        let cell = |k: usize| &*b.children[s.cells[k].group].children[s.cells[k].row].children[s.cells[k].cell].style;
        let row = |r: usize| &*b.children[s.rows[r].0].children[s.rows[r].1].style;
        let group = |r: usize| &*b.children[s.rows[r].0].style;
        let told = described(b);
        // The column elements over a column, inner ones first, with whether it is their first and last.
        let b_ref: &LBox = b;
        let col = |c: usize| {
            told.iter().rev().filter(move |d| d.0 <= c && c < d.0 + d.1).map(move |d| {
                let e = &b_ref.children[d.2];
                (&*d.3.map_or(e, |k| &e.children[k]).style, d.0 == c, d.0 + d.1 == c + 1)
            })
        };
        const TOP: usize = 0;
        const RIGHT: usize = 1;
        const BOTTOM: usize = 2;
        const LEFT: usize = 3;
        // The winner among borders given in order of precedence.
        let mut upright = Vec::with_capacity(nr * (nc + 1));
        for r in 0..nr {
            for c in 0..=nc {
                let mut e = Contest::new();
                let (a, z) = (if c > 0 { owner[r * nc + c - 1] } else { None }, if c < nc { owner[r * nc + c] } else { None });
                if a.is_some() && a == z {
                    upright.push(NO_EDGE);
                    continue;
                }
                a.into_iter().for_each(|k| e.enter(cell(k), RIGHT));
                z.into_iter().for_each(|k| e.enter(cell(k), LEFT));
                for (edge, side) in [(c == 0, LEFT), (c == nc, RIGHT)] {
                    if edge {
                        e.enter(row(r), side);
                        e.enter(group(r), side);
                    }
                }
                if c > 0 {
                    col(c - 1).filter(|x| x.2).for_each(|x| e.enter(x.0, RIGHT));
                }
                if c < nc {
                    col(c).filter(|x| x.1).for_each(|x| e.enter(x.0, LEFT));
                }
                for (edge, side) in [(c == 0, LEFT), (c == nc, RIGHT)] {
                    if edge {
                        e.enter(&b.style, side);
                    }
                }
                upright.push(e.won());
            }
        }
        let mut level = Vec::with_capacity((nr + 1) * nc);
        for r in 0..=nr {
            for c in 0..nc {
                let mut e = Contest::new();
                let (a, z) = (if r > 0 { owner[(r - 1) * nc + c] } else { None }, if r < nr { owner[r * nc + c] } else { None });
                if a.is_some() && a == z {
                    level.push(NO_EDGE);
                    continue;
                }
                a.into_iter().for_each(|k| e.enter(cell(k), BOTTOM));
                z.into_iter().for_each(|k| e.enter(cell(k), TOP));
                if r > 0 {
                    e.enter(row(r - 1), BOTTOM);
                }
                if r < nr {
                    e.enter(row(r), TOP);
                }
                if r > 0 && (r == nr || s.rows[r].0 != s.rows[r - 1].0) {
                    e.enter(group(r - 1), BOTTOM);
                }
                if r < nr && (r == 0 || s.rows[r].0 != s.rows[r - 1].0) {
                    e.enter(group(r), TOP);
                }
                for (edge, side) in [(r == 0, TOP), (r == nr, BOTTOM)] {
                    if edge {
                        col(c).for_each(|x| e.enter(x.0, side));
                        e.enter(&b.style, side);
                    }
                }
                level.push(e.won());
            }
        }
        let edges = Edges { cols: nc, rows: nr, upright, level, xs: vec![], ys: vec![] };
        let up = |rows: std::ops::Range<usize>, c: usize| rows.map(|r| edges.upright[r * (nc + 1) + c].w).fold(0.0, f32::max) / 2.0;
        let flat = |cols: std::ops::Range<usize>, r: usize| cols.map(|c| edges.level[r * nc + c].w).fold(0.0, f32::max) / 2.0;
        // Most cells have one of a few styles with one of a few borders.
        let mut made: HashMap<(*const Style, [u32; 4]), Rc<Style>> = HashMap::default();
        let mut old = Vec::new();
        for c in &s.cells {
            let (cols, rows) = (c.at[0]..c.at[0] + c.span[0], c.at[1]..c.at[1] + c.span[1]);
            let w = [flat(cols.clone(), rows.start), up(rows.clone(), cols.end), flat(cols.clone(), rows.end), up(rows, cols.start)];
            let slot = &mut b.children[c.group].children[c.row].children[c.cell].style;
            let new = made.entry((Rc::as_ptr(slot), w.map(f32::to_bits))).or_insert_with(|| self.with_style(slot, |s| half(s, w))).clone();
            // Keep the old one alive: its address is a key.
            old.push(std::mem::replace(slot, new));
        }
        let w = if nc * nr == 0 { [0.0; 4] } else { [flat(0..nc, 0), up(0..nr, nc), flat(0..nc, nr), up(0..nr, 0)] };
        if nc * nr > 0 {
            b.style = self.with_style(&b.style, |s| {
                half(s, w);
                s.padding = [Size::Px(0.0); 4];
            });
        }
        if let Some(t) = &mut b.table {
            t.edges = Some(edges);
        }
    }
}

fn half(s: &mut Style, w: [f32; 4]) {
    s.border_width = w;
    s.border_style = w.map(|w| if w > 0.0 { BorderStyle::Solid } else { BorderStyle::None });
    s.border_color = [Some(Color::TRANSPARENT); 4];
}

struct Contest {
    best: Edge,
    hidden: bool,
}

impl Contest {
    fn new() -> Contest {
        Contest { best: NO_EDGE, hidden: false }
    }
    fn enter(&mut self, s: &Style, side: usize) {
        use BorderStyle::*;
        let rank = |s: BorderStyle| [None, Inset, Groove, Outset, Ridge, Dotted, Dashed, Solid, Double].iter().position(|x| *x == s);
        let style = s.border_style[side];
        self.hidden |= style == Hidden;
        let w = s.bw(side);
        if w > self.best.w || (w == self.best.w && w > 0.0 && rank(style) > rank(self.best.style)) {
            self.best = Edge { w, style, color: s.bc(side) };
        }
    }
    fn won(self) -> Edge {
        if self.hidden { NO_EDGE } else { self.best }
    }
}

/// What a column asks for.
#[derive(Clone, Copy, Default)]
struct Column {
    min: f32,
    max: f32,
    /// A width in pixels or in percent was given.
    fixed: bool,
    share: f32,
}

fn first_line(b: &LBox) -> Option<f32> {
    if let Some(l) = b.lines.first() {
        return Some(l.baseline);
    }
    b.children.iter().filter(|c| !c.out_of_flow()).find_map(first_line)
}

/// Has it a child whose height is a share of its own?
fn shares_height(b: &LBox) -> bool {
    b.children.iter().any(|c| matches!(c.style.height, Size::Pct(_) | Size::Calc(..)))
}

/// Move what is inside a cell down.
fn lower(cell: &mut LBox, dy: f32) {
    for k in &mut cell.children {
        shift(k, 0.0, dy);
    }
    if let Some(b) = &mut cell.baseline {
        *b += dy;
    }
    for l in &mut cell.lines {
        l.y += dy;
        l.baseline += dy;
        for f in &mut l.frags {
            f.y += dy;
            if let FragKind::Atomic(a) = &mut f.kind {
                shift(a, 0.0, dy);
            }
        }
    }
}

/// Add to some of a list, in proportion to weights, or equally if there are none.
fn share_out(extra: f32, to: &[usize], weight: impl Fn(usize) -> f32, mut add: impl FnMut(usize, f32)) {
    let sum: f32 = to.iter().map(|&k| weight(k)).sum();
    for &k in to {
        add(k, extra * if sum > 0.0 { weight(k) / sum } else { 1.0 / to.len() as f32 });
    }
}

impl Lay<'_> {
    fn table_spacing(b: &LBox) -> (f32, f32) {
        if b.style.border_collapse { (0.0, 0.0) } else { b.style.border_spacing }
    }

    fn table_columns(&mut self, b: &LBox, s: &Slots) -> Vec<Column> {
        let gap = Self::table_spacing(b).0;
        let mut cols = vec![Column::default(); s.cols];
        for (at, n, i, k) in described(b) {
            let e = &b.children[i];
            let width = k.map_or(e, |k| &e.children[k]).style.width;
            for c in &mut cols[at..at + n] {
                match width {
                    Size::Px(w) => (c.max, c.fixed) = (w, true),
                    Size::Pct(p) => c.share = p,
                    _ => {}
                }
            }
        }
        let fixed = b.style.table_fixed && !b.style.width.is_auto();
        let mut wide = Vec::new();
        for c in &s.cells {
            if fixed && c.at[1] > 0 {
                break;
            }
            let cell = &b.children[c.group].children[c.row].children[c.cell];
            let st = cell.style.clone();
            let extra = self.px_hextra(&st, 0.0);
            let given = match st.width {
                Size::Px(w) => Some(if st.border_box { w.max(extra) } else { w + extra }),
                _ => None,
            };
            let (mut min, mut max) = if fixed { (0.0, 0.0) } else { self.intrinsic_content(cell) };
            (min, max) = (min + extra, max + extra);
            if let Size::Px(m) = st.min_width {
                let m = if st.border_box { m } else { m + extra };
                (min, max) = (min.max(m), max.max(m));
            }
            if let Size::Px(m) = st.max_width {
                let m = if st.border_box { m } else { m + extra };
                (min, max) = (min.min(m), max.min(m));
            }
            if let Some(w) = given {
                max = w.max(min);
            }
            let share = if let Size::Pct(p) = st.width { p } else { 0.0 };
            if c.span[0] == 1 {
                let col = &mut cols[c.at[0]];
                if fixed {
                    if !col.fixed && col.share == 0.0 {
                        (col.max, col.fixed, col.share) = (max, given.is_some(), share);
                    }
                    continue;
                }
                col.min = col.min.max(min);
                if given.is_some() && !col.fixed {
                    (col.max, col.fixed) = (max.max(col.min), true);
                } else if given.is_some() || !col.fixed {
                    col.max = col.max.max(max);
                }
                col.share = col.share.max(share);
            } else {
                wide.push((c.at[0], c.span[0], min, max, share, given.is_some()));
            }
        }
        for c in &mut cols {
            c.max = c.max.max(c.min);
        }
        wide.sort_by_key(|w| w.1);
        for (at, n, min, max, share, given) in wide {
            let gaps = gap * (n as f32 - 1.0);
            let over: Vec<usize> = (at..at + n).collect();
            let free: Vec<usize> = over.iter().copied().filter(|&k| !cols[k].fixed && cols[k].share == 0.0).collect();
            let rest = share - over.iter().map(|&k| cols[k].share).sum::<f32>();
            if rest > 0.0 && over.iter().any(|&k| cols[k].share == 0.0) {
                let open: Vec<usize> = over.iter().copied().filter(|&k| cols[k].share == 0.0).collect();
                let was: Vec<f32> = cols.iter().map(|c| c.max).collect();
                share_out(rest, &open, |k| was[k], |k, v| cols[k].share = v);
            }
            let to = if free.is_empty() { &over } else { &free };
            let was: Vec<f32> = cols.iter().map(|c| c.max).collect();
            let more = min - gaps - over.iter().map(|&k| cols[k].min).sum::<f32>();
            if more > 0.0 {
                // First up to what the columns want anyway.
                let room: f32 = over.iter().map(|&k| cols[k].max - cols[k].min).sum();
                let part = if room > 0.0 { (more / room).min(1.0) } else { 0.0 };
                for &k in &over {
                    cols[k].min += (cols[k].max - cols[k].min) * part;
                }
                if more > room {
                    share_out(more - room, to, |k| was[k], |k, v| cols[k].min += v);
                }
            }
            let more = max - gaps - over.iter().map(|&k| cols[k].max).sum::<f32>();
            if more > 0.0 {
                share_out(more, to, |k| was[k], |k, v| cols[k].max += v);
            }
            if given && fixed {
                over.iter().for_each(|&k| cols[k].fixed = true);
            }
            for &k in &over {
                cols[k].max = cols[k].max.max(cols[k].min);
            }
        }
        // Shares never come to more than everything.
        let mut left = 100.0;
        for c in &mut cols {
            c.share = c.share.min(left);
            left -= c.share;
        }
        cols
    }

    pub(super) fn table_intrinsic(&mut self, b: &LBox) -> (f32, f32) {
        let s = slots(b);
        let cols = self.table_columns(b, &s);
        let gaps = if s.cols > 0 { Self::table_spacing(b).0 * (s.cols as f32 + 1.0) } else { 0.0 };
        let mut min = cols.iter().map(|c| c.min).sum::<f32>() + gaps;
        let mut max = cols.iter().map(|c| c.max).sum::<f32>();
        // Wide enough for each share to hold its column.
        let shares: f32 = cols.iter().map(|c| c.share).sum();
        if shares > 0.0 {
            let rest: f32 = cols.iter().filter(|c| c.share == 0.0).map(|c| c.max).sum();
            max = cols.iter().filter(|c| c.share > 0.0).map(|c| c.max * 100.0 / c.share).fold(max, f32::max);
            // Shares of all there is would ask for ever more room, which a grid or a flex box takes at its word.
            if rest > 0.0 && !(b.item && shares >= 100.0) {
                max = max.max(rest * 100.0 / (100.0 - shares).max(0.01));
            }
            max = max.min(1e6);
        }
        max += gaps;
        let edges = self.px_hextra(&b.style, 0.0);
        for c in b.children.iter().filter(|c| c.style.display == Display::TableCaption) {
            min = min.max(self.intrinsic_outer(c).0 - edges);
        }
        if let Size::Px(w) = b.style.width {
            let w = if b.style.border_box { w - edges } else { w };
            if b.style.table_fixed {
                (min, max) = (min.max(w), 0.0);
            } else {
                (min, max) = (min.max(w), min.max(w));
            }
        } else if b.style.table_fixed && matches!(b.style.width, Size::Pct(_)) {
            // A share of whatever there is: its content does not say how much it would like, so it takes all it can get.
            max = 1e6;
        }
        (min, max.max(min))
    }

    fn table_widths(cols: &[Column], room: f32, fixed: bool) -> Vec<f32> {
        let n = cols.len();
        let share = |c: &Column| (c.share * room / 100.0).max(c.min);
        let all: Vec<usize> = (0..n).collect();
        if fixed {
            let mut w: Vec<f32> = cols.iter().map(|c| if c.share > 0.0 { share(c) } else if c.fixed { c.max } else { 0.0 }).collect();
            let extra = room - w.iter().sum::<f32>();
            let open: Vec<usize> = all.iter().copied().filter(|&k| !cols[k].fixed && cols[k].share == 0.0).collect();
            if extra > 0.0 {
                let was = w.clone();
                let to = if open.is_empty() { &all } else { &open };
                share_out(extra, to, |k| if open.is_empty() { was[k] } else { 1.0 }, |k, v| w[k] += v);
            }
            return w;
        }
        // From tight to roomy: all at their least, shares met, given widths met, all as they like.
        let steps: [Vec<f32>; 4] = [0, 1, 2, 3].map(|step| {
            cols.iter()
                .map(|c| match step {
                    1.. if c.share > 0.0 => share(c),
                    2.. if c.fixed => c.max,
                    3 => c.max,
                    _ => c.min,
                })
                .collect()
        });
        let sum = |v: &[f32]| v.iter().sum::<f32>();
        for pair in steps.windows(2) {
            let (a, z) = (sum(&pair[0]), sum(&pair[1]));
            if room < z {
                let t = if z > a { ((room - a) / (z - a)).max(0.0) } else { 0.0 };
                return pair[0].iter().zip(&pair[1]).map(|(a, z)| a + (z - a) * t).collect();
            }
        }
        let mut w = steps[3].clone();
        let extra = room - sum(&w);
        let open = |f: &dyn Fn(&Column) -> bool| all.iter().copied().filter(|&k| f(&cols[k])).collect::<Vec<_>>();
        let free = open(&|c| !c.fixed && c.share == 0.0);
        let given = open(&|c| c.fixed && c.share == 0.0 && c.max > 0.0);
        let shares = open(&|c| c.share > 0.0);
        if !free.is_empty() {
            share_out(extra, &free, |k| cols[k].max, |k, v| w[k] += v);
        } else if !given.is_empty() {
            share_out(extra, &given, |k| cols[k].max, |k, v| w[k] += v);
        } else if !shares.is_empty() {
            share_out(extra, &shares, |k| cols[k].share, |k, v| w[k] += v);
        } else {
            share_out(extra, &all, |_| 1.0, |k, v| w[k] += v);
        }
        w
    }

    /// Lay out a table whose content box has its place and width. Returns the height of that box,
    /// at least `spec_h`, with the room captions take added.
    pub(super) fn layout_table(&mut self, b: &mut LBox, spec_h: Option<f32>) -> f32 {
        let s = slots(b);
        let (gx, gy) = Self::table_spacing(b);
        let cols = self.table_columns(b, &s);
        let (n, nr) = (s.cols, s.rows.len());
        let fixed = b.style.table_fixed && !b.style.width.is_auto();
        let gaps = if n > 0 { gx * (n as f32 + 1.0) } else { 0.0 };
        let widths = Self::table_widths(&cols, (b.w - gaps).max(0.0), fixed);
        let mut children = std::mem::take(&mut b.children);
        // Captions go outside the borders.
        let (left, across) = (b.x - b.p[3] - b.b[3], b.w + b.hextra());
        let mut room = [0.0f32; 2];
        for below in [false, true] {
            for c in children.iter_mut().filter(|c| c.style.display == Display::TableCaption && c.style.caption_below == below) {
                self.layout_block(c, left, across, None, c.style.margin[0].or0(across), &mut Floats::new(), None);
                let tall = c.outer_h();
                shift(c, 0.0, room[below as usize]);
                room[below as usize] += tall;
            }
        }
        let top = b.y - b.p[0] - b.b[0];
        b.y += room[0];
        let (x0, y0) = (b.x + gx, b.y + gy);
        let start = |k: usize| x0 + widths[..k].iter().sum::<f32>() + gx * k as f32;
        let xs: Vec<f32> = (0..=n).map(start).collect();
        let span_w = |c: &Slot| xs[c.at[0] + c.span[0]] - xs[c.at[0]] - if c.span[0] > 0 { gx } else { 0.0 };

        // Rows as tall as they ask to be or their cells need.
        #[derive(Clone, Copy, Default)]
        struct Row {
            h: f32,
            given: bool,
            share: f32,
            gone: bool,
            /// The deepest baseline, and the most there is below one.
            above: f32,
            below: f32,
        }
        let mut rows: Vec<Row> = s
            .rows
            .iter()
            .map(|&(g, r)| {
                let st = &children[g].children[r].style;
                let gone = st.visibility == Visibility::Collapse || children[g].style.visibility == Visibility::Collapse;
                match st.height {
                    Size::Px(h) => Row { h, given: true, gone, ..Row::default() },
                    Size::Pct(p) => Row { share: p, gone, ..Row::default() },
                    _ => Row { gone, ..Row::default() },
                }
            })
            .collect();
        let mut fresh: Vec<Option<LBox>> = Vec::with_capacity(s.cells.len());
        let mut lines: Vec<Option<f32>> = Vec::with_capacity(s.cells.len());
        let mut needs: Vec<f32> = Vec::with_capacity(s.cells.len());
        for c in &s.cells {
            let cell = &mut children[c.group].children[c.row].children[c.cell];
            let st = cell.style.clone();
            let inner = (span_w(c) - self.px_hextra(&st, b.w)).max(0.0);
            fresh.push(shares_height(cell).then(|| cell.clone()));
            self.layout_block(cell, 0.0, b.w, None, 0.0, &mut Floats::new(), Some(inner));
            // Cells have no margins.
            shift(cell, -cell.m[3], 0.0);
            cell.m = [0.0; 4];
            let mut h = cell.outer_h();
            let row = &mut rows[c.at[1]];
            match st.height {
                Size::Px(v) => {
                    h = h.max(if st.border_box { v } else { v + h - cell.h });
                    row.given |= c.span[1] == 1;
                }
                Size::Pct(p) if c.span[1] == 1 => row.share = row.share.max(p),
                _ => {}
            }
            let plain = !matches!(st.vertical_align, VAlignC::Top | VAlignC::Middle | VAlignC::Bottom);
            let line = plain.then(|| first_line(cell).unwrap_or(cell.y + cell.h));
            if let Some(l) = line {
                row.above = row.above.max(l);
                if c.span[1] == 1 {
                    row.below = row.below.max(h - l);
                }
            }
            if c.span[1] == 1 {
                row.h = row.h.max(h).max(row.above + row.below);
            }
            lines.push(line);
            needs.push(h);
        }
        // Cells over several rows push those apart.
        let mut tall: Vec<usize> = (0..s.cells.len()).filter(|&k| s.cells[k].span[1] > 1).collect();
        tall.sort_by_key(|&k| s.cells[k].span[1]);
        for k in tall {
            let c = &s.cells[k];
            let over: Vec<usize> = (c.at[1]..c.at[1] + c.span[1]).collect();
            let more = needs[k] - gy * (over.len() as f32 - 1.0) - over.iter().map(|&r| rows[r].h).sum::<f32>();
            if more > 0.0 {
                let free: Vec<usize> = over.iter().copied().filter(|&r| !rows[r].given && rows[r].h > 0.0).collect();
                let was = rows.clone();
                if free.is_empty() {
                    // Rows without anything of their own leave it to the last.
                    rows[*over.last().unwrap()].h += more;
                } else {
                    share_out(more, &free, |r| was[r].h, |r, v| rows[r].h += v);
                }
            }
        }
        rows.iter_mut().filter(|r| r.gone).for_each(|r| r.h = 0.0);
        let shown = rows.iter().filter(|r| !r.gone).count() as f32;
        let gaps = if nr > 0 { gy * (shown + 1.0) } else { 0.0 };
        let wanted = spec_h.map(|h| if b.forced_h.is_some() { h - room[0] - room[1] } else { h });
        if let Some(h) = wanted {
            // What is left of a given height goes to rows with a share of it, then to those with
            // no height of their own, of the table's bodies if it has any.
            for r in rows.iter_mut().filter(|r| r.share > 0.0 && !r.gone) {
                r.h = r.h.max((h - gaps) * r.share / 100.0);
            }
            let extra = h - gaps - rows.iter().map(|r| r.h).sum::<f32>();
            if extra > 0.0 {
                let pick = |f: &dyn Fn(usize) -> bool| (0..nr).filter(|&r| !rows[r].gone && f(r)).collect::<Vec<_>>();
                let body = |r: usize| children[s.rows[r].0].style.display == Display::TableRowGroup;
                let to = [pick(&|r| body(r) && !rows[r].given && rows[r].share == 0.0), pick(&|r| body(r) && rows[r].share == 0.0), pick(&body), pick(&|_| true)];
                if let Some(to) = to.into_iter().find(|t| !t.is_empty()) {
                    let was = rows.clone();
                    share_out(extra, &to, |r| was[r].h, |r, v| rows[r].h += v);
                }
            }
        }
        let mut ys = Vec::with_capacity(nr + 1);
        let mut y = y0;
        for r in &rows {
            ys.push(y);
            y += r.h + if r.gone { 0.0 } else { gy };
        }
        ys.push(y);
        let bottom = if nr > 0 { y } else { b.y };

        for (k, c) in s.cells.iter().enumerate() {
            let cell = &mut children[c.group].children[c.row].children[c.cell];
            let area = (ys[c.at[1] + c.span[1]] - ys[c.at[1]] - gy).max(0.0);
            let extra = area - cell.outer_h();
            let known = wanted.is_some() || !cell.style.height.is_auto() || rows[c.at[1]].given;
            if let Some(mut again) = fresh[k].take().filter(|_| known) {
                let w = cell.w;
                again.forced_h = Some((area - (cell.outer_h() - cell.h)).max(0.0));
                self.layout_block(&mut again, 0.0, b.w, None, 0.0, &mut Floats::new(), Some(w));
                let left = again.m[3];
                shift(&mut again, -left, 0.0);
                again.m = [0.0; 4];
                again.forced_h = None;
                *cell = again;
            } else if extra > 0.0 {
                cell.h += extra;
            }
            // What is in the cell is placed in the room it leaves, as vertical-align says.
            let top = cell.y + cell.b[0] + cell.p[0];
            let bottom = cell.children.iter().filter(|k| !k.style.is_abs()).map(|k| k.y + k.h + k.b[0] + k.b[2] + k.p[0] + k.p[2] + k.m[2]).chain(cell.lines.iter().map(|l| l.y + l.h)).fold(top, f32::max);
            let spare = cell.h - (bottom - top);
            if spare > 0.5 {
                match (cell.style.vertical_align, lines[k]) {
                    (VAlignC::Middle, _) => lower(cell, spare / 2.0),
                    (VAlignC::Bottom, _) => lower(cell, spare),
                    (_, Some(line)) => lower(cell, (rows[c.at[1]].above - line).clamp(0.0, spare)),
                    _ => {}
                }
            }
            shift(cell, xs[c.at[0]], ys[c.at[1]]);
        }
        // Boxes for rows, groups and columns, which have backgrounds and can be asked about.
        let place = |e: &mut LBox, r: (f32, f32, f32, f32)| {
            (e.x, e.y, e.w, e.h) = (r.0, r.1, (r.2 - r.0).max(0.0), (r.3 - r.1).max(0.0));
            (e.m, e.p, e.b) = ([0.0; 4], [0.0; 4], [0.0; 4]);
        };
        let right = xs[n] - if n > 0 { gx } else { 0.0 };
        for (r, &(g, k)) in s.rows.iter().enumerate() {
            place(&mut children[g].children[k], (x0, ys[r], right, ys[r] + rows[r].h));
        }
        for g in children.iter_mut().filter(|c| is_group(c)) {
            let r = match (g.children.first(), g.children.last()) {
                (Some(a), Some(z)) => (x0, a.y, right, z.y + z.h),
                _ => (x0, bottom, right, bottom),
            };
            place(g, r);
        }
        b.children = children;
        for (at, n, i, k) in described(b) {
            let r = (xs[at], y0, xs[at + n] - gx, bottom - gy);
            let e = &mut b.children[i];
            place(if let Some(k) = k { &mut e.children[k] } else { e }, r);
        }
        let h = (bottom - b.y).max(wanted.unwrap_or(0.0));
        let (px, py) = (b.x, b.y);
        if let Some(t) = &mut b.table {
            (t.above, t.below) = (room[0], room[1]);
            if let Some(e) = &mut t.edges {
                e.xs = xs.iter().map(|x| x - px).collect();
                e.ys = ys.iter().map(|y| y - py).collect();
            }
        }
        b.baseline = s.cells.iter().position(|c| c.at[1] == 0).map(|_| ys[0] + rows[0].above).filter(|_| rows[0].above > 0.0).or_else(|| {
            let c = s.cells.first()?;
            first_line(&b.children[c.group].children[c.row].children[c.cell])
        });
        // The box covers the captions too; the border goes around what is between them.
        let foot = b.y + h + b.p[2] + b.b[2];
        for c in b.children.iter_mut().filter(|c| c.style.display == Display::TableCaption) {
            let to = if c.style.caption_below { foot } else { top };
            shift(c, 0.0, to);
        }
        b.y -= room[0];
        room[0] + h + room[1]
    }
}
