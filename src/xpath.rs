//! XPath 1.0 over the document tree, for `document.evaluate`.

use crate::dom::{Dom, NodeData, NodeId};
use crate::map::HashSet;
use crate::xml::{is_name, HTML_NS, XMLNS_NS, XML_NS};
use std::rc::Rc;

/// A node of the tree, or an attribute of one by its place among them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Spot {
    Node(NodeId),
    Attr(NodeId, usize),
}

#[derive(Clone, Debug)]
pub enum Value {
    Number(f64),
    Text(String),
    Truth(bool),
    /// In document order, each once.
    Set(Vec<Spot>),
}

#[derive(Debug, PartialEq)]
pub enum Fault {
    /// It is not an expression.
    Syntax,
    /// It is one, but asks for nodes of what are none, or for a function there is not.
    Kind,
}

type Res<T> = Result<T, Fault>;

// ───────────────────────────── reading ─────────────────────────────

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Number(f64),
    Text(String),
    /// A prefix and a name, or a star for the name.
    Name(Option<String>, String),
    Var,
    /// Operators and marks, and among them the words that stand where an operator must.
    Op(&'static str),
}

const MARKS: [&str; 19] = ["//", "::", "..", "!=", "<=", ">=", "(", ")", "[", "]", ".", "@", ",", "/", "|", "+", "-", "=", "<"];

fn tokens(s: &str) -> Res<Vec<Tok>> {
    let mut out: Vec<Tok> = Vec::new();
    let mut rest = s;
    'next: loop {
        rest = rest.trim_start_matches([' ', '\t', '\n', '\r']);
        let Some(c) = rest.chars().next() else { return Ok(out) };
        if c == '"' || c == '\'' {
            let end = rest[1..].find(c).ok_or(Fault::Syntax)? + 1;
            out.push(Tok::Text(rest[1..end].to_string()));
            rest = &rest[end + 1..];
            continue;
        }
        if c.is_ascii_digit() || (c == '.' && rest[1..].starts_with(|d: char| d.is_ascii_digit())) {
            let mut dot = false;
            let end = rest.find(|d: char| !(d.is_ascii_digit() || (d == '.' && !std::mem::replace(&mut dot, true)))).unwrap_or(rest.len());
            out.push(Tok::Number(rest[..end].trim_end_matches('.').parse().map_err(|_| Fault::Syntax)?));
            rest = &rest[end..];
            continue;
        }
        // After anything that could end an operand, a star and some words are operators.
        let after = !matches!(out.last(), None | Some(Tok::Op("@" | "::" | "(" | "[" | "," | "and" | "or" | "mod" | "div" | "*" | "/" | "//" | "|" | "+" | "-" | "=" | "!=" | "<" | "<=" | ">" | ">=")));
        if c == '*' {
            out.push(if after { Tok::Op("*") } else { Tok::Name(None, "*".into()) });
            rest = &rest[1..];
            continue;
        }
        if c == '$' {
            let end = name_end(&rest[1..]);
            if end == 0 {
                return Err(Fault::Syntax);
            }
            out.push(Tok::Var);
            rest = &rest[1 + end..];
            continue;
        }
        let end = name_end(rest);
        if end > 0 {
            let first = &rest[..end];
            rest = &rest[end..];
            if after {
                for word in ["and", "or", "mod", "div"] {
                    if first == word {
                        out.push(Tok::Op(word));
                        continue 'next;
                    }
                }
                return Err(Fault::Syntax);
            }
            if rest.starts_with(':') && !rest.starts_with("::") {
                let end = name_end(&rest[1..]);
                if rest[1..].starts_with('*') {
                    out.push(Tok::Name(Some(first.into()), "*".into()));
                    rest = &rest[2..];
                } else if end > 0 {
                    out.push(Tok::Name(Some(first.into()), rest[1..=end].into()));
                    rest = &rest[end + 1..];
                } else {
                    return Err(Fault::Syntax);
                }
                continue;
            }
            out.push(Tok::Name(None, first.into()));
            continue;
        }
        for m in MARKS.into_iter().chain([">"]) {
            if let Some(r) = rest.strip_prefix(m) {
                out.push(Tok::Op(m));
                rest = r;
                continue 'next;
            }
        }
        return Err(Fault::Syntax);
    }
}

/// How long the name without a colon at the start of `s` is.
fn name_end(s: &str) -> usize {
    let mut end = 0;
    for (i, c) in s.char_indices() {
        let next = i + c.len_utf8();
        if c == ':' || !is_name(if i == 0 { &s[..next] } else { "a" }) || (i > 0 && !is_name(&format!("a{c}"))) {
            break;
        }
        end = next;
    }
    end
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Axis {
    Ancestor,
    AncestorOrSelf,
    Attribute,
    Child,
    Descendant,
    DescendantOrSelf,
    Following,
    FollowingSibling,
    Namespace,
    Parent,
    Preceding,
    PrecedingSibling,
    Own,
}

#[derive(Clone, Debug)]
enum Test {
    Any,
    Text,
    Comment,
    Pi(Option<String>),
    /// A namespace if a prefix was written, and a name, or a star for any.
    Name(Option<Rc<str>>, String),
}

#[derive(Clone, Debug)]
struct Step {
    axis: Axis,
    test: Test,
    only: Vec<Expr>,
}

#[derive(Clone, Debug)]
enum Expr {
    Number(f64),
    Text(String),
    Two(&'static str, Box<Expr>, Box<Expr>),
    Minus(Box<Expr>),
    Call(&'static str, Vec<Expr>),
    /// What a path starts from (the node in hand if nothing), whether at the root, and the steps.
    Path(Option<Box<Expr>>, bool, Vec<Step>),
    Filter(Box<Expr>, Vec<Expr>),
    Var,
}

/// The functions, with how few and how many arguments they take.
const CALLS: [(&str, usize, usize); 27] = [
    ("last", 0, 0), ("position", 0, 0), ("count", 1, 1), ("id", 1, 1), ("local-name", 0, 1), ("namespace-uri", 0, 1), ("name", 0, 1),
    ("string", 0, 1), ("concat", 2, usize::MAX), ("starts-with", 2, 2), ("contains", 2, 2), ("substring-before", 2, 2), ("substring-after", 2, 2),
    ("substring", 2, 3), ("string-length", 0, 1), ("normalize-space", 0, 1), ("translate", 3, 3), ("boolean", 1, 1), ("not", 1, 1), ("true", 0, 0),
    ("false", 0, 0), ("lang", 1, 1), ("number", 0, 1), ("sum", 1, 1), ("floor", 1, 1), ("ceiling", 1, 1), ("round", 1, 1),
];

/// The operators from those that bind least to those that bind most.
const LEVELS: [&[&str]; 7] = [&["or"], &["and"], &["=", "!="], &["<", "<=", ">", ">="], &["+", "-"], &["*", "div", "mod"], &["|"]];

struct Reader<'a> {
    toks: Vec<Tok>,
    at: usize,
    spaces: &'a [(String, String)],
    depth: usize,
}

impl Reader<'_> {
    fn is(&self, op: &str) -> bool {
        matches!(self.toks.get(self.at), Some(Tok::Op(o)) if *o == op)
    }

    fn eat(&mut self, op: &str) -> bool {
        let ok = self.is(op);
        self.at += ok as usize;
        ok
    }

    fn need(&mut self, op: &str) -> Res<()> {
        if self.eat(op) { Ok(()) } else { Err(Fault::Syntax) }
    }

    fn expr(&mut self, level: usize) -> Res<Expr> {
        // An expression may be deeper than the stack.
        if level == 0 {
            self.depth += 1;
            if self.depth > 100 {
                return Err(Fault::Syntax);
            }
        }
        // A minus binds more than times and less than a union.
        if level == LEVELS.len() - 1 {
            let mut minus = 0;
            while self.eat("-") {
                minus += 1;
            }
            if minus > 0 {
                let e = self.two(level)?;
                let e = Expr::Minus(Box::new(e));
                return Ok(if minus % 2 == 1 { e } else { Expr::Minus(Box::new(e)) });
            }
        }
        let e = self.two(level)?;
        if level == 0 {
            self.depth -= 1;
        }
        Ok(e)
    }

    fn two(&mut self, level: usize) -> Res<Expr> {
        let inner = |r: &mut Self| if level + 1 < LEVELS.len() { r.expr(level + 1) } else { r.path() };
        let mut left = inner(self)?;
        let mut long = 0;
        while let Some(op) = LEVELS[level].iter().copied().find(|op| self.is(op)) {
            self.at += 1;
            long += 1;
            if long > 1000 {
                return Err(Fault::Syntax);
            }
            left = Expr::Two(op, Box::new(left), Box::new(inner(self)?));
        }
        Ok(left)
    }

    fn only(&mut self) -> Res<Vec<Expr>> {
        let mut out = Vec::new();
        while self.eat("[") {
            out.push(self.expr(0)?);
            self.need("]")?;
        }
        Ok(out)
    }

    fn path(&mut self) -> Res<Expr> {
        let start = match self.toks.get(self.at).cloned() {
            Some(Tok::Number(n)) => Some(Expr::Number(n)),
            Some(Tok::Text(t)) => Some(Expr::Text(t)),
            Some(Tok::Var) => Some(Expr::Var),
            Some(Tok::Op("(")) => {
                self.at += 1;
                let e = self.expr(0)?;
                if !self.is(")") {
                    return Err(Fault::Syntax);
                }
                Some(e)
            }
            Some(Tok::Name(p, n)) if self.toks.get(self.at + 1) == Some(&Tok::Op("(")) && !(p.is_none() && matches!(n.as_str(), "text" | "node" | "comment" | "processing-instruction")) => {
                self.at += 2;
                let mut args = Vec::new();
                if !self.is(")") {
                    args.push(self.expr(0)?);
                    while self.eat(",") {
                        args.push(self.expr(0)?);
                    }
                }
                if !self.is(")") {
                    return Err(Fault::Syntax);
                }
                let (name, _, _) = CALLS.into_iter().find(|(c, few, many)| p.is_none() && *c == n && (*few..=*many).contains(&args.len())).ok_or(Fault::Syntax)?;
                Some(Expr::Call(name, args))
            }
            _ => None,
        };
        if let Some(e) = start {
            self.at += 1;
            let only = self.only()?;
            let e = if only.is_empty() { e } else { Expr::Filter(Box::new(e), only) };
            let mut steps = Vec::new();
            self.more(&mut steps)?;
            return Ok(if steps.is_empty() { e } else { Expr::Path(Some(Box::new(e)), false, steps) });
        }
        let mut steps = Vec::new();
        if self.eat("/") {
            if matches!(self.toks.get(self.at), Some(Tok::Name(..) | Tok::Op("@" | "." | ".."))) {
                steps.push(self.step()?);
                self.more(&mut steps)?;
            }
            return Ok(Expr::Path(None, true, steps));
        }
        if self.is("//") {
            self.more(&mut steps)?;
            return Ok(Expr::Path(None, true, steps));
        }
        steps.push(self.step()?);
        self.more(&mut steps)?;
        Ok(Expr::Path(None, false, steps))
    }

    fn more(&mut self, steps: &mut Vec<Step>) -> Res<()> {
        loop {
            if self.eat("//") {
                let mut s = self.step()?;
                // `//a` is the descendants called a, where no place among siblings is asked for.
                if s.axis == Axis::Child && s.only.iter().all(plain) {
                    s.axis = Axis::Descendant;
                } else {
                    steps.push(Step { axis: Axis::DescendantOrSelf, test: Test::Any, only: Vec::new() });
                }
                steps.push(s);
            } else if self.eat("/") {
                let s = self.step()?;
                steps.push(s);
            } else {
                return Ok(());
            }
        }
    }

    fn step(&mut self) -> Res<Step> {
        if self.eat(".") {
            return Ok(Step { axis: Axis::Own, test: Test::Any, only: Vec::new() });
        }
        if self.eat("..") {
            return Ok(Step { axis: Axis::Parent, test: Test::Any, only: Vec::new() });
        }
        let mut axis = Axis::Child;
        if self.eat("@") {
            axis = Axis::Attribute;
        } else if let (Some(Tok::Name(None, n)), Some(Tok::Op("::"))) = (self.toks.get(self.at), self.toks.get(self.at + 1)) {
            axis = match n.as_str() {
                "ancestor" => Axis::Ancestor,
                "ancestor-or-self" => Axis::AncestorOrSelf,
                "attribute" => Axis::Attribute,
                "child" => Axis::Child,
                "descendant" => Axis::Descendant,
                "descendant-or-self" => Axis::DescendantOrSelf,
                "following" => Axis::Following,
                "following-sibling" => Axis::FollowingSibling,
                "namespace" => Axis::Namespace,
                "parent" => Axis::Parent,
                "preceding" => Axis::Preceding,
                "preceding-sibling" => Axis::PrecedingSibling,
                "self" => Axis::Own,
                _ => return Err(Fault::Syntax),
            };
            self.at += 2;
        }
        let Some(Tok::Name(prefix, name)) = self.toks.get(self.at).cloned() else { return Err(Fault::Syntax) };
        self.at += 1;
        let test = if prefix.is_none() && matches!(name.as_str(), "text" | "node" | "comment" | "processing-instruction") && self.eat("(") {
            let target = match self.toks.get(self.at) {
                Some(Tok::Text(t)) if name == "processing-instruction" => Some(t.clone()),
                _ => None,
            };
            self.at += target.is_some() as usize;
            self.need(")")?;
            match name.as_str() {
                "text" => Test::Text,
                "node" => Test::Any,
                "comment" => Test::Comment,
                _ => Test::Pi(target),
            }
        } else {
            let ns = prefix.map(|p| self.spaces.iter().find(|(q, _)| *q == p).map_or("".into(), |(_, u)| u.as_str().into()));
            Test::Name(ns, name)
        };
        Ok(Step { axis, test, only: self.only()? })
    }
}

/// Is a condition the same wherever in its list the node stands: neither a number nor about places?
fn plain(e: &Expr) -> bool {
    fn asks(e: &Expr) -> bool {
        match e {
            Expr::Call("last" | "position", _) => true,
            Expr::Call(_, args) => args.iter().any(asks),
            Expr::Two(_, a, b) => asks(a) || asks(b),
            Expr::Minus(a) => asks(a),
            // Conditions further in ask about lists of their own.
            Expr::Path(from, ..) => from.as_ref().is_some_and(|f| asks(f)),
            Expr::Filter(e, _) => asks(e),
            Expr::Number(_) | Expr::Text(_) | Expr::Var => false,
        }
    }
    let truth = matches!(e, Expr::Path(..) | Expr::Two("or" | "and" | "=" | "!=" | "<" | "<=" | ">" | ">=" | "|", ..) | Expr::Call("not" | "true" | "false" | "boolean" | "contains" | "starts-with" | "lang", _));
    truth && !asks(e)
}

/// An expression that was read.
pub struct Query(Expr);

/// The prefixes that an expression names namespaces by.
pub fn prefixes(text: &str) -> Res<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for t in tokens(text)? {
        if let Tok::Name(Some(p), _) = t {
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    read(text, &[])?;
    Ok(out)
}

/// Read an expression, in which prefixes stand for these namespaces.
pub fn read(text: &str, spaces: &[(String, String)]) -> Res<Query> {
    let mut r = Reader { toks: tokens(text)?, at: 0, spaces, depth: 0 };
    let e = r.expr(0)?;
    if r.at == r.toks.len() { Ok(Query(e)) } else { Err(Fault::Syntax) }
}

// ───────────────────────────── finding ─────────────────────────────

/// The number a text stands for.
fn number(s: &str) -> f64 {
    let t = s.trim_matches([' ', '\t', '\n', '\r']);
    let digits = t.strip_prefix('-').unwrap_or(t);
    let fits = digits.bytes().any(|b| b.is_ascii_digit()) && digits.bytes().all(|b| b.is_ascii_digit() || b == b'.') && digits.matches('.').count() < 2;
    if fits { t.parse().unwrap_or(f64::NAN) } else { f64::NAN }
}

/// A number as text: never with an exponent.
fn written(n: f64) -> String {
    if n.is_nan() {
        "NaN".into()
    } else if n.is_infinite() {
        if n > 0.0 { "Infinity" } else { "-Infinity" }.into()
    } else if n == 0.0 {
        "0".into()
    } else {
        n.to_string()
    }
}

/// Halves go up, and what is not a number stays so.
fn round(n: f64) -> f64 {
    if n.is_finite() && n.fract() != 0.0 { (n + 0.5).floor() } else { n }
}

struct Finder<'a> {
    dom: &'a Dom,
    /// Names in it are found as HTML's are: whatever their capitals.
    html: bool,
    /// Where each node stands in the document, once that is asked for.
    order: std::cell::OnceCell<Vec<u32>>,
    root: NodeId,
}

#[derive(Clone, Copy)]
struct At {
    spot: Spot,
    place: usize,
    size: usize,
}

/// Work out an expression for a node.
pub fn find(dom: &Dom, query: &Query, from: Spot) -> Res<Value> {
    let (Spot::Node(n) | Spot::Attr(n, _)) = from;
    let f = Finder { dom, html: !dom.in_xml(n), order: Default::default(), root: dom.tree_root(n) };
    f.value(&query.0, At { spot: from, place: 1, size: 1 })
}

/// What a node or attribute holds, as text.
pub fn text_of(dom: &Dom, s: Spot) -> String {
    match s {
        Spot::Attr(n, i) => dom.element(n).and_then(|e| e.attrs.get(i)).map(|a| a.1.clone()).unwrap_or_default(),
        Spot::Node(n) => match &dom.nodes[n].data {
            NodeData::Comment(t) | NodeData::Pi(_, t) => t.clone(),
            _ => dom.text_content(n),
        },
    }
}

impl Finder<'_> {
    fn up(&self, s: Spot) -> Option<NodeId> {
        match s {
            Spot::Node(n) => self.dom.nodes[n].parent,
            Spot::Attr(n, _) => Some(n),
        }
    }

    fn sort(&self, set: &mut Vec<Spot>) {
        if set.len() < 2 {
            return;
        }
        let order = self.order.get_or_init(|| {
            let mut out = vec![0; self.dom.nodes.len()];
            let mut stack = vec![self.root];
            let mut next = 0;
            while let Some(n) = stack.pop() {
                next += 1;
                out[n] = next;
                stack.extend(self.dom.nodes[n].children.iter().rev());
            }
            out
        });
        set.sort_by_key(|s| match *s {
            Spot::Node(n) => (order[n], 0),
            Spot::Attr(n, i) => (order[n], i + 1),
        });
        set.dedup();
    }

    fn text(&self, v: Value) -> String {
        match v {
            Value::Number(n) => written(n),
            Value::Text(t) => t,
            Value::Truth(b) => b.to_string(),
            Value::Set(s) => s.first().map(|&s| text_of(self.dom, s)).unwrap_or_default(),
        }
    }

    fn number(&self, v: Value) -> f64 {
        match v {
            Value::Number(n) => n,
            Value::Truth(b) => b as i32 as f64,
            v => number(&self.text(v)),
        }
    }

    fn truth(&self, v: &Value) -> bool {
        match v {
            Value::Number(n) => *n != 0.0 && !n.is_nan(),
            Value::Text(t) => !t.is_empty(),
            Value::Truth(b) => *b,
            Value::Set(s) => !s.is_empty(),
        }
    }

    fn compare(&self, op: &str, a: Value, b: Value) -> bool {
        let num = |a: f64, b: f64| match op {
            "=" => a == b,
            "!=" => a != b,
            "<" => a < b,
            "<=" => a <= b,
            ">" => a > b,
            _ => a >= b,
        };
        let equal = matches!(op, "=" | "!=");
        match (a, b) {
            (Value::Set(a), Value::Set(b)) => {
                let texts = |s: Vec<Spot>| s.into_iter().map(|s| text_of(self.dom, s)).collect::<Vec<_>>();
                let (a, b) = (texts(a), texts(b));
                if op == "=" {
                    let known: HashSet<&str> = a.iter().map(|t| t.as_str()).collect();
                    return b.iter().any(|t| known.contains(t.as_str()));
                }
                if op == "!=" {
                    return a.iter().any(|x| b.iter().any(|y| x != y));
                }
                let b: Vec<f64> = b.iter().map(|t| number(t)).collect();
                a.iter().map(|t| number(t)).any(|x| b.iter().any(|&y| num(x, y)))
            }
            (Value::Set(s), Value::Truth(b)) => num(!s.is_empty() as i32 as f64, b as i32 as f64),
            (Value::Truth(b), Value::Set(s)) => num(b as i32 as f64, !s.is_empty() as i32 as f64),
            (Value::Set(s), Value::Text(t)) if equal => s.iter().any(|&s| (text_of(self.dom, s) == t) == (op == "=")),
            (Value::Text(t), Value::Set(s)) if equal => s.iter().any(|&s| (text_of(self.dom, s) == t) == (op == "=")),
            (Value::Set(s), v) => {
                let v = self.number(v);
                s.iter().any(|&s| num(number(&text_of(self.dom, s)), v))
            }
            (v, Value::Set(s)) => {
                let v = self.number(v);
                s.iter().any(|&s| num(v, number(&text_of(self.dom, s))))
            }
            (a, b) if equal && (matches!(a, Value::Truth(_)) || matches!(b, Value::Truth(_))) => (self.truth(&a) == self.truth(&b)) == (op == "="),
            (a, b) if equal && !matches!(a, Value::Number(_)) && !matches!(b, Value::Number(_)) => (self.text(a) == self.text(b)) == (op == "="),
            (a, b) => num(self.number(a), self.number(b)),
        }
    }

    fn set(&self, e: &Expr, at: At) -> Res<Vec<Spot>> {
        match self.value(e, at)? {
            Value::Set(s) => Ok(s),
            _ => Err(Fault::Kind),
        }
    }

    fn value(&self, e: &Expr, at: At) -> Res<Value> {
        Ok(match e {
            Expr::Number(n) => Value::Number(*n),
            Expr::Text(t) => Value::Text(t.clone()),
            Expr::Var => return Err(Fault::Kind),
            Expr::Minus(e) => Value::Number(-self.number(self.value(e, at)?)),
            Expr::Two("or", a, b) => Value::Truth(self.truth(&self.value(a, at)?) || self.truth(&self.value(b, at)?)),
            Expr::Two("and", a, b) => Value::Truth(self.truth(&self.value(a, at)?) && self.truth(&self.value(b, at)?)),
            Expr::Two("|", a, b) => {
                let mut s = self.set(a, at)?;
                s.extend(self.set(b, at)?);
                self.sort(&mut s);
                Value::Set(s)
            }
            Expr::Two(op @ ("=" | "!=" | "<" | "<=" | ">" | ">="), a, b) => Value::Truth(self.compare(op, self.value(a, at)?, self.value(b, at)?)),
            Expr::Two(op, a, b) => {
                let (a, b) = (self.number(self.value(a, at)?), self.number(self.value(b, at)?));
                Value::Number(match *op {
                    "+" => a + b,
                    "-" => a - b,
                    "*" => a * b,
                    "div" => a / b,
                    _ => a % b,
                })
            }
            Expr::Filter(e, only) => {
                let mut s = self.set(e, at)?;
                for o in only {
                    s = self.keep(s, o)?;
                }
                Value::Set(s)
            }
            Expr::Path(from, rooted, steps) => {
                let mut set = match from {
                    Some(e) => self.set(e, at)?,
                    None if *rooted => vec![Spot::Node(self.root)],
                    None => vec![at.spot],
                };
                for s in steps {
                    set = self.step(s, &set)?;
                }
                Value::Set(set)
            }
            Expr::Call(name, args) => self.call(name, args, at)?,
        })
    }

    /// Those of a list, in the order given, for which a condition holds.
    fn keep(&self, set: Vec<Spot>, only: &Expr) -> Res<Vec<Spot>> {
        let size = set.len();
        let mut out = Vec::new();
        for (i, spot) in set.into_iter().enumerate() {
            let ok = match self.value(only, At { spot, place: i + 1, size })? {
                Value::Number(n) => n == (i + 1) as f64,
                v => self.truth(&v),
            };
            if ok {
                out.push(spot);
            }
        }
        Ok(out)
    }

    fn step(&self, step: &Step, from: &[Spot]) -> Res<Vec<Spot>> {
        let mut all = Vec::new();
        // The descendants of a node that is in what was gone through already are found already.
        let mut done: HashSet<NodeId> = HashSet::default();
        let quick = step.only.iter().all(plain) && matches!(step.axis, Axis::Descendant | Axis::DescendantOrSelf);
        for &s in from {
            let mut found: Vec<Spot> = Vec::new();
            self.along(step.axis, s, quick.then_some(&mut done), &mut |s| {
                if self.fits(step, s) {
                    found.push(s);
                }
            });
            for o in &step.only {
                found = self.keep(found, o)?;
            }
            if matches!(step.axis, Axis::Ancestor | Axis::AncestorOrSelf | Axis::Preceding | Axis::PrecedingSibling) {
                found.reverse();
            }
            all.extend(found);
        }
        if from.len() > 1 {
            self.sort(&mut all);
        }
        Ok(all)
    }

    /// Visit the nodes along an axis, nearest first.
    fn along(&self, axis: Axis, from: Spot, mut done: Option<&mut HashSet<NodeId>>, visit: &mut dyn FnMut(Spot)) {
        let dom = self.dom;
        let mut under = |n: NodeId, own: bool, visit: &mut dyn FnMut(Spot)| {
            let mut stack: Vec<NodeId> = if own { vec![n] } else { dom.nodes[n].children.iter().rev().copied().collect() };
            while let Some(k) = stack.pop() {
                if let Some(done) = &mut done {
                    if !done.insert(k) {
                        continue;
                    }
                }
                visit(Spot::Node(k));
                stack.extend(dom.nodes[k].children.iter().rev());
            }
        };
        let above = |mut cur: Option<NodeId>, visit: &mut dyn FnMut(Spot)| {
            while let Some(n) = cur {
                visit(Spot::Node(n));
                cur = dom.nodes[n].parent;
            }
        };
        let siblings = |n: NodeId| -> (&[NodeId], usize) {
            let Some(p) = dom.nodes[n].parent else { return (&[], 0) };
            let kids = &dom.nodes[p].children;
            (kids, kids.iter().position(|&k| k == n).unwrap_or(0))
        };
        match (axis, from) {
            (Axis::Own, s) => visit(s),
            (Axis::Parent, s) => {
                if let Some(p) = self.up(s) {
                    visit(Spot::Node(p));
                }
            }
            (Axis::Ancestor, s) => above(self.up(s), visit),
            (Axis::AncestorOrSelf, s) => {
                visit(s);
                above(self.up(s), visit);
            }
            (Axis::Child, Spot::Node(n)) => dom.nodes[n].children.iter().for_each(|&k| visit(Spot::Node(k))),
            (Axis::Descendant, Spot::Node(n)) => under(n, false, visit),
            (Axis::DescendantOrSelf, Spot::Node(n)) => under(n, true, visit),
            (Axis::DescendantOrSelf, s) => visit(s),
            (Axis::Attribute, Spot::Node(n)) => {
                let Some(e) = dom.element(n) else { return };
                for (i, (k, _)) in e.attrs.iter().enumerate() {
                    // Declarations of namespaces are not attributes here.
                    if e.ns_of_attr(k).is_none_or(|u| **u != *XMLNS_NS) {
                        visit(Spot::Attr(n, i));
                    }
                }
            }
            (Axis::FollowingSibling, Spot::Node(n)) => {
                let (kids, i) = siblings(n);
                kids.iter().skip(i + 1).for_each(|&k| visit(Spot::Node(k)));
            }
            (Axis::PrecedingSibling, Spot::Node(n)) => {
                let (kids, i) = siblings(n);
                kids[..i].iter().rev().for_each(|&k| visit(Spot::Node(k)));
            }
            (Axis::Following, s) => {
                let (Spot::Node(n) | Spot::Attr(n, _)) = s;
                if matches!(s, Spot::Attr(..)) {
                    under(n, false, visit);
                }
                let mut cur = Some(n);
                while let Some(n) = cur {
                    let (kids, i) = siblings(n);
                    for &k in kids.iter().skip(i + 1) {
                        under(k, true, visit);
                    }
                    cur = dom.nodes[n].parent;
                }
            }
            (Axis::Preceding, s) => {
                let (Spot::Node(n) | Spot::Attr(n, _)) = s;
                let mut cur = Some(n);
                while let Some(n) = cur {
                    let (kids, i) = siblings(n);
                    for &k in kids[..i].iter().rev() {
                        let mut all = Vec::new();
                        under(k, true, &mut |s| all.push(s));
                        all.into_iter().rev().for_each(&mut *visit);
                    }
                    cur = dom.nodes[n].parent;
                }
            }
            _ => {}
        }
    }

    fn fits(&self, step: &Step, s: Spot) -> bool {
        match (&step.test, s) {
            (Test::Any, _) => true,
            (Test::Text, Spot::Node(n)) => matches!(self.dom.nodes[n].data, NodeData::Text(_)),
            (Test::Comment, Spot::Node(n)) => matches!(self.dom.nodes[n].data, NodeData::Comment(_)),
            (Test::Pi(t), Spot::Node(n)) => matches!(&self.dom.nodes[n].data, NodeData::Pi(own, _) if t.as_ref().is_none_or(|t| t == own)),
            (Test::Name(ns, name), Spot::Node(n)) if step.axis != Axis::Attribute => {
                let Some(e) = self.dom.element(n).filter(|e| e.tag != "#document-fragment") else { return false };
                let own = e.ns.as_deref().unwrap_or(HTML_NS);
                match ns {
                    None if name == "*" => true,
                    None if self.html && e.ns.is_none() => e.tag.eq_ignore_ascii_case(name),
                    None => own.is_empty() && e.tag == *name,
                    Some(u) => own == &**u && (name == "*" || e.tag == *name || (self.html && e.ns.is_none() && e.tag.eq_ignore_ascii_case(name))),
                }
            }
            (Test::Name(ns, name), Spot::Attr(n, i)) if step.axis == Axis::Attribute => {
                let Some(e) = self.dom.element(n) else { return false };
                let k = e.attrs[i].0.as_str();
                let own = e.ns_of_attr(k).map_or("", |u| u);
                let same = |k: &str| k == name || (self.html && e.ns.is_none() && k.eq_ignore_ascii_case(name));
                match ns {
                    None if name == "*" => true,
                    None => own.is_empty() && same(k),
                    Some(u) => own == &**u && (name == "*" || same(e.local_attr(k))),
                }
            }
            _ => false,
        }
    }

    fn call(&self, name: &str, args: &[Expr], at: At) -> Res<Value> {
        // Many are about the node in hand when nothing is given.
        let given = |i: usize| -> Res<Value> {
            match args.get(i) {
                Some(e) => self.value(e, at),
                None => Ok(Value::Set(vec![at.spot])),
            }
        };
        let text = |i: usize| given(i).map(|v| self.text(v));
        let one = |i: usize| -> Res<Option<Spot>> {
            match given(i)? {
                Value::Set(s) => Ok(s.first().copied()),
                _ => Err(Fault::Kind),
            }
        };
        Ok(match name {
            "last" => Value::Number(at.size as f64),
            "position" => Value::Number(at.place as f64),
            "count" => Value::Number(self.set(&args[0], at)?.len() as f64),
            "id" => {
                let list = match self.value(&args[0], at)? {
                    Value::Set(s) => s.iter().map(|&s| text_of(self.dom, s)).collect::<Vec<_>>().join(" "),
                    v => self.text(v),
                };
                let mut out: Vec<Spot> = list.split([' ', '\t', '\n', '\r']).filter_map(|id| self.dom.by_name(self.root, id, false)).map(Spot::Node).collect();
                self.sort(&mut out);
                Value::Set(out)
            }
            "local-name" | "name" | "namespace-uri" => {
                let Some(s) = one(0)? else { return Ok(Value::Text(String::new())) };
                Value::Text(match s {
                    Spot::Attr(n, i) => self.dom.element(n).map(|e| {
                        let k = e.attrs[i].0.as_str();
                        match name {
                            "name" => k,
                            "local-name" => e.local_attr(k),
                            _ => e.ns_of_attr(k).map_or("", |u| u),
                        }
                        .to_string()
                    }),
                    Spot::Node(n) => match &self.dom.nodes[n].data {
                        NodeData::Element(e) if e.tag != "#document-fragment" => Some(match name {
                            "name" => e.qname().into_owned(),
                            "local-name" => e.tag.clone(),
                            _ => e.ns.as_deref().unwrap_or(HTML_NS).to_string(),
                        }),
                        NodeData::Pi(t, _) if name != "namespace-uri" => Some(t.clone()),
                        _ => None,
                    },
                }.unwrap_or_default())
            }
            "string" => Value::Text(text(0)?),
            "concat" => {
                let mut out = String::new();
                for i in 0..args.len() {
                    out += &text(i)?;
                }
                Value::Text(out)
            }
            "starts-with" => Value::Truth(text(0)?.starts_with(&text(1)?)),
            "contains" => Value::Truth(text(0)?.contains(&text(1)?)),
            "substring-before" => {
                let (a, b) = (text(0)?, text(1)?);
                Value::Text(a.find(&b).map(|i| a[..i].to_string()).unwrap_or_default())
            }
            "substring-after" => {
                let (a, b) = (text(0)?, text(1)?);
                Value::Text(a.find(&b).map(|i| a[i + b.len()..].to_string()).unwrap_or_default())
            }
            "substring" => {
                let (s, from) = (text(0)?, round(self.number(given(1)?)));
                let end = if args.len() > 2 { from + round(self.number(given(2)?)) } else { f64::INFINITY };
                Value::Text(s.chars().enumerate().filter(|(i, _)| (i + 1) as f64 >= from && ((i + 1) as f64) < end).map(|(_, c)| c).collect())
            }
            "string-length" => Value::Number(text(0)?.chars().count() as f64),
            "normalize-space" => Value::Text(text(0)?.split([' ', '\t', '\n', '\r']).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ")),
            "translate" => {
                let (s, from, to) = (text(0)?, text(1)?.chars().collect::<Vec<_>>(), text(2)?.chars().collect::<Vec<_>>());
                Value::Text(s.chars().filter_map(|c| match from.iter().position(|&f| f == c) {
                    Some(i) => to.get(i).copied(),
                    None => Some(c),
                }).collect())
            }
            "boolean" => Value::Truth(self.truth(&given(0)?)),
            "not" => Value::Truth(!self.truth(&given(0)?)),
            "true" => Value::Truth(true),
            "false" => Value::Truth(false),
            "lang" => {
                let want = text(0)?.to_ascii_lowercase();
                let mut cur = match at.spot {
                    Spot::Node(n) | Spot::Attr(n, _) => Some(n),
                };
                while let Some(n) = cur {
                    if let Some(own) = self.dom.element(n).and_then(|e| e.attr_in(XML_NS, "lang")) {
                        let own = own.to_ascii_lowercase();
                        return Ok(Value::Truth(own.strip_prefix(&want).is_some_and(|r| r.is_empty() || r.starts_with('-'))));
                    }
                    cur = self.dom.nodes[n].parent;
                }
                Value::Truth(false)
            }
            "number" => Value::Number(self.number(given(0)?)),
            "sum" => Value::Number(self.set(&args[0], at)?.into_iter().map(|s| number(&text_of(self.dom, s))).sum::<f64>() + 0.0),
            "floor" => Value::Number(self.number(given(0)?).floor()),
            "ceiling" => Value::Number(self.number(given(0)?).ceil()),
            _ => Value::Number(round(self.number(given(0)?))),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What an expression comes to for the root of a document: nodes by name, or by text in quotes.
    fn ask(dom: &Dom, q: &str) -> String {
        let spaces = [("x".to_string(), "urn:x".to_string())];
        let q = match read(q, &spaces) {
            Ok(q) => q,
            Err(e) => return format!("{e:?}"),
        };
        match find(dom, &q, Spot::Node(Dom::ROOT)) {
            Err(e) => format!("{e:?}"),
            Ok(Value::Number(n)) => written(n),
            Ok(Value::Text(t)) => format!("'{t}'"),
            Ok(Value::Truth(b)) => b.to_string(),
            Ok(Value::Set(s)) => s.iter().map(|&s| match s {
                Spot::Attr(n, i) => format!("@{}", dom.element(n).unwrap().attrs[i].0),
                Spot::Node(n) => match &dom.nodes[n].data {
                    NodeData::Element(e) => e.attr("i").map_or(e.qname().into_owned(), str::to_string),
                    NodeData::Text(t) => format!("\"{t}\""),
                    NodeData::Document => "/".into(),
                    other => format!("{other:?}"),
                },
            }).collect::<Vec<_>>().join(" "),
        }
    }

    #[test]
    fn paths_find_nodes_in_the_order_of_the_document() {
        let mut dom = crate::xml::read("<r xmlns:x='urn:x'><a i='1' k='v'><b i='2'>t</b><b i='3'><a i='4'/></b></a><x:a i='5' x:k='w'/><a i='6'><b i='7'>u</b></a><!--c--><?p d?></r>").dom;
        dom.xml.insert(Dom::ROOT, Default::default());
        for (q, is) in [
            ("/r/a", "1 6"), ("//a", "1 4 6"), ("//b[1]", "2 7"), ("(//b)[1]", "2"), ("(//b)[last()]", "7"), ("//b[last()]", "3 7"), ("//a/b[position()=2]", "3"), ("//x:a", "5"), ("//x:*", "5"),
            ("//a[@k='v']/b", "2 3"), ("//@x:k", "@x:k"), ("//@k", "@k"), ("//a[4]", ""), ("//b[.='u']/..", "6"), ("//b[a]/preceding-sibling::*", "2"), ("//a[@i=4]/ancestor::*", "r 1 3"),
            ("//a[@i=4]/ancestor::*[1]", "3"), ("//b[@i=3]/following::*", "5 6 7"), ("//b[@i=7]/preceding::*", "1 2 3 4 5"), ("//b[@i=7]/preceding::b[1]", "3"), ("//a | //b[1] | /", "/ 1 2 4 6 7"),
            ("//text()", "\"t\" \"u\""), ("/", "/"), ("//a//a", "4"), ("//*[self::a or self::b][@i > 5]", "6 7"), ("//b/../../a", "1 6"), ("//processing-instruction('p')", "Pi(\"p\", \"d\")"), ("//processing-instruction('q')", ""),
            ("//comment()", "Comment(\"c\")"), ("//div", ""), ("//a/@*[name()='k']/..", "1"),
        ] {
            assert_eq!(ask(&dom, q), is, "{q}");
        }
    }

    #[test]
    fn sums_and_words_come_out_as_the_recommendation_says() {
        let dom = crate::xml::read("<r><n>1</n><n>2</n><n>3.5</n><e xml:lang='en-GB'><f id='k'/></e></r>").dom;
        for (q, is) in [
            ("1 + 2 * 3 - 4 div 2", "5"), ("-(2) - -3", "1"), ("--1", "1"), ("5 mod -2", "1"), ("-5 mod 2", "-1"), ("1 div 0", "Infinity"), ("0 div 0", "NaN"), ("sum(//n)", "6.5"), ("count(//n)", "3"),
            ("string(1000000000000000000000)", "'1000000000000000000000'"), ("string(-0)", "'0'"), ("string(.5)", "'0.5'"), ("number(' -12.5 ')", "-12.5"), ("number('1e3')", "NaN"), ("number('')", "NaN"),
            ("round(-1.5)", "-1"), ("round(2.5)", "3"), ("floor(-1.5)", "-2"), ("ceiling(1.2)", "2"), ("substring('12345', 2, 3)", "'234'"), ("substring('12345', 1.5, 2.6)", "'234'"), ("substring('12345', 0, 3)", "'12'"),
            ("substring('12345', 0 div 0, 3)", "''"), ("substring('12345', -42, 1 div 0)", "'12345'"), ("translate('bar','abc','AB')", "'BAr'"), ("normalize-space('  a  b ')", "'a b'"), ("concat('a', 1, true())", "'a1true'"),
            ("substring-before('1999/04','/')", "'1999'"), ("substring-after('1999/04','/')", "'04'"), ("contains('abc','')", "true"), ("//n = 2", "true"), ("//n != 2", "true"), ("//n > 3", "true"), ("//n = //zz", "false"),
            ("'a' = true()", "true"), ("'1' = 1.0", "true"), ("1 < 2 and not(2 <= 1)", "true"), ("boolean(//zz)", "false"), ("string(//n[2])", "'2'"), ("local-name(//f)", "'f'"), ("//f[lang('en')]", "f"), ("//f[lang('e')]", ""), ("id('k no')", "f"),
            ("string-length('caf\u{e9}')", "4"), ("3-2", "1"), ("//n[1]*2", "2"), ("* * *", "15252.25"),
        ] {
            assert_eq!(ask(&dom, q), is, "{q}");
        }
    }

    #[test]
    fn what_is_not_an_expression_is_refused() {
        let dom = crate::xml::read("<r/>").dom;
        for bad in ["", "//", "a b", "a[", "a]", "(a", "foo()", "count()", "count(1,2)", "a::b", "'open", "1 +", "@", "a:", "x:f()", "!", "a/", "text(", "node()()"] {
            assert_eq!(ask(&dom, bad), "Syntax", "{bad}");
        }
        for bad in ["count(1)", "'a'/b", "'a'|b", "$v", "sum('1')"] {
            assert_eq!(ask(&dom, bad), "Kind", "{bad}");
        }
        assert_eq!(prefixes("//p:a[@q:b]/p:c").unwrap(), ["p", "q"]);
        // Expressions come from outside too.
        assert_eq!(ask(&dom, &"(".repeat(100_000)), "Syntax");
        assert_eq!(ask(&dom, &format!("{}1{}", "(".repeat(5000), ")".repeat(5000))), "Syntax");
        assert_eq!(ask(&dom, &"not(".repeat(50_000)), "Syntax");
        assert_eq!(ask(&dom, &format!("1{}", "+1".repeat(5000))), "Syntax");
        assert_eq!(ask(&dom, &format!("{}1", "-".repeat(100_000))), "1");
    }

    #[test]
    fn a_page_of_html_is_asked_by_names_in_any_capitals() {
        let dom = crate::html::parse("<!DOCTYPE html><body><P Id=a>x</P><svg><linearGradient/></svg>");
        assert_eq!((ask(&dom, "//p"), ask(&dom, "//P"), ask(&dom, "//p[@ID='a']")), ("p".into(), "p".into(), "p".into()));
        assert_eq!((ask(&dom, "//svg"), ask(&dom, "count(//*)")), (String::new(), "6".into()));
        assert_eq!(ask(&dom, "string(//p/@id)"), "'a'");
    }
}
