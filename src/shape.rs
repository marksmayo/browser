//! What a font does to a run of its glyphs: other shapes for some, one for several, and closer or
//! wider places for pairs (the OpenType tables GSUB and GPOS, and Apple's `morx`).
//!
//! Marks (`mark`, `mkmk`) are placed for emoji only, those of scripts that stack them are not (`curs`
//! neither), and glyphs stay in the order they are written.

use ttf_parser::gpos::{Anchor, PairAdjustment, PositioningSubtable, SingleAdjustment, ValueRecord};
use ttf_parser::gsub::{SingleSubstitution, SubstitutionSubtable};
use ttf_parser::morx::SubtableKind;
use ttf_parser::opentype_layout::{ChainedContextLookup, ContextLookup, LayoutTable, Lookup, SequenceLookupRecord};
use ttf_parser::{gdef::GlyphClass, Face, GlyphId, LazyArray16, Tag};

/// A glyph on its way through the tables.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item {
    pub gid: u16,
    /// Which of the characters given it (the first of those that did) came from.
    pub from: u16,
    /// How far it is moved, and how much further the next one is; in units of the font.
    pub dx: i32,
    pub dy: i32,
    pub more: i32,
}

/// The lookups that are at work, in the order of the font, each with the number its feature was given.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub sub: Vec<(u16, u32)>,
    pub pos: Vec<(u16, u32)>,
    /// Pairs of the old `kern` table, for a font whose GPOS has none.
    pub kern: bool,
    /// Apple's table, in a font without GSUB.
    pub morx: bool,
    /// Do marks stand where the glyphs before them have a place for them? That is asked for emoji only.
    pub marks: bool,
}

/// A run that has grown this long is left as it is: no font does that to a word.
const LONGEST: usize = 512;
/// How deep rules may refer to other rules.
const DEPTH: usize = 6;

/// The lookups that the features asked for come to. `wanted` has each feature with its number, 0 for off;
/// where one is named twice, the last counts.
pub fn plan(face: &Face, scripts: &[&[u8; 4]], wanted: &[([u8; 4], u32)], kerning: bool) -> Plan {
    let tables = face.tables();
    let of = |table: &LayoutTable, out: &mut Vec<(u16, u32)>, sub: bool| -> bool {
        let system = scripts.iter().find_map(|s| table.scripts.find(Tag::from_bytes(s))).or_else(|| [b"DFLT", b"latn"].iter().find_map(|s| table.scripts.find(Tag::from_bytes(s))));
        let Some(system) = system.and_then(|s| s.default_language.or_else(|| s.languages.get(0))) else { return false };
        let mut kerned = false;
        for i in system.required_feature.into_iter().chain(system.feature_indices) {
            let Some(f) = table.features.get(i) else { continue };
            let tag = f.tag.to_bytes();
            kerned |= &tag == b"kern";
            let value = match wanted.iter().rev().find(|w| w.0 == tag) {
                Some(w) => w.1,
                None if system.required_feature == Some(i) => 1,
                // Marks may have other shapes in some places, which goes with having them at all.
                None => (&tag == b"kern" && kerning || sub && matches!(&tag, b"mark" | b"mkmk")) as u32,
            };
            if value > 0 {
                out.extend(f.lookup_indices.into_iter().map(|l| (l, value)));
            }
        }
        out.sort_unstable();
        out.dedup_by_key(|l| l.0);
        kerned
    };
    let mut plan = Plan::default();
    match &tables.gsub {
        Some(t) => _ = of(t, &mut plan.sub, true),
        None => plan.morx = tables.morx.is_some(),
    }
    let kerned = tables.gpos.as_ref().is_some_and(|t| of(t, &mut plan.pos, false));
    let kerning = wanted.iter().rev().find(|w| &w.0 == b"kern").map_or(kerning, |w| w.1 > 0);
    plan.kern = kerning && !kerned && tables.kern.is_some();
    plan.marks = wanted.iter().any(|w| &w.0 == b"mark" && w.1 > 0);
    plan
}

/// Has a font each of these features, for one of these scripts?
pub fn has(face: &Face, scripts: &[&[u8; 4]], tags: &[&[u8; 4]]) -> bool {
    let Some(t) = &face.tables().gsub else { return false };
    let system = scripts.iter().find_map(|s| t.scripts.find(Tag::from_bytes(s))).or_else(|| [b"DFLT", b"latn"].iter().find_map(|s| t.scripts.find(Tag::from_bytes(s))));
    let Some(system) = system.and_then(|s| s.default_language.or_else(|| s.languages.get(0))) else { return false };
    tags.iter().all(|tag| system.feature_indices.into_iter().filter_map(|i| t.features.get(i)).any(|f| &&f.tag.to_bytes() == tag))
}

impl Plan {
    /// Can this glyph stand closer to the next than its advance says?
    pub fn kerns(&self, face: &Face, gid: u16) -> bool {
        let gpos = face.tables().gpos;
        self.kern || gpos.is_some_and(|t| self.pos.iter().filter_map(|l| t.lookups.get(l.0)).any(|l| l.subtables.into_iter::<PositioningSubtable>().any(|s| matches!(s, PositioningSubtable::Pair(_)) && s.coverage().contains(GlyphId(gid)))))
    }

    /// How much further from one glyph another stands than its advance says, with nothing else around them.
    pub fn pair(&self, face: &Face, a: u16, b: u16) -> i32 {
        let (g, h, t) = (GlyphId(a), GlyphId(b), face.tables());
        if self.kern {
            return old_kern(face, g, h);
        }
        let Some(t) = &t.gpos else { return 0 };
        self.pos.iter().filter_map(|l| t.lookups.get(l.0)).filter_map(|l| {
            l.subtables.into_iter::<PositioningSubtable>().find_map(|s| match s {
                PositioningSubtable::Pair(s) => pair(&s, g, h).map(|v| v.0.x_advance as i32),
                _ => None,
            })
        }).sum()
    }

    /// Can a run change because this glyph is in it, other than by how far it stands from the next?
    pub fn starts(&self, face: &Face, gid: u16) -> bool {
        let (g, tables) = (GlyphId(gid), face.tables());
        let covered = |s: &SubstitutionSubtable| match s {
            // A single substitution that gives the glyph itself changes nothing.
            SubstitutionSubtable::Single(s) => single(s, g).is_some_and(|n| n != g),
            s => s.coverage().contains(g),
        };
        let sub = tables.gsub.as_ref().is_some_and(|t| self.sub.iter().filter_map(|l| t.lookups.get(l.0)).any(|l| l.subtables.into_iter::<SubstitutionSubtable>().any(|s| covered(&s))));
        let pos = tables.gpos.as_ref().is_some_and(|t| {
            self.pos.iter().filter_map(|l| t.lookups.get(l.0)).any(|l| {
                l.subtables.into_iter::<PositioningSubtable>().any(|s| matches!(s, PositioningSubtable::Single(_)) && s.coverage().contains(g))
            })
        });
        sub || pos || self.morx
    }

    /// Put a run through the tables.
    pub fn run(&self, face: &Face, items: &mut Vec<Item>) {
        let tables = face.tables();
        // Enough for any word, and an end to a font that is made to have none.
        let mut work = Work { face, budget: 2_000 + items.len() as u32 * 20_000, held: Vec::new() };
        if self.morx {
            apple(face, items);
        }
        if let Some(t) = &tables.gsub {
            for &(l, value) in &self.sub {
                let mut at = 0;
                while at < items.len() && items.len() < LONGEST {
                    at = work.substitute(t, l, value, items, at, 0).unwrap_or(at + 1).max(at + 1);
                }
            }
        }
        if let Some(t) = &tables.gpos {
            for &(l, _) in &self.pos {
                let mut at = 0;
                while at < items.len() {
                    at = work.place(t, l, items, at, 0).unwrap_or(at + 1).max(at + 1);
                }
            }
        }
        if self.marks {
            // Marks take no room, and go where what they are held by has gone.
            let advance = |i: &Item| face.glyph_hor_advance(GlyphId(i.gid)).unwrap_or(0) as i32;
            for i in items.iter_mut().filter(|i| work.mark(i.gid)) {
                i.more = -advance(i);
            }
            work.held.sort_unstable();
            for &(at, by) in &work.held {
                let back: i32 = items[by..at].iter().map(|i| advance(i) + i.more).sum();
                let (dx, dy) = (items[by].dx, items[by].dy);
                items[at].dx += dx - back;
                items[at].dy += dy;
            }
        }
        if self.kern {
            for i in 1..items.len() {
                items[i - 1].more += old_kern(face, GlyphId(items[i - 1].gid), GlyphId(items[i].gid));
            }
        }
    }
}

fn single(s: &SingleSubstitution, g: GlyphId) -> Option<GlyphId> {
    match s {
        SingleSubstitution::Format1 { coverage, delta } => coverage.get(g).map(|_| GlyphId((g.0 as i32 + *delta as i32) as u16)),
        SingleSubstitution::Format2 { coverage, substitutes } => substitutes.get(coverage.get(g)?),
    }
}

/// What the `kern` table says of a pair.
fn old_kern(face: &Face, a: GlyphId, b: GlyphId) -> i32 {
    let subtables = face.tables().kern.iter().flat_map(|k| k.subtables).filter(|s| s.horizontal && !s.variable && !s.has_cross_stream && !s.has_state_machine);
    subtables.filter_map(|s| s.glyphs_kerning(a, b)).map(i32::from).sum()
}

fn pair<'a>(s: &PairAdjustment<'a>, a: GlyphId, b: GlyphId) -> Option<(ValueRecord<'a>, ValueRecord<'a>)> {
    match s {
        PairAdjustment::Format1 { coverage, sets } => sets.get(coverage.get(a)?)?.get(b),
        PairAdjustment::Format2 { coverage, classes, matrix } => coverage.get(a).and_then(|_| matrix.get((classes.0.get(a), classes.1.get(b)))),
    }
}

struct Work<'a, 'b> {
    face: &'b Face<'a>,
    budget: u32,
    /// Marks, each with the place of the glyph that holds it.
    held: Vec<(usize, usize)>,
}

impl Work<'_, '_> {
    /// Has a lookup nothing to do with this glyph (its flags)?
    fn passed(&self, l: &Lookup, gid: u16) -> bool {
        let (f, g) = (l.flags, GlyphId(gid));
        if f.0 & 0xFF1E == 0 {
            return false;
        }
        let Some(gdef) = self.face.tables().gdef else { return false };
        match gdef.glyph_class(g) {
            Some(GlyphClass::Base) => f.ignore_base_glyphs(),
            Some(GlyphClass::Ligature) => f.ignore_ligatures(),
            Some(GlyphClass::Mark) => {
                f.ignore_marks()
                    || (f.use_mark_filtering_set() && !gdef.is_mark_glyph(g, l.mark_filtering_set))
                    || (f.mark_attachment_type() != 0 && gdef.glyph_mark_attachment_class(g) != f.mark_attachment_type() as u16)
            }
            _ => false,
        }
    }

    fn mark(&self, gid: u16) -> bool {
        self.face.tables().gdef.is_some_and(|d| d.glyph_class(GlyphId(gid)) == Some(GlyphClass::Mark))
    }

    /// Put a mark where the glyph that holds it has its place for it.
    fn hold(&mut self, items: &mut [Item], at: usize, by: usize, to: Anchor, of: Anchor) {
        (items[at].dx, items[at].dy) = (to.x as i32 - of.x as i32, to.y as i32 - of.y as i32);
        self.held.retain(|h| h.0 != at);
        self.held.push((at, by));
    }

    /// The next place from `at` on, or the one before it, that a lookup looks at.
    fn next(&self, l: &Lookup, items: &[Item], at: usize) -> Option<usize> {
        (at + 1..items.len()).find(|&i| !self.passed(l, items[i].gid))
    }
    fn last(&self, l: &Lookup, items: &[Item], at: usize) -> Option<usize> {
        (0..at).rev().find(|&i| !self.passed(l, items[i].gid))
    }

    /// The places of a pattern of `n` glyphs that begins at `at`; `fits` is asked about each but the first.
    fn pattern(&self, l: &Lookup, items: &[Item], at: usize, n: u16, fits: impl Fn(u16, GlyphId) -> bool) -> Option<Vec<usize>> {
        let mut places = vec![at];
        for k in 0..n {
            let next = self.next(l, items, *places.last()?)?;
            if !fits(k, GlyphId(items[next].gid)) {
                return None;
            }
            places.push(next);
        }
        Some(places)
    }

    /// Is a pattern found before (nearest first) or after a place?
    fn beside(&self, l: &Lookup, items: &[Item], mut at: usize, ahead: bool, n: u16, fits: impl Fn(u16, GlyphId) -> bool) -> bool {
        (0..n).all(|k| match if ahead { self.next(l, items, at) } else { self.last(l, items, at) } {
            Some(i) => {
                at = i;
                fits(k, GlyphId(items[i].gid))
            }
            None => false,
        })
    }

    fn context<'c>(&self, l: &Lookup, s: &ContextLookup<'c>, items: &[Item], at: usize) -> Option<(Vec<usize>, LazyArray16<'c, SequenceLookupRecord>)> {
        let g = GlyphId(items[at].gid);
        match s {
            ContextLookup::Format1 { coverage, sets } => {
                sets.get(coverage.get(g)?)?.into_iter().find_map(|r| Some((self.pattern(l, items, at, r.input.len(), |k, g| r.input.get(k) == Some(g.0))?, r.lookups)))
            }
            ContextLookup::Format2 { coverage, classes, sets } => {
                coverage.get(g)?;
                sets.get(classes.get(g))?.into_iter().find_map(|r| Some((self.pattern(l, items, at, r.input.len(), |k, g| r.input.get(k) == Some(classes.get(g)))?, r.lookups)))
            }
            ContextLookup::Format3 { coverage, coverages, lookups } => {
                coverage.get(g)?;
                Some((self.pattern(l, items, at, coverages.len(), |k, g| coverages.get(k).is_some_and(|c| c.contains(g)))?, *lookups))
            }
        }
    }

    fn chain<'c>(&self, l: &Lookup, s: &ChainedContextLookup<'c>, items: &[Item], at: usize) -> Option<(Vec<usize>, LazyArray16<'c, SequenceLookupRecord>)> {
        let g = GlyphId(items[at].gid);
        match s {
            ChainedContextLookup::Format1 { coverage, sets } => sets.get(coverage.get(g)?)?.into_iter().find_map(|r| {
                let places = self.pattern(l, items, at, r.input.len(), |k, g| r.input.get(k) == Some(g.0))?;
                let found = self.beside(l, items, at, false, r.backtrack.len(), |k, g| r.backtrack.get(k) == Some(g.0))
                    && self.beside(l, items, *places.last()?, true, r.lookahead.len(), |k, g| r.lookahead.get(k) == Some(g.0));
                found.then_some((places, r.lookups))
            }),
            ChainedContextLookup::Format2 { coverage, backtrack_classes, input_classes, lookahead_classes, sets } => {
                coverage.get(g)?;
                sets.get(input_classes.get(g))?.into_iter().find_map(|r| {
                    let places = self.pattern(l, items, at, r.input.len(), |k, g| r.input.get(k) == Some(input_classes.get(g)))?;
                    let found = self.beside(l, items, at, false, r.backtrack.len(), |k, g| r.backtrack.get(k) == Some(backtrack_classes.get(g)))
                        && self.beside(l, items, *places.last()?, true, r.lookahead.len(), |k, g| r.lookahead.get(k) == Some(lookahead_classes.get(g)));
                    found.then_some((places, r.lookups))
                })
            }
            ChainedContextLookup::Format3 { coverage, backtrack_coverages, input_coverages, lookahead_coverages, lookups } => {
                coverage.get(g)?;
                let places = self.pattern(l, items, at, input_coverages.len(), |k, g| input_coverages.get(k).is_some_and(|c| c.contains(g)))?;
                let found = self.beside(l, items, at, false, backtrack_coverages.len(), |k, g| backtrack_coverages.get(k).is_some_and(|c| c.contains(g)))
                    && self.beside(l, items, *places.last()?, true, lookahead_coverages.len(), |k, g| lookahead_coverages.get(k).is_some_and(|c| c.contains(g)));
                found.then_some((places, *lookups))
            }
        }
    }

    fn spend(&mut self) -> Option<()> {
        self.budget = self.budget.checked_sub(1)?;
        Some(())
    }

    /// Apply a lookup of GSUB at a place. Answers the place after what it changed, or nothing if it did not.
    fn substitute(&mut self, t: &LayoutTable, index: u16, value: u32, items: &mut Vec<Item>, at: usize, depth: usize) -> Option<usize> {
        let l = t.lookups.get(index)?;
        if depth > DEPTH || self.passed(&l, items[at].gid) {
            return None;
        }
        let g = GlyphId(items[at].gid);
        for s in l.subtables.into_iter::<SubstitutionSubtable>() {
            self.spend()?;
            match s {
                SubstitutionSubtable::Single(s) => {
                    if let Some(n) = single(&s, g) {
                        items[at].gid = n.0;
                        return Some(at + 1);
                    }
                }
                SubstitutionSubtable::Alternate(s) => {
                    let pick = u16::try_from(value - 1).ok();
                    if let Some(n) = s.coverage.get(g).and_then(|c| s.alternate_sets.get(c)?.alternates.get(pick?)) {
                        items[at].gid = n.0;
                        return Some(at + 1);
                    }
                }
                SubstitutionSubtable::Multiple(s) => {
                    if let Some(q) = s.coverage.get(g).and_then(|c| s.sequences.get(c)) {
                        if items.len() + q.substitutes.len() as usize > LONGEST {
                            return None;
                        }
                        let was = items[at];
                        items.splice(at..=at, q.substitutes.into_iter().map(|n| Item { gid: n.0, ..was }));
                        return Some(at + q.substitutes.len() as usize);
                    }
                }
                SubstitutionSubtable::Ligature(s) => {
                    let Some(set) = s.coverage.get(g).and_then(|c| s.ligature_sets.get(c)) else { continue };
                    for lig in set {
                        self.spend()?;
                        let Some(places) = self.pattern(&l, items, at, lig.components.len(), |k, g| lig.components.get(k) == Some(g)) else { continue };
                        items[at].gid = lig.glyph.0;
                        for &p in places[1..].iter().rev() {
                            items.remove(p);
                        }
                        return Some(at + 1);
                    }
                }
                SubstitutionSubtable::Context(ref c) => {
                    if let Some((places, then)) = self.context(&l, c, items, at) {
                        return self.nested(t, value, items, places, then, depth);
                    }
                }
                SubstitutionSubtable::ChainContext(ref c) => {
                    if let Some((places, then)) = self.chain(&l, c, items, at) {
                        return self.nested(t, value, items, places, then, depth);
                    }
                }
                SubstitutionSubtable::ReverseChainSingle(_) => {}
            }
        }
        None
    }

    /// Carry out what a rule that was met says to do at some of its places.
    fn nested(&mut self, t: &LayoutTable, value: u32, items: &mut Vec<Item>, mut places: Vec<usize>, then: LazyArray16<SequenceLookupRecord>, depth: usize) -> Option<usize> {
        let mut end = places.last()? + 1;
        for r in then {
            let Some(&at) = places.get(r.sequence_index as usize).filter(|&&p| p < items.len()) else { continue };
            let before = items.len();
            if self.substitute(t, r.lookup_list_index, value, items, at, depth + 1).is_none() {
                continue;
            }
            // The places after it move by as many glyphs as came or went.
            let by = items.len() as isize - before as isize;
            if by < 0 {
                let gone = by.unsigned_abs().min(places.len() - r.sequence_index as usize - 1);
                places.drain(r.sequence_index as usize + 1..r.sequence_index as usize + 1 + gone);
            }
            for p in places.iter_mut().filter(|p| **p > at) {
                *p = p.saturating_add_signed(by).max(at + 1);
            }
            end = end.saturating_add_signed(by).max(at);
        }
        Some(end.min(items.len()))
    }

    fn place(&mut self, t: &LayoutTable, index: u16, items: &mut [Item], at: usize, depth: usize) -> Option<usize> {
        let l = t.lookups.get(index)?;
        if depth > DEPTH || self.passed(&l, items[at].gid) {
            return None;
        }
        let g = GlyphId(items[at].gid);
        let add = |i: &mut Item, v: &ValueRecord| {
            i.dx += v.x_placement as i32;
            i.dy += v.y_placement as i32;
            i.more += v.x_advance as i32;
        };
        for s in l.subtables.into_iter::<PositioningSubtable>() {
            self.spend()?;
            match s {
                PositioningSubtable::Single(s) => {
                    let v = match s {
                        SingleAdjustment::Format1 { coverage, value } => coverage.get(g).map(|_| value),
                        SingleAdjustment::Format2 { coverage, values } => coverage.get(g).and_then(|c| values.get(c)),
                    };
                    if let Some(v) = v {
                        add(&mut items[at], &v);
                        return Some(at + 1);
                    }
                }
                PositioningSubtable::Pair(s) => {
                    let Some(next) = self.next(&l, items, at) else { continue };
                    let h = GlyphId(items[next].gid);
                    if let Some((a, b)) = pair(&s, g, h) {
                        add(&mut items[at], &a);
                        add(&mut items[next], &b);
                        return Some(next);
                    }
                }
                PositioningSubtable::MarkToBase(s) => {
                    let Some((class, of)) = s.mark_coverage.get(g).and_then(|c| s.marks.get(c)) else { continue };
                    let Some(by) = (0..at).rev().find(|&i| !self.mark(items[i].gid)) else { continue };
                    let Some(to) = s.base_coverage.get(GlyphId(items[by].gid)).and_then(|b| s.anchors.get(b, class)) else { continue };
                    self.hold(items, at, by, to, of);
                    return Some(at + 1);
                }
                PositioningSubtable::MarkToMark(s) => {
                    let Some((class, of)) = s.mark1_coverage.get(g).and_then(|c| s.marks.get(c)) else { continue };
                    let Some(by) = self.last(&l, items, at) else { continue };
                    let Some(to) = s.mark2_coverage.get(GlyphId(items[by].gid)).and_then(|b| s.mark2_matrix.get(b, class)) else { continue };
                    self.hold(items, at, by, to, of);
                    return Some(at + 1);
                }
                PositioningSubtable::Context(ref c) => {
                    if let Some((places, then)) = self.context(&l, c, items, at) {
                        return self.placed(t, items, &places, then, depth);
                    }
                }
                PositioningSubtable::ChainContext(ref c) => {
                    if let Some((places, then)) = self.chain(&l, c, items, at) {
                        return self.placed(t, items, &places, then, depth);
                    }
                }
                _ => {}
            }
        }
        None
    }

    fn placed(&mut self, t: &LayoutTable, items: &mut [Item], places: &[usize], then: LazyArray16<SequenceLookupRecord>, depth: usize) -> Option<usize> {
        for r in then {
            if let Some(&at) = places.get(r.sequence_index as usize) {
                self.place(t, r.lookup_list_index, items, at, depth + 1);
            }
        }
        places.last().map(|p| p + 1)
    }
}

/// The ligatures of Apple's fonts, and their plain substitutions: what the emoji font of a Mac needs.
fn apple(face: &Face, items: &mut Vec<Item>) {
    const GONE: u16 = 0xFFFF;
    let Some(morx) = &face.tables().morx else { return };
    let mut budget = 50_000usize;
    for chain in morx.chains {
        for sub in chain.subtables {
            if chain.default_flags & sub.feature_flags == 0 || (sub.coverage.is_vertical() && !sub.coverage.is_all_directions()) || sub.coverage.is_backwards() {
                continue;
            }
            match sub.kind {
                SubtableKind::NonContextual(lookup) => {
                    for i in items.iter_mut() {
                        if let Some(n) = lookup.value(GlyphId(i.gid)) {
                            i.gid = n;
                        }
                    }
                }
                SubtableKind::Ligature(l) => {
                    // The first of the classes and states: the end of the text, and where one starts.
                    let (mut state, mut at) = (0u16, 0);
                    let mut held: Vec<usize> = Vec::new();
                    while budget > 0 {
                        budget -= 1;
                        let class = if at < items.len() { l.state.class(GlyphId(items[at].gid)).unwrap_or(1) } else { 0 };
                        let Some(e) = l.state.entry(state, class) else { break };
                        if e.flags & 0x8000 != 0 && at < items.len() && held.last() != Some(&at) {
                            held.push(at);
                        }
                        // The parts that are held add up to the number of a ligature, from the last back.
                        if e.flags & 0x2000 != 0 {
                            let (mut action, mut sum) = (e.extra as u32, 0u32);
                            let mut taken = Vec::new();
                            while let (Some(&p), Some(a)) = (held.last(), l.ligature_actions.get(action)) {
                                held.pop();
                                action += 1;
                                let offset = ((a & 0x3FFF_FFFF) << 2) as i32 >> 2;
                                let Some(c) = u32::try_from(items[p].gid as i32 + offset).ok().and_then(|i| l.components.get(i)) else { break };
                                sum += c as u32;
                                taken.push(p);
                                // This one is to be stored, or is the last.
                                if a & 0xC000_0000 != 0 {
                                    if let Some(g) = l.ligatures.get(sum) {
                                        taken.iter().for_each(|&t| items[t].gid = GONE);
                                        items[p].gid = g.0;
                                        held.push(p);
                                    }
                                    taken.clear();
                                }
                                if a & 0x8000_0000 != 0 {
                                    break;
                                }
                            }
                        }
                        if at >= items.len() {
                            break;
                        }
                        state = e.new_state;
                        // Without this flag the same glyph is looked at again.
                        at += (e.flags & 0x4000 == 0) as usize;
                    }
                    items.retain(|i| i.gid != GONE);
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fontkit::{coverage, font, layout, ligature, pair, single, w};

    fn made(tables: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
        font(&['a', 'b', 'c', 'd'], 6, |_| 600, tables)
    }

    /// The glyphs a run comes to, with what each stands further.
    fn run(data: &[u8], wanted: &[([u8; 4], u32)], glyphs: &[u16]) -> Vec<(u16, i32)> {
        let f = Face::parse(data, 0).unwrap();
        let mut items: Vec<Item> = glyphs.iter().zip(0..).map(|(&gid, from)| Item { gid, from, dx: 0, dy: 0, more: 0 }).collect();
        plan(&f, &[b"latn"], wanted, true).run(&f, &mut items);
        items.iter().map(|i| (i.gid, i.more)).collect()
    }

    fn just(glyphs: &[u16]) -> Vec<(u16, i32)> {
        glyphs.iter().map(|g| (*g, 0)).collect()
    }

    #[test]
    fn features_change_glyphs_when_they_are_asked_for() {
        let data = made(&[(b"GSUB", layout(&[(b"smcp", 1, single(1, 5)), (b"liga", 4, ligature(&[1, 2, 3], 6)), (b"salt", 3, w().h(&[1, 14, 1, 8]).h(&[2, 7, 8]).b(&coverage(&[4])).0)]))]);
        assert_eq!(run(&data, &[], &[1, 2, 3]), just(&[1, 2, 3]));
        assert_eq!(run(&data, &[(*b"smcp", 1)], &[1, 2, 1]), just(&[5, 2, 5]));
        assert_eq!(run(&data, &[(*b"liga", 1)], &[2, 1, 2, 3, 1, 2]), just(&[2, 6, 1, 2]));
        assert_eq!(run(&data, &[(*b"liga", 1), (*b"liga", 0)], &[1, 2, 3]), just(&[1, 2, 3]), "the last word counts");
        // Of several shapes the number says which.
        assert_eq!(run(&data, &[(*b"salt", 1)], &[4]), just(&[7]));
        assert_eq!(run(&data, &[(*b"salt", 2)], &[4]), just(&[8]));
        assert_eq!(run(&data, &[(*b"salt", 3)], &[4]), just(&[4]));
        let f = Face::parse(&data, 0).unwrap();
        let p = plan(&f, &[b"latn"], &[(*b"liga", 1)], true);
        assert!(p.starts(&f, 1) && !p.starts(&f, 2), "only what a ligature begins with");
        assert!(has(&f, &[b"latn"], &[b"smcp"]) && !has(&f, &[b"latn"], &[b"smcp", b"c2sc"]));
    }

    #[test]
    fn a_rule_may_depend_on_what_is_around() {
        // Glyph 2 becomes 5 after a 1 and before a 3: the second lookup is only there to be referred to.
        let chain = w().h(&[3, 1, 20, 1, 26, 1, 32, 1, 0, 1]).b(&coverage(&[1])).b(&coverage(&[2])).b(&coverage(&[3])).0;
        let data = made(&[(b"GSUB", layout(&[(b"calt", 6, chain), (b"zzzz", 1, single(2, 5))]))]);
        let on = [(*b"calt", 1)];
        assert_eq!(run(&data, &on, &[1, 2, 3]), just(&[1, 5, 3]));
        assert_eq!(run(&data, &on, &[1, 2, 4]), just(&[1, 2, 4]));
        assert_eq!(run(&data, &on, &[2, 3]), just(&[2, 3]));
    }

    #[test]
    fn marks_stand_where_they_are_held() {
        // Glyph 2 has a point at 100, 0 which goes to the one glyph 1 has at 300, 500.
        let at = |x: i32, y: i32| w().h(&[1, x, y]).0;
        let held = w().h(&[1, 12, 18, 1, 24, 36]).b(&coverage(&[2])).b(&coverage(&[1])).h(&[1, 0, 6]).b(&at(100, 0)).h(&[1, 4]).b(&at(300, 500)).0;
        let classes = w().h(&[1, 0, 12, 0, 0, 0]).h(&[1, 2, 1, 3]).0;
        let data = made(&[(b"GDEF", classes), (b"GPOS", layout(&[(b"mark", 4, held)]))]);
        let wide = Face::parse(&data, 0).unwrap().glyph_hor_advance(GlyphId(1)).unwrap() as i32;
        let mark = Face::parse(&data, 0).unwrap().glyph_hor_advance(GlyphId(2)).unwrap() as i32;
        let face = Face::parse(&data, 0).unwrap();
        let mut got = vec![1u16, 2].into_iter().enumerate().map(|(i, gid)| Item { gid, from: i as u16, dx: 0, dy: 0, more: 0 }).collect::<Vec<_>>();
        plan(&face, &[b"latn"], &[(*b"mark", 1)], false).run(&face, &mut got);
        assert_eq!((got[1].dx, got[1].dy, got[1].more), (200 - wide, 500, -mark));
        assert_eq!(run(&data, &[], &[1, 2]), just(&[1, 2]));
    }

    #[test]
    fn pairs_stand_closer() {
        let old = w().h(&[0, 1, 0, 20, 1, 1, 6, 0, 0, 1, 3, -70]).0;
        for (table, tag) in [(layout(&[(b"kern", 2, pair(1, 3, -70))]), b"GPOS"), (old, b"kern")] {
            let data = made(&[(tag, table)]);
            assert_eq!(run(&data, &[], &[1, 3, 1, 2]), [(1, -70), (3, 0), (1, 0), (2, 0)]);
            assert_eq!(run(&data, &[(*b"kern", 0)], &[1, 3]), just(&[1, 3]));
            let f = Face::parse(&data, 0).unwrap();
            let p = plan(&f, &[b"latn"], &[], true);
            assert_eq!((p.pair(&f, 1, 3), p.pair(&f, 3, 1), p.kerns(&f, 1)), (-70, 0, true));
            assert!(!p.starts(&f, 1), "words are not worked out one by one for that");
            assert!(plan(&f, &[b"latn"], &[], false) == Plan::default());
        }
    }

    #[test]
    fn the_ligatures_of_apple_are_followed() {
        // Classes 4 and 5 are glyphs 1 and 2. A 1 is held, and with a 2 after it the two become glyph 7.
        let lookup = w().h(&[6, 4, 2, 8, 1, 0, 1, 4, 2, 5, -1, -1]).0;
        let states = w().h(&[0, 0, 0, 0, 1, 0]).h(&[0, 0, 0, 0, 1, 0]).h(&[0, 0, 0, 0, 1, 2]).0;
        let entries = w().h(&[0, 0, 0]).h(&[2, 0x8000u16 as i32, 0]).h(&[0, 0xA000u16 as i32, 0]).0;
        // The glyph's own number and a step lead to its component; the components add up to the ligature.
        let actions = w().l(&[0x3FFF_FFFE, 0x8000_0000 | 0]).0;
        let components = w().h(&[0, 0, 0]).0;
        let ligatures = w().h(&[7]).0;
        let mut at = 28u32;
        let mut head = w().l(&[6]);
        for part in [&lookup, &states, &entries, &actions, &components, &ligatures] {
            head = head.l(&[at]);
            at += part.len() as u32;
        }
        let body = [&head.0, &lookup, &states, &entries, &actions, &components, &ligatures].into_iter().flatten().copied().collect::<Vec<u8>>();
        let n = body.len() as u32 + 12;
        let morx = w().h(&[2, 0]).l(&[1, 1, 16 + n, 0, 1]).l(&[n, 2, 1]).b(&body).0;
        let data = made(&[(b"morx", morx)]);
        assert_eq!(run(&data, &[], &[1, 2, 3]), just(&[7, 3]));
        assert_eq!(run(&data, &[], &[2, 1, 3]), just(&[2, 1, 3]));
        assert_eq!(run(&data, &[], &[1, 1, 2]), just(&[1, 7]));
    }

    #[test]
    fn a_damaged_font_changes_text_or_does_not_but_comes_to_an_end() {
        let chain = w().h(&[3, 0, 1, 16, 0, 1, 0, 0]).b(&coverage(&[1])).0;
        let good = made(&[
            // The first rule refers to itself, over and over.
            (b"GSUB", layout(&[(b"calt", 6, chain), (b"liga", 4, ligature(&[1, 2], 6)), (b"ccmp", 2, w().h(&[1, 14, 1, 8]).h(&[2, 1, 1]).b(&coverage(&[1])).0)])),
            (b"GPOS", layout(&[(b"kern", 2, pair(1, 3, -70))])),
        ]);
        let on = [(*b"calt", 1), (*b"liga", 1), (*b"ccmp", 1)];
        assert!(run(&good, &on, &[1; 300]).len() <= LONGEST);
        for i in 0..good.len() {
            for v in [0x00, 0x01, 0x7F, 0xFF] {
                let mut bad = good.clone();
                bad[i] = v;
                if Face::parse(&bad, 0).is_ok() {
                    run(&bad, &on, &[1, 2, 3, 1, 1, 3]);
                }
            }
            if Face::parse(&good[..i], 0).is_ok() {
                run(&good[..i], &on, &[1, 2, 3]);
            }
        }
    }
}
