//! The rules that speak of an element, as the developer tools show and change them: the
//! element's own style, the rules of the page's sheets and of the browser's own, what is handed
//! down from the elements it is in, and what is said of its `::before` and `::after`.

use super::rules::{self, SDecl, SRule};
use super::{above, label, quietly};
use crate::css::PseudoEl;
use crate::dom::{Dom, NodeId};
use crate::map::HashMap;
use crate::net::Net;
use crate::page::Page;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

/// A declaration as the tools show it.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Decl {
    pub name: String,
    pub value: String,
    pub important: bool,
    /// Another declaration has the last word on what it sets.
    pub over: bool,
    /// Turned off in the tools: it is not in the sheet now, and can be put back.
    pub off: bool,
    /// In a rule of an element further out, of a property that is not handed down.
    pub dim: bool,
}

/// Where a rule's text is.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Owner {
    /// The `style` attribute of an element.
    Inline(NodeId),
    /// The sheet of a `<style>` or `<link>` element.
    Sheet(NodeId),
    /// The sheet the tools made for the rules written in them.
    Own,
}

/// How a rule is found again when it is to be changed.
#[derive(Clone, PartialEq, Eq, Debug, Hash)]
pub struct Key {
    pub owner: Owner,
    pub ctx: Vec<String>,
    pub selector: String,
    /// Which of the rules of its sheet with this selector and these conditions it is.
    pub nth: u32,
}

/// A style rule that speaks of the element, or of one it is in.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Rule {
    pub selector: String,
    /// The sheet it is in.
    pub from: String,
    /// The line of the sheet it begins on, from one; 0 where that is not known.
    pub line: u32,
    /// Which of the page's sources the sheet is.
    pub source: Option<usize>,
    /// The conditions around it.
    pub media: String,
    /// Empty for a rule that speaks of the element itself; else `Inherited from div#a`, or `Pseudo ::before`.
    pub group: String,
    /// It is of the browser's own sheet: shown, not changed.
    pub agent: bool,
    pub key: Option<Key>,
    pub decls: Vec<Decl>,
}

impl Rule {
    /// Where it is written, in a word.
    pub fn place(&self) -> String {
        if self.line > 0 && !self.agent { format!("{}:{}", self.from, self.line) } else { self.from.clone() }
    }
}

/// What the tools change about the styles of the element in hand; rules and declarations are
/// counted as the window was last told of them.
#[derive(Clone, PartialEq, Debug)]
pub enum Change {
    /// Turn a declaration off, or on again.
    Toggle { rule: usize, decl: usize },
    /// Write a declaration anew; with no name or no value it is taken away.
    Set { rule: usize, decl: usize, name: String, value: String },
    /// A new declaration at the end of a rule.
    Add { rule: usize, name: String, value: String },
    /// A new rule with this selector, in the tools' own sheet.
    NewRule(String),
}

pub(super) struct Read {
    text: Rc<str>,
    rules: Vec<SRule>,
}

/// What is remembered of the sheets of the page on this thread.
#[derive(Default)]
pub(super) struct Known {
    /// Linked sheets as fetched, by address.
    linked: HashMap<String, Rc<str>>,
    read: HashMap<u64, Rc<Read>>,
    /// Declarations turned off in the tools: the rule, where among its declarations, and what it said.
    off: Vec<(Key, usize, SDecl)>,
    /// The text of the tools' own sheet.
    pub own: String,
}

struct Sheet {
    name: String,
    owner: Option<Owner>,
    source: Option<usize>,
    agent: bool,
    read: Rc<Read>,
}

fn read(known: &mut Known, text: Rc<str>) -> Rc<Read> {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    let sum = h.finish();
    if let Some(r) = known.read.get(&sum).filter(|r| r.text == text) {
        return r.clone();
    }
    if known.read.len() > 300 {
        known.read.clear();
    }
    let r = Rc::new(Read { rules: rules::scan(&text), text });
    known.read.insert(sum, r.clone());
    r
}

/// The sheets that style the page: the browser's own, those of the document in its order, and those it has adopted.
fn sheets(page: &Page, net: &mut Net, known: &mut Known) -> Vec<Sheet> {
    let dom = &page.dom;
    let base = crate::loads::base(dom, &page.url);
    let places: HashMap<NodeId, usize> = super::sources(page).into_iter().enumerate().map(|(i, s)| (s.2, i)).collect();
    let mut out = vec![Sheet { name: "the browser's own sheet".into(), owner: None, source: None, agent: true, read: read(known, crate::style::UA_CSS.into()) }];
    for n in dom.descendants(Dom::ROOT) {
        let Some(e) = dom.element(n) else { continue };
        let text: Rc<str> = if e.tag == "style" {
            dom.sheet_text(n).into()
        } else if e.tag == "link" && e.attr("rel").is_some_and(|r| r.to_ascii_lowercase().split_ascii_whitespace().any(|t| t == "stylesheet")) {
            let Some(u) = e.attr("href").and_then(|h| base.join(h.trim()).ok()) else { continue };
            match (dom.sheet_override(n), known.linked.get(u.as_str())) {
                (Some(css), _) => css.into(),
                (None, Some(t)) => t.clone(),
                (None, None) => {
                    let text: Rc<str> = quietly(|| net.fetch(&u)).ok().filter(|r| !r.content_type.starts_with("text/html")).map(|r| crate::net::decode_text(&r.bytes, &r.content_type)).unwrap_or_default().into();
                    known.linked.insert(u.to_string(), text.clone());
                    text
                }
            }
        } else {
            continue;
        };
        let name = if e.tag == "style" { "<style>".to_string() } else { e.attr("href").and_then(|h| base.join(h.trim()).ok()).map(|u| u.path().rsplit('/').next().filter(|s| !s.is_empty()).unwrap_or(u.as_str()).to_string()).unwrap_or_default() };
        out.push(Sheet { name, owner: Some(Owner::Sheet(n)), source: places.get(&n).copied(), agent: false, read: read(known, text) });
    }
    for text in dom.shadows.adopted.get(&Dom::ROOT).into_iter().flatten() {
        let text: &str = text;
        let own = !known.own.is_empty() && text == known.own;
        out.push(Sheet { name: if own { "inspector-stylesheet" } else { "constructed sheet" }.into(), owner: own.then_some(Owner::Own), source: None, agent: false, read: read(known, text.into()) });
    }
    out
}

fn shown(d: &SDecl, off: bool) -> Decl {
    Decl { name: d.name.clone(), value: d.value.clone(), important: d.important, off, ..Decl::default() }
}

/// The declarations of a rule as shown: those it has, and among them those turned off in the tools.
fn decls_of(known: &Known, key: Option<&Key>, live: &[SDecl]) -> Vec<Decl> {
    let mut out: Vec<Decl> = live.iter().map(|d| shown(d, false)).collect();
    if let Some(key) = key {
        let mut off: Vec<(usize, &SDecl)> = known.off.iter().filter(|o| o.0 == *key).map(|o| (o.1, &o.2)).collect();
        off.sort_by_key(|o| o.0);
        for (at, d) in off {
            out.insert(at.min(out.len()), shown(d, true));
        }
    }
    out
}

/// What an element says of itself in its `style` attribute.
fn inline(dom: &Dom, n: NodeId, group: &str, known: &Known) -> Option<Rule> {
    let e = dom.element(n)?;
    let text = e.attr("style").unwrap_or("");
    let key = Key { owner: Owner::Inline(n), ctx: Vec::new(), selector: "element.style".into(), nth: 0 };
    let decls = decls_of(known, Some(&key), &rules::declarations(text, 0, text.len()));
    Some(Rule { selector: "element.style".into(), group: group.into(), key: Some(key), decls, ..Rule::default() })
}

fn pseudo_name(p: PseudoEl) -> Option<&'static str> {
    Some(match p {
        PseudoEl::Before => "::before",
        PseudoEl::After => "::after",
        PseudoEl::Marker => "::marker",
        PseudoEl::Placeholder => "::placeholder",
        PseudoEl::FirstLetter => "::first-letter",
        PseudoEl::FirstLine => "::first-line",
        _ => return None,
    })
}

/// The rules of the sheets that speak of an element, the weightiest first, and those that speak of its pseudo-elements.
fn matched(dom: &Dom, n: NodeId, sheets: &[Sheet], known: &Known, group: &str, pseudo: Option<&mut Vec<Rule>>) -> Vec<Rule> {
    let mut found: Vec<((bool, u32, usize), Rule)> = Vec::new();
    let mut beside: Vec<Rule> = Vec::new();
    let mut order = 0;
    for sh in sheets {
        let mut seen: HashMap<(&[String], &str), u32> = HashMap::default();
        // Whether the conditions hold is asked once for the rules that stand together in them.
        let mut held: Option<(&[String], bool)> = None;
        for r in &sh.read.rules {
            order += 1;
            let nth = {
                let c = seen.entry((&r.ctx[..], r.selector.as_str())).or_insert(0);
                *c += 1;
                *c - 1
            };
            let holds = match held {
                Some((ctx, h)) if ctx == &r.ctx[..] => h,
                _ => {
                    let h = r.holds();
                    held = Some((&r.ctx[..], h));
                    h
                }
            };
            let Some(sels) = r.selectors().filter(|_| holds) else { continue };
            let hit = |s: &&crate::css::Selector| !s.compounds.is_empty() && crate::style::matches(dom, n, s, s.compounds.len() - 1);
            let rule = |group: &str| {
                let key = sh.owner.map(|owner| Key { owner, ctx: r.ctx.clone(), selector: r.selector.clone(), nth });
                let decls = decls_of(known, key.as_ref(), &r.decls);
                Rule { selector: r.selector.clone(), from: sh.name.clone(), line: r.line, source: sh.source, media: r.ctx.join(" "), group: group.into(), agent: sh.agent, key, decls }
            };
            if let Some(w) = sels.iter().filter(|s| s.pseudo_el == PseudoEl::None).filter(hit).map(|s| s.specificity).max() {
                found.push(((!sh.agent, w, order), rule(group)));
            }
            if pseudo.is_some() {
                if let Some(name) = sels.iter().filter(|s| s.pseudo_el != PseudoEl::None).filter(hit).find_map(|s| pseudo_name(s.pseudo_el)) {
                    beside.push(rule(&format!("Pseudo {name}")));
                }
            }
        }
    }
    if let Some(p) = pseudo {
        // The later of two is the weightier, near enough; each pseudo-element's rules stand together.
        beside.reverse();
        beside.sort_by(|a, b| a.group.cmp(&b.group));
        p.extend(beside);
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().map(|f| f.1).collect()
}

/// Say of each declaration whether another has the last word on what it sets.
fn mark(rules: &mut [Rule]) {
    let mut groups: Vec<String> = rules.iter().filter(|r| r.group.starts_with("Pseudo")).map(|r| r.group.clone()).collect();
    groups.dedup();
    // The element's own rules and what is handed down to it are settled together; each pseudo-element by itself.
    for group in std::iter::once(String::new()).chain(groups) {
        let mut claimed: Vec<String> = Vec::new();
        for important in [true, false] {
            for r in rules.iter_mut().filter(|r| if group.is_empty() { !r.group.starts_with("Pseudo") } else { r.group == group }) {
                let handed = r.group.starts_with("Inherited");
                // Within a rule the last one counts.
                for d in r.decls.iter_mut().rev() {
                    if d.off {
                        continue;
                    }
                    if handed && !rules::inherited(&d.name) {
                        d.dim = true;
                    } else if d.important == important {
                        d.over = claimed.iter().any(|c| rules::covers(c, &d.name));
                        if !d.over {
                            claimed.push(d.name.clone());
                        }
                    }
                }
            }
        }
    }
}

/// Every rule to show for an element: its own, those of its pseudo-elements, and those handed down to it.
pub(super) fn rules_of(page: &Page, net: &mut Net, n: NodeId, known: &mut Known) -> Vec<Rule> {
    let dom = &page.dom;
    let sheets = sheets(page, net, known);
    let mut out: Vec<Rule> = inline(dom, n, "", known).into_iter().collect();
    let mut beside = Vec::new();
    out.extend(matched(dom, n, &sheets, known, "", Some(&mut beside)));
    out.extend(beside);
    let mut cur = above(dom, n);
    while let Some(a) = cur {
        if dom.element(a).is_some() {
            let group = format!("Inherited from {}", label(dom, a));
            let handed = |r: &Rule| r.decls.iter().any(|d| rules::inherited(&d.name));
            out.extend(inline(dom, a, &group, known).filter(handed));
            out.extend(matched(dom, a, &sheets, known, &group, None).into_iter().filter(handed));
        }
        cur = above(dom, a);
    }
    mark(&mut out);
    out
}

/// For each property of a computed style, the rule whose declaration settled it.
pub(super) fn winners(rules: &[Rule], props: &[(String, String)]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (p, _) in props {
        let won = rules.iter().filter(|r| !r.group.starts_with("Pseudo")).find(|r| r.decls.iter().any(|d| !d.off && !d.over && !d.dim && rules::covers(&d.name, p)));
        if let Some(r) = won {
            let place = r.place();
            out.push((p.clone(), if place.is_empty() { r.selector.clone() } else { format!("{}  {}", r.selector, place) }));
        }
    }
    out
}

/// The text a rule is written in, where its block lies in it, and its declarations.
fn find(page: &Page, net: &mut Net, known: &mut Known, key: &Key) -> Option<(Rc<str>, usize, usize, Vec<SDecl>)> {
    if let Owner::Inline(n) = key.owner {
        let text: Rc<str> = page.dom.element(n)?.attr("style").unwrap_or("").into();
        let decls = rules::declarations(&text, 0, text.len());
        return Some((text.clone(), 0, text.len(), decls));
    }
    let sheet = sheets(page, net, known).into_iter().find(|s| s.owner == Some(key.owner))?;
    let r = sheet.read.rules.iter().filter(|r| r.ctx == key.ctx && r.selector == key.selector).nth(key.nth as usize)?;
    Some((sheet.read.text.clone(), r.open, r.close, r.decls.clone()))
}

/// Work out a change to the rules as the window was told of them: whose text changes, and what it becomes.
pub(super) fn change(page: &Page, net: &mut Net, known: &mut Known, shown: &[Rule], what: &Change) -> Result<(Owner, String), String> {
    let (ri, di) = match what {
        Change::NewRule(selector) => {
            let selector = selector.trim();
            if selector.is_empty() || crate::css::parse_selector_list(super::trim(&crate::css::tokenize(selector))).is_none() {
                return Err(format!("{selector:?} is not a selector"));
            }
            return Ok((Owner::Own, format!("{}{}{selector} {{}}", known.own, if known.own.is_empty() { "" } else { "\n" })));
        }
        Change::Toggle { rule, decl } | Change::Set { rule, decl, .. } => (*rule, Some(*decl)),
        Change::Add { rule, .. } => (*rule, None),
    };
    let rule = shown.get(ri).ok_or("There is no such rule any more")?;
    let key = rule.key.clone().ok_or("The browser's own sheet is not to be changed")?;
    let (text, open, close, live) = find(page, net, known, &key).ok_or("The rule is not where it was")?;
    // A declaration shown is one of those written, unless it is turned off: which, counting only those written.
    let at = |di: usize| rule.decls[..di.min(rule.decls.len())].iter().filter(|d| !d.off).count();
    let written = |name: &str, value: &str| {
        let (value, important) = rules::typed_value(value);
        let name = name.trim().trim_end_matches(':').trim();
        (!name.is_empty() && !value.is_empty() && !name.contains([' ', ';', '{', '}'])).then(|| (name.to_string(), value, important))
    };
    let new = match (what, di.and_then(|di| rule.decls.get(di).map(|d| (di, d)))) {
        (Change::Add { name, value, .. }, _) => {
            let (name, value, important) = written(name, value).ok_or("A declaration is a name and a value")?;
            rules::insert(&text, open, close, &live, live.len(), &rules::written(&name, &value, important))
        }
        (Change::Toggle { .. }, Some((di, d))) if d.off => {
            known.off.iter().position(|o| o.0 == key && o.2.name == d.name && o.2.value == d.value).map(|i| known.off.remove(i));
            rules::insert(&text, open, close, &live, at(di), &rules::written(&d.name, &d.value, d.important))
        }
        (Change::Toggle { .. }, Some((di, d))) => {
            let l = live.get(at(di)).ok_or("The declaration is not where it was")?;
            known.off.push((key.clone(), di, SDecl { name: d.name.clone(), value: d.value.clone(), important: d.important, span: (0, 0) }));
            rules::replace(&text, l.span, "")
        }
        (Change::Set { name, value, .. }, Some((_, d))) if d.off => {
            // What is turned off is changed where it is remembered.
            let i = known.off.iter().position(|o| o.0 == key && o.2.name == d.name && o.2.value == d.value).ok_or("The declaration is not where it was")?;
            match written(name, value) {
                Some((name, value, important)) => known.off[i].2 = SDecl { name, value, important, span: (0, 0) },
                None => drop(known.off.remove(i)),
            }
            text.to_string()
        }
        (Change::Set { name, value, .. }, Some((di, _))) => {
            let l = live.get(at(di)).ok_or("The declaration is not where it was")?;
            let with = written(name, value).map(|(n, v, i)| rules::written(&n, &v, i)).unwrap_or_default();
            // The last declaration of a block has the room to the brace as well: that stays.
            let end = text[l.span.0..l.span.1].trim_end().len() + l.span.0;
            rules::replace(&text, (l.span.0, end), &with)
        }
        _ => return Err("There is no such declaration any more".into()),
    };
    Ok((key.owner, new))
}
