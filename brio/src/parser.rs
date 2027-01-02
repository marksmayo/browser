//! Tokens to a syntax tree. The parser also keeps book of the scopes and of every name used, so
//! that when it is done it is known which variables closures need.

use crate::ast::*;
use crate::atoms::*;
use crate::lexer::*;
use crate::value::Key;
use std::cell::OnceCell;
use crate::atoms::QuickSet;
use std::rc::Rc;

pub struct Options {
    pub module: bool,
    pub strict: bool,
    /// For a direct `eval`: where it is.
    pub outer: Option<(Rc<Program>, ScopeId)>,
    pub eval: bool,
}

/// What the innermost function allows.
#[derive(Clone, Default)]
struct Ctx {
    is_async: bool,
    is_gen: bool,
    returns: bool,
    /// `super.x` and `super()`.
    super_prop: bool,
    super_call: bool,
    new_target: bool,
    /// In a field or static block, where `arguments` is not allowed.
    field: bool,
    /// Among parameters, where nothing can be waited for.
    params: bool,
    static_block: bool,
    labels: Vec<(Key, bool)>,
    loops: u32,
    breaks: u32,
}

pub struct Parser<'a> {
    lex: Lexer,
    core: &'a mut Core,
    tok: Token,
    prev_end: Pos,
    scopes: Vec<Scope>,
    scope: ScopeId,
    refs: Vec<(ScopeId, Key, Pos)>,
    /// Names that are assigned to.
    writes: Vec<(ScopeId, Key)>,
    /// Where parentheses open that are not the parameters of an arrow function.
    not_arrows: QuickSet<Pos>,
    ctx: Ctx,
    /// Where `{a = 1}` stands that is not yet known to be a pattern.
    cover: Option<Pos>,
    /// The last expression in parentheses ended here.
    paren_end: Pos,
    module: ModuleInfo,
    is_module: bool,
    exported: QuickSet<Key>,
    local_exports: Vec<(Key, Pos)>,
    outer: Option<(Rc<Program>, ScopeId)>,
    depth: u32,
    temps: u32,
}

type P<T> = LexRes<T>;

fn fail<T>(m: impl Into<String>, pos: Pos) -> P<T> {
    Err((m.into(), pos))
}

pub fn parse(core: &mut Core, source: Rc<Source>, opts: Options) -> P<Program> {
    let mut lex = Lexer::new(source.clone());
    lex.html = !opts.module;
    lex.strict = opts.strict || opts.module;
    let strict = lex.strict;
    let mut p = Parser {
        lex,
        core,
        tok: Token { t: T::End, start: 0, end: 0, nl: false, escaped: false, name: Key::NONE, num: 0.0 },
        prev_end: 0,
        scopes: Vec::new(),
        scope: 0,
        refs: Vec::new(),
        writes: Vec::new(),
        not_arrows: QuickSet::default(),
        ctx: Ctx::default(),
        cover: None,
        paren_end: u32::MAX,
        module: ModuleInfo::default(),
        is_module: opts.module,
        exported: QuickSet::default(),
        local_exports: Vec::new(),
        outer: opts.outer.clone(),
        depth: 0,
        temps: 0,
    };
    let kind = if opts.module { ScopeKind::Module } else if opts.eval { ScopeKind::Eval } else { ScopeKind::Script };
    p.scopes.push(Scope { parent: None, kind, vars: Vec::new(), map: QuickMap::default(), cells: 0, eval: false, strict, writes: false, funcs: Vec::new(), lifted: Vec::new() });
    p.ctx.is_async = opts.module;
    if let Some((prog, scope)) = &opts.outer {
        // What the function around the eval allows, it allows too.
        let mut s = Some(*scope);
        let mut prog = prog.clone();
        'out: loop {
            while let Some(i) = s {
                let sc = &prog.scopes[i as usize];
                if sc.kind == ScopeKind::Func {
                    p.ctx.new_target = true;
                    p.ctx.super_prop = sc.map.contains_key(&a::HOME);
                    p.ctx.super_call = sc.map.contains_key(&a::CALLEE);
                    p.ctx.field = sc.map.contains_key(&a::FIELDS);
                    break 'out;
                }
                s = sc.parent;
            }
            let Some((up, at)) = prog.outer.clone() else { break };
            prog = up;
            s = Some(at);
        }
    }
    p.advance()?;
    let body = p.body_statements(T::End, true)?;
    let strict = p.lex.strict;
    p.scopes[0].strict = strict;
    for (name, pos) in std::mem::take(&mut p.local_exports) {
        if !p.scopes[0].map.contains_key(&name) {
            return fail(format!("Export '{}' is not defined in module", p.core.text_of(name)), pos);
        }
        // Other modules look at them.
        p.cell(0, name);
    }
    p.resolve()?;
    if opts.module {
        // All that a module declares is in cells, so that importers see it change.
        for i in 0..p.scopes[0].vars.len() {
            let name = p.scopes[0].vars[i].name;
            p.cell(0, name);
        }
    }
    let end = source.text.len() as Pos;
    let has_await = p.module.has_await;
    let main = Func {
        name: OnceCell::new(),
        kind: if opts.module { FuncKind::Module } else if opts.eval { FuncKind::Eval } else { FuncKind::Script },
        is_async: opts.module && has_await,
        is_gen: false,
        strict,
        params: Vec::new(),
        rest: None,
        length: 0,
        scope: 0,
        body_scope: 0,
        body,
        value: None,
        start: 0,
        end,
    };
    Ok(Program { source, scopes: p.scopes, main: Some(Rc::new(main)), outer: opts.outer, module: p.module })
}

impl<'a> Parser<'a> {
    // Tokens.

    fn advance(&mut self) -> P<()> {
        self.prev_end = self.tok.end;
        self.tok = self.lex.next(self.core)?;
        Ok(())
    }
    #[inline]
    fn is(&self, t: T) -> bool {
        self.tok.t == t
    }
    fn eat(&mut self, t: T) -> P<bool> {
        if self.tok.t == t {
            self.advance()?;
            return Ok(true);
        }
        Ok(false)
    }
    fn expect(&mut self, t: T) -> P<()> {
        if self.tok.t != t {
            return self.unexpected();
        }
        self.advance()
    }
    fn unexpected<X>(&self) -> P<X> {
        let what = match self.tok.t {
            T::End => "Unexpected end of input".to_string(),
            T::Num | T::Big => "Unexpected number".to_string(),
            T::Str => "Unexpected string".to_string(),
            T::Name if self.tok.name.0 < FREE_WORDS.0 => {
                if self.tok.name.0 >= STRICT_WORDS.0 { "Unexpected strict mode reserved word".to_string() } else { format!("Unexpected token '{}'", self.core.text_of(self.tok.name)) }
            }
            T::Name => format!("Unexpected identifier '{}'", self.core.text_of(self.tok.name)),
            _ => {
                let s: String = char::decode_utf16(self.lex.src.text[self.tok.start as usize..self.tok.end as usize].iter().copied()).map(|c| c.unwrap_or('?')).collect();
                format!("Unexpected token '{s}'")
            }
        };
        fail(what, self.tok.start)
    }
    /// Is this keyword next?
    #[inline]
    fn kw(&self, k: Key) -> bool {
        self.tok.t == T::Name && self.tok.name == k && !self.tok.escaped
    }
    fn eat_kw(&mut self, k: Key) -> P<bool> {
        if self.kw(k) {
            self.advance()?;
            return Ok(true);
        }
        Ok(false)
    }
    fn expect_kw(&mut self, k: Key) -> P<()> {
        if !self.eat_kw(k)? { self.unexpected() } else { Ok(()) }
    }
    fn semicolon(&mut self) -> P<()> {
        if self.eat(T::Semi)? || self.is(T::RBrace) || self.is(T::End) || self.tok.nl { Ok(()) } else { self.unexpected() }
    }
    /// The token after this one.
    fn peek(&mut self) -> P<Token> {
        let at = self.lex.at;
        let octal = self.lex.octal;
        let t = self.lex.next(self.core);
        self.lex.at = at;
        self.lex.octal = octal;
        t
    }
    fn strict(&self) -> bool {
        self.lex.strict
    }

    /// Whether a name may be used for a variable here.
    fn check_name(&self, name: Key, pos: Pos) -> P<()> {
        let bad = name.0 < STRICT_WORDS.0
            || (name.0 < FREE_WORDS.0 && (self.strict() || (name == a::YIELD && self.ctx.is_gen)))
            || (name == a::YIELD && self.ctx.is_gen)
            || (name == a::AWAIT && (self.ctx.is_async || self.is_module || self.ctx.static_block));
        if bad {
            return fail(format!("Unexpected reserved word '{}'", self.core.text_of(name)), pos);
        }
        Ok(())
    }
    /// The same for a name that is declared or assigned to.
    fn check_target(&self, name: Key, pos: Pos) -> P<()> {
        if self.strict() && (name == a::EVAL || name == a::ARGUMENTS) {
            return fail("Unexpected eval or arguments in strict mode", pos);
        }
        Ok(())
    }
    fn binding_name(&mut self) -> P<(Key, Pos)> {
        if !self.is(T::Name) {
            return self.unexpected();
        }
        let (n, p) = (self.tok.name, self.tok.start);
        self.check_name(n, p)?;
        self.check_target(n, p)?;
        self.advance()?;
        Ok((n, p))
    }

    // Scopes.

    fn enter(&mut self, kind: ScopeKind) -> ScopeId {
        let id = self.scopes.len() as ScopeId;
        let strict = self.lex.strict;
        self.scopes.push(Scope { parent: Some(self.scope), kind, vars: Vec::new(), map: QuickMap::default(), cells: 0, eval: false, strict, writes: false, funcs: Vec::new(), lifted: Vec::new() });
        self.scope = id;
        id
    }
    fn leave(&mut self) {
        self.scope = self.scopes[self.scope as usize].parent.unwrap_or(0);
    }
    fn add_var(&mut self, scope: ScopeId, name: Key, kind: Kind, pos: Pos) {
        let s = &mut self.scopes[scope as usize];
        let i = s.vars.len() as u32;
        s.vars.push(Decl { name, kind, pos, slot: None, early: false });
        s.map.insert(name, i);
    }
    /// The scope that `var` declares in.
    fn var_scope(&self, mut s: ScopeId) -> ScopeId {
        loop {
            let sc = &self.scopes[s as usize];
            if sc.is_func() || sc.kind == ScopeKind::Body {
                return s;
            }
            s = sc.parent.unwrap_or(0);
        }
    }
    fn taken<X>(&self, name: Key, pos: Pos) -> P<X> {
        fail(format!("Identifier '{}' has already been declared", self.core.text_of(name)), pos)
    }
    fn declare(&mut self, name: Key, kind: Kind, pos: Pos) -> P<()> {
        match kind {
            Kind::Var => {
                let to = self.var_scope(self.scope);
                let mut s = self.scope;
                loop {
                    let sc = &self.scopes[s as usize];
                    if let Some(&i) = sc.map.get(&name) {
                        let k = sc.vars[i as usize].kind;
                        let func_block = k == Kind::Func && s != to;
                        if k.lexical() || func_block {
                            return self.taken(name, pos);
                        }
                    }
                    if s == to {
                        break;
                    }
                    let up = sc.parent.unwrap_or(0);
                    let lifted = &mut self.scopes[s as usize].lifted;
                    if !lifted.contains(&name) {
                        lifted.push(name);
                    }
                    s = up;
                }
                if !self.scopes[to as usize].map.contains_key(&name) {
                    self.add_var(to, name, Kind::Var, pos);
                }
            }
            Kind::Param => {
                if !self.scopes[self.scope as usize].map.contains_key(&name) {
                    self.add_var(self.scope, name, kind, pos);
                }
            }
            Kind::Func => {
                let s = self.scope;
                let top = s == self.var_scope(s);
                if let Some(&i) = self.scopes[s as usize].map.get(&name) {
                    let old = self.scopes[s as usize].vars[i as usize].kind;
                    if top {
                        if old.lexical() || old == Kind::Import {
                            return self.taken(name, pos);
                        }
                        if old == Kind::Var {
                            self.scopes[s as usize].vars[i as usize].kind = Kind::Func;
                        }
                    } else if old != Kind::Func || self.strict() {
                        return self.taken(name, pos);
                    }
                    return Ok(());
                }
                if !top && self.scopes[s as usize].lifted.contains(&name) {
                    return self.taken(name, pos);
                }
                self.add_var(s, name, kind, pos);
            }
            _ => {
                let s = self.scope;
                if self.scopes[s as usize].map.contains_key(&name) || self.scopes[s as usize].lifted.contains(&name) {
                    return self.taken(name, pos);
                }
                // A body in a scope of its own must not hide its parameters with `let`.
                if kind.lexical() && self.scopes[s as usize].kind == ScopeKind::Body {
                    let p = self.scopes[s as usize].parent.unwrap_or(0) as usize;
                    if self.scopes[p].map.get(&name).is_some_and(|&i| self.scopes[p].vars[i as usize].kind == Kind::Param) {
                        return self.taken(name, pos);
                    }
                }
                if kind.lexical() && name == a::LET {
                    return fail("let is disallowed as a lexically bound name", pos);
                }
                self.add_var(s, name, kind, pos);
            }
        }
        Ok(())
    }
    fn use_name(&mut self, name: Key, pos: Pos) {
        self.refs.push((self.scope, name, pos));
    }
    /// A variable that scripts cannot name.
    fn temp(&mut self, scope: ScopeId) -> Key {
        self.temps += 1;
        let name = self.core.intern_str(&format!("%{}", self.temps));
        self.add_var(scope, name, Kind::Var, 0);
        name
    }

    /// Give a variable a slot in the cell of its scope.
    fn cell(&mut self, scope: ScopeId, name: Key) {
        let s = &mut self.scopes[scope as usize];
        let Some(&i) = s.map.get(&name) else { return };
        let d = &mut s.vars[i as usize];
        if d.slot.is_none() {
            d.slot = Some(s.cells);
            s.cells += 1;
        }
    }

    /// Find what every name used means, and so which variables inner functions use.
    fn resolve(&mut self) -> P<()> {
        let evals: Vec<ScopeId> = (0..self.scopes.len() as u32).filter(|&i| self.scopes[i as usize].eval).collect();
        for &e in &evals {
            if !self.scopes[e as usize].strict {
                // The eval may declare variables in the function: they go into an object of their own.
                let v = self.var_scope(e);
                if !matches!(self.scopes[v as usize].kind, ScopeKind::Script | ScopeKind::Module | ScopeKind::Eval) && !self.scopes[v as usize].map.contains_key(&a::WITH_OBJ) {
                    self.add_var(v, a::WITH_OBJ, Kind::Pseudo, 0);
                }
            }
            for name in [a::THIS, a::ARGUMENTS, a::NEW_TARGET] {
                self.refs.push((e, name, u32::MAX));
            }
        }
        for (from, name, pos) in std::mem::take(&mut self.refs) {
            let mut s = from;
            let mut crossed = false;
            loop {
                let sc = &mut self.scopes[s as usize];
                if let Some(&i) = sc.map.get(&name) {
                    let switch = sc.kind == ScopeKind::Switch;
                    let d = &mut sc.vars[i as usize];
                    if (d.kind.lexical()) && (crossed || switch || pos < d.pos) {
                        d.early = true;
                    }
                    if d.kind == Kind::Param && pos < d.pos {
                        d.early = true;
                    }
                    if crossed {
                        self.cell(s, name);
                    }
                    break;
                }
                if sc.kind == ScopeKind::Func && matches!(name, a::THIS | a::ARGUMENTS | a::NEW_TARGET | a::HOME | a::CALLEE) {
                    self.add_var(s, name, Kind::Pseudo, 0);
                    if crossed {
                        self.cell(s, name);
                    }
                    break;
                }
                let sc = &self.scopes[s as usize];
                if crossed && sc.map.contains_key(&a::WITH_OBJ) {
                    self.cell(s, a::WITH_OBJ);
                }
                let sc = &self.scopes[s as usize];
                crossed |= sc.is_func();
                match sc.parent {
                    Some(p) => s = p,
                    None => {
                        let text = self.core.text_of(name);
                        if text.starts_with('#') && !self.outer_has(name) {
                            return fail(format!("Private field '{text}' must be declared in an enclosing class"), pos);
                        }
                        break;
                    }
                }
            }
        }
        for (from, name) in std::mem::take(&mut self.writes) {
            let mut s = Some(from);
            while let Some(i) = s.filter(|&i| (i as usize) < self.scopes.len()) {
                let sc = &mut self.scopes[i as usize];
                if let Some(&d) = sc.map.get(&name) {
                    sc.writes |= sc.vars[d as usize].kind == Kind::Param || name == a::ARGUMENTS;
                    break;
                }
                s = sc.parent;
            }
        }
        for i in 0..self.scopes.len() {
            let sc = &self.scopes[i];
            if sc.writes && !sc.strict && sc.map.contains_key(&a::ARGUMENTS) {
                // `arguments` and the parameters are the same variables: both look in the cell.
                for v in 0..sc.vars.len() {
                    let d = &self.scopes[i].vars[v];
                    if d.kind == Kind::Param {
                        let name = d.name;
                        self.cell(i as ScopeId, name);
                    }
                }
            }
        }
        for e in evals {
            let mut s = Some(e);
            while let Some(i) = s {
                for v in 0..self.scopes[i as usize].vars.len() {
                    let d = &mut self.scopes[i as usize].vars[v];
                    d.early |= d.kind.lexical();
                    let name = d.name;
                    self.cell(i, name);
                }
                s = self.scopes[i as usize].parent;
            }
        }
        Ok(())
    }
    fn outer_has(&self, name: Key) -> bool {
        let mut at = self.outer.clone();
        while let Some((p, s)) = at {
            let mut s = Some(s);
            while let Some(i) = s {
                if p.scopes[i as usize].map.contains_key(&name) {
                    return true;
                }
                s = p.scopes[i as usize].parent;
            }
            at = p.outer.clone();
        }
        false
    }

    /// Try something that may turn out not to be there, and go back if it is not.
    fn attempt<X>(&mut self, f: impl FnOnce(&mut Self) -> P<X>) -> Option<X> {
        let (at, tok, prev, scopes, refs, scope) = (self.lex.at, self.tok, self.prev_end, self.scopes.len(), self.refs.len(), self.scope);
        let (writes, depth) = (self.writes.len(), self.depth);
        let (strict, octal, ctx, cover, paren, evald) = (self.lex.strict, self.lex.octal, self.ctx.clone(), self.cover, self.paren_end, self.scopes[self.scope as usize].eval);
        match f(self) {
            Ok(x) => Some(x),
            Err(_) => {
                self.lex.at = at;
                self.tok = tok;
                self.prev_end = prev;
                self.scopes.truncate(scopes);
                self.refs.truncate(refs);
                self.writes.truncate(writes);
                self.depth = depth;
                self.scope = scope;
                self.lex.strict = strict;
                self.lex.octal = octal;
                self.ctx = ctx;
                self.cover = cover;
                self.paren_end = paren;
                self.scopes[scope as usize].eval = evald;
                None
            }
        }
    }

    fn deeper(&mut self) -> P<()> {
        self.depth += 1;
        if self.depth > 1200 { fail("Maximum nesting of source exceeded", self.tok.start) } else { Ok(()) }
    }

    // Statements.

    /// Statements up to a closing token, with directives at the start.
    fn body_statements(&mut self, end: T, simple: bool) -> P<Vec<Stmt>> {
        let mut out = Vec::new();
        let mut directives = true;
        let mut octal = None;
        while !self.is(end) {
            if directives {
                if self.is(T::Str) {
                    let (t, raw) = (self.tok, (self.tok.end - self.tok.start) as usize);
                    let next = self.peek()?;
                    let alone = matches!(next.t, T::Semi | T::RBrace | T::End) || (next.nl && !matches!(next.t, T::Dot | T::LParen | T::LBrack | T::Comma | T::Quest | T::Template | T::Plus | T::Minus | T::Star | T::Slash | T::Percent | T::EqEq | T::EqEqEq | T::NotEq | T::NotEqEq | T::AndAnd | T::OrOr | T::Lt | T::Gt | T::Assign | T::QuestDot) && !(next.t == T::Name && matches!(next.name, a::IN | a::INSTANCEOF)));
                    if self.lex.octal.is_some_and(|o| o >= t.start) {
                        octal = self.lex.octal;
                    }
                    if !alone {
                        directives = false;
                    } else if t.name == a::USE_STRICT && !t.escaped && raw == 12 {
                        if !simple {
                            return fail("Illegal 'use strict' directive in function with non-simple parameter list", t.start);
                        }
                        self.lex.strict = true;
                        let s = self.scope as usize;
                        self.scopes[s].strict = true;
                        if let Some(o) = octal {
                            return fail("Octal escape sequences are not allowed in strict mode.", o);
                        }
                    }
                } else {
                    directives = false;
                }
            }
            out.push(self.statement_item()?);
        }
        Ok(out)
    }

    /// A statement or a declaration.
    fn statement_item(&mut self) -> P<Stmt> {
        if self.is(T::Name) && !self.tok.escaped {
            let word = self.tok.name;
            match word {
                a::FUNCTION => return self.function_declaration(false),
                a::CLASS => {
                    let start = self.tok.start;
                    self.advance()?;
                    let (name, pos) = self.binding_name()?;
                    self.declare(name, Kind::Class, pos)?;
                    let c = self.class(Some(name), start)?;
                    // Until here it does not exist.
                    self.settle(name);
                    return Ok(Stmt::Class(Box::new(c)));
                }
                a::CONST => {
                    let s = self.variables(VarKind::Const, true)?;
                    self.semicolon()?;
                    return Ok(s);
                }
                a::LET => {
                    let n = self.peek()?;
                    if (n.t == T::Name && (n.name.0 >= STRICT_WORDS.0 || n.escaped || !matches!(n.name, a::IN | a::INSTANCEOF))) || matches!(n.t, T::LBrack | T::LBrace) {
                        let s = self.variables(VarKind::Let, true)?;
                        self.semicolon()?;
                        return Ok(s);
                    }
                }
                a::ASYNC => {
                    let n = self.peek()?;
                    if n.t == T::Name && n.name == a::FUNCTION && !n.nl && !n.escaped {
                        return self.function_declaration(false);
                    }
                }
                a::IMPORT if self.is_module || !matches!(self.peek()?.t, T::LParen | T::Dot) => {
                    if !matches!(self.peek()?.t, T::LParen | T::Dot) {
                        if !self.is_module || self.scope != 0 {
                            return fail("Cannot use import statement outside a module", self.tok.start);
                        }
                        return self.import();
                    }
                }
                a::EXPORT => {
                    if !self.is_module || self.scope != 0 {
                        return self.unexpected();
                    }
                    return self.export();
                }
                _ => {}
            }
        }
        self.statement()
    }

    /// A lexical declaration is complete here: uses of the name before this are too early.
    fn settle(&mut self, name: Key) {
        let end = self.prev_end;
        let s = &mut self.scopes[self.scope as usize];
        if let Some(&i) = s.map.get(&name) {
            s.vars[i as usize].pos = end;
        }
    }

    fn function_declaration(&mut self, lone: bool) -> P<Stmt> {
        let start = self.tok.start;
        let is_async = self.eat_kw(a::ASYNC)?;
        self.expect_kw(a::FUNCTION)?;
        let is_gen = self.eat(T::Star)?;
        if lone && (is_async || is_gen) {
            return fail("Generators and async functions can only be declared at the top level or inside a block.", start);
        }
        let (name, pos) = self.binding_name()?;
        self.declare_function(name, pos, is_async, is_gen, start)
    }

    fn declare_function(&mut self, name: Key, pos: Pos, is_async: bool, is_gen: bool, start: Pos) -> P<Stmt> {
        let s = self.scope;
        let top = s == self.var_scope(s);
        self.declare(name, Kind::Func, pos)?;
        let f = Rc::new(self.function(FuncKind::Normal, is_async, is_gen, start, Some(name))?);
        // In sloppy code, a function in a block is also a variable of the function around it,
        // unless that would clash with a `let` on the way.
        let mut copy = false;
        if !top && !self.strict() && !is_async && !is_gen {
            let to = self.var_scope(s);
            let mut at = self.scopes[s as usize].parent.unwrap_or(0);
            copy = true;
            loop {
                let sc = &self.scopes[at as usize];
                if let Some(&i) = sc.map.get(&name) {
                    let k = sc.vars[i as usize].kind;
                    if k.lexical() || k == Kind::Import || (at != to && k == Kind::Func) {
                        copy = false;
                    }
                }
                if at == to || !copy {
                    break;
                }
                at = sc.parent.unwrap_or(0);
            }
            if copy {
                if self.scopes[to as usize].kind == ScopeKind::Body {
                    let p = self.scopes[to as usize].parent.unwrap_or(0) as usize;
                    copy = !self.scopes[p].map.get(&name).is_some_and(|&i| self.scopes[p].vars[i as usize].kind == Kind::Param);
                }
                if copy && !self.scopes[to as usize].map.contains_key(&name) {
                    self.add_var(to, name, Kind::Var, pos);
                } else if self.scopes[to as usize].map.get(&name).is_some_and(|&i| self.scopes[to as usize].vars[i as usize].kind == Kind::Param) {
                    copy = false;
                }
            }
        }
        self.scopes[s as usize].funcs.push(f.clone());
        Ok(Stmt::Func(f, copy))
    }

    fn block(&mut self) -> P<Block> {
        self.expect(T::LBrace)?;
        let scope = self.enter(ScopeKind::Block);
        let body = self.block_rest()?;
        self.leave();
        Ok(Block { scope, body })
    }
    fn block_rest(&mut self) -> P<Vec<Stmt>> {
        let mut body = Vec::new();
        while !self.is(T::RBrace) {
            body.push(self.statement_item()?);
        }
        self.advance()?;
        Ok(body)
    }

    fn statement(&mut self) -> P<Stmt> {
        self.deeper()?;
        let s = self.statement_inner();
        self.depth -= 1;
        s
    }

    /// The one statement that a loop or `if` governs.
    fn sub_statement(&mut self) -> P<Stmt> {
        if self.kw(a::CLASS) || self.kw(a::FUNCTION) || self.kw(a::CONST) || (self.kw(a::LET) && self.peek()?.t == T::LBrack) {
            return self.unexpected();
        }
        if self.kw(a::ASYNC) {
            let n = self.peek()?;
            if n.t == T::Name && n.name == a::FUNCTION && !n.nl {
                return self.unexpected();
            }
        }
        self.statement()
    }
    fn loop_body(&mut self) -> P<Box<Stmt>> {
        self.ctx.loops += 1;
        self.ctx.breaks += 1;
        let b = self.sub_statement()?;
        self.ctx.loops -= 1;
        self.ctx.breaks -= 1;
        Ok(Box::new(b))
    }
    fn if_branch(&mut self) -> P<Box<Stmt>> {
        if self.kw(a::FUNCTION) && !self.strict() {
            let scope = self.enter(ScopeKind::Block);
            let f = self.function_declaration(true)?;
            self.leave();
            return Ok(Box::new(Stmt::Block(Block { scope, body: vec![f] })));
        }
        Ok(Box::new(self.sub_statement()?))
    }
    fn parens(&mut self) -> P<Expr> {
        self.expect(T::LParen)?;
        let e = self.expression(true)?;
        self.expect(T::RParen)?;
        Ok(e)
    }

    fn statement_inner(&mut self) -> P<Stmt> {
        let start = self.tok.start;
        match self.tok.t {
            T::LBrace => return Ok(Stmt::Block(self.block()?)),
            T::Semi => {
                self.advance()?;
                return Ok(Stmt::Empty);
            }
            T::Name if !self.tok.escaped => match self.tok.name {
                a::VAR => {
                    let s = self.variables(VarKind::Var, true)?;
                    self.semicolon()?;
                    return Ok(s);
                }
                a::IF => {
                    self.advance()?;
                    let c = self.parens()?;
                    let yes = self.if_branch()?;
                    let no = if self.eat_kw(a::ELSE)? { Some(self.if_branch()?) } else { None };
                    return Ok(Stmt::If(c, yes, no));
                }
                a::FOR => return self.for_statement(),
                a::WHILE => {
                    self.advance()?;
                    let c = self.parens()?;
                    return Ok(Stmt::While(c, self.loop_body()?));
                }
                a::DO => {
                    self.advance()?;
                    let b = self.loop_body()?;
                    self.expect_kw(a::WHILE)?;
                    let c = self.parens()?;
                    self.eat(T::Semi)?;
                    return Ok(Stmt::DoWhile(b, c));
                }
                a::CONTINUE | a::BREAK => {
                    let brk = self.tok.name == a::BREAK;
                    self.advance()?;
                    let mut label = None;
                    if self.is(T::Name) && !self.tok.nl && (self.tok.name.0 >= STRICT_WORDS.0) {
                        let l = self.tok.name;
                        match self.ctx.labels.iter().find(|x| x.0 == l) {
                            Some(&(_, is_loop)) if brk || is_loop => {}
                            _ => return fail(format!("Undefined label '{}'", self.core.text_of(l)), self.tok.start),
                        }
                        self.advance()?;
                        label = Some(l);
                    } else if (if brk { self.ctx.breaks } else { self.ctx.loops }) == 0 {
                        return fail(if brk { "Illegal break statement" } else { "Illegal continue statement: no surrounding iteration statement" }, start);
                    }
                    self.semicolon()?;
                    return Ok(if brk { Stmt::Break(label) } else { Stmt::Continue(label) });
                }
                a::RETURN => {
                    if !self.ctx.returns {
                        return fail("Illegal return statement", start);
                    }
                    self.advance()?;
                    let e = if self.is(T::Semi) || self.is(T::RBrace) || self.is(T::End) || self.tok.nl { None } else { Some(self.expression(true)?) };
                    self.semicolon()?;
                    return Ok(Stmt::Return(e, start));
                }
                a::THROW => {
                    self.advance()?;
                    if self.tok.nl {
                        return fail("Illegal newline after throw", self.tok.start);
                    }
                    let e = self.expression(true)?;
                    self.semicolon()?;
                    return Ok(Stmt::Throw(e, start));
                }
                a::TRY => return self.try_statement(),
                a::SWITCH => return self.switch(),
                a::WITH => {
                    if self.strict() {
                        return fail("Strict mode code may not include a with statement", start);
                    }
                    self.advance()?;
                    let o = self.parens()?;
                    let scope = self.enter(ScopeKind::With);
                    self.add_var(scope, a::WITH_OBJ, Kind::Pseudo, 0);
                    let b = self.sub_statement()?;
                    self.leave();
                    return Ok(Stmt::With(o, scope, Box::new(b), start));
                }
                a::DEBUGGER => {
                    self.advance()?;
                    self.semicolon()?;
                    return Ok(Stmt::Empty);
                }
                a::FUNCTION | a::CLASS => return self.unexpected(),
                _ => {}
            },
            _ => {}
        }
        // A label?
        if self.is(T::Name) && self.tok.name.0 >= STRICT_WORDS.0 && self.peek()?.t == T::Colon {
            let mut names = Vec::new();
            while self.is(T::Name) && self.tok.name.0 >= STRICT_WORDS.0 && self.peek()?.t == T::Colon {
                let n = self.tok.name;
                self.check_name(n, self.tok.start)?;
                if names.contains(&n) || self.ctx.labels.iter().any(|l| l.0 == n) {
                    return fail(format!("Label '{}' has already been declared", self.core.text_of(n)), self.tok.start);
                }
                names.push(n);
                self.advance()?;
                self.advance()?;
            }
            let is_loop = self.kw(a::FOR) || self.kw(a::WHILE) || self.kw(a::DO);
            self.ctx.labels.extend(names.iter().map(|&n| (n, is_loop)));
            let s = if self.kw(a::FUNCTION) && !self.strict() { self.function_declaration(true)? } else { self.sub_statement()? };
            let keep = self.ctx.labels.len() - names.len();
            self.ctx.labels.truncate(keep);
            return Ok(Stmt::Labeled(names, Box::new(s)));
        }
        let e = self.expression(true)?;
        self.semicolon()?;
        Ok(Stmt::Expr(e))
    }

    /// `var`, `let` or `const` and what follows, without the semicolon.
    fn variables(&mut self, kind: VarKind, plain: bool) -> P<Stmt> {
        self.advance()?;
        let mut out = Vec::new();
        loop {
            let (pat, names) = self.binding(kind)?;
            let mut init = None;
            if self.eat(T::Assign)? {
                init = Some(self.assign(plain)?);
            } else if plain && (kind == VarKind::Const || !matches!(pat, Pat::Name(..))) {
                return fail("Missing initializer in declaration", self.tok.start);
            }
            if kind != VarKind::Var {
                names.into_iter().for_each(|n| self.settle(n));
            }
            out.push((pat, init));
            if !self.eat(T::Comma)? {
                return Ok(Stmt::Var(kind, out));
            }
        }
    }

    /// A name or pattern that is declared. Gives the names in it too.
    fn binding(&mut self, kind: VarKind) -> P<(Pat, Vec<Key>)> {
        let pat = self.binding_pattern()?;
        let mut names = Vec::new();
        names_of(&pat, &mut names);
        let k = match kind {
            VarKind::Var => Kind::Var,
            VarKind::Let => Kind::Let,
            VarKind::Const => Kind::Const,
        };
        for &(n, p) in &names {
            self.declare(n, k, p)?;
        }
        Ok((pat, names.into_iter().map(|n| n.0).collect()))
    }

    fn binding_pattern(&mut self) -> P<Pat> {
        let pos = self.tok.start;
        match self.tok.t {
            T::LBrack => {
                self.advance()?;
                let mut elems = Vec::new();
                loop {
                    if self.eat(T::RBrack)? {
                        return Ok(Pat::Array(elems, None, pos));
                    }
                    if self.eat(T::Comma)? {
                        elems.push(None);
                        continue;
                    }
                    if self.eat(T::Dots)? {
                        let rest = self.binding_pattern()?;
                        self.expect(T::RBrack)?;
                        return Ok(Pat::Array(elems, Some(Box::new(rest)), pos));
                    }
                    elems.push(Some(self.binding_elem()?));
                    if !self.is(T::RBrack) {
                        self.expect(T::Comma)?;
                    }
                }
            }
            T::LBrace => {
                self.advance()?;
                let mut props = Vec::new();
                loop {
                    if self.eat(T::RBrace)? {
                        return Ok(Pat::Object(props, None, pos));
                    }
                    if self.eat(T::Dots)? {
                        let (n, p) = self.binding_name()?;
                        self.expect(T::RBrace)?;
                        return Ok(Pat::Object(props, Some(Box::new(Pat::Name(n, p))), pos));
                    }
                    let t = self.tok;
                    let key = self.prop_key()?;
                    if self.eat(T::Colon)? {
                        props.push((key, self.binding_elem()?));
                    } else {
                        let PropKey::Name(n) = key else { return self.unexpected() };
                        if t.t != T::Name {
                            return self.unexpected();
                        }
                        self.check_name(n, t.start)?;
                        self.check_target(n, t.start)?;
                        let default = if self.eat(T::Assign)? { Some(self.assign(true)?) } else { None };
                        props.push((key, Elem { pat: Pat::Name(n, t.start), default, end: 0 }));
                    }
                    if !self.is(T::RBrace) {
                        self.expect(T::Comma)?;
                    }
                }
            }
            _ => {
                let (n, p) = self.binding_name()?;
                Ok(Pat::Name(n, p))
            }
        }
    }
    fn binding_elem(&mut self) -> P<Elem> {
        let pat = self.binding_pattern()?;
        let default = if self.eat(T::Assign)? { Some(self.assign(true)?) } else { None };
        Ok(Elem { pat, default, end: self.tok.start })
    }

    fn for_statement(&mut self) -> P<Stmt> {
        self.advance()?;
        let pos = self.tok.start;
        let wait = self.ctx.is_async && self.eat_kw(a::AWAIT)?;
        if wait && self.is_module && self.scope_is_top() {
            self.module.has_await = true;
        }
        self.expect(T::LParen)?;
        let scope = self.enter(ScopeKind::Block);
        let mut init = None;
        let kind = if self.kw(a::VAR) {
            Some(VarKind::Var)
        } else if self.kw(a::CONST) {
            Some(VarKind::Const)
        } else if self.kw(a::LET) && {
            let n = self.peek()?;
            matches!(n.t, T::LBrack | T::LBrace) || (n.t == T::Name && n.name != a::IN && n.name != a::OF) || (n.t == T::Name && n.name == a::OF && self.let_of()?)
        } {
            Some(VarKind::Let)
        } else {
            None
        };
        if let Some(k) = kind {
            let s = self.variables(k, false)?;
            let Stmt::Var(_, mut list) = s else { return self.unexpected() };
            let of = self.kw(a::OF);
            if list.len() == 1 && (of || self.kw(a::IN)) && !(wait && !of) {
                let (pat, init) = list.pop().unwrap();
                if init.is_some() && (of || k != VarKind::Var || self.strict() || !matches!(pat, Pat::Name(..))) {
                    return fail("for-in/of loop variable declaration may not have an initializer.", pos);
                }
                return self.for_each(scope, Some(k), pat, init, of, wait, pos);
            }
            for (pat, init) in &list {
                if init.is_none() && (k == VarKind::Const || !matches!(pat, Pat::Name(..))) {
                    return fail("Missing initializer in declaration", self.tok.start);
                }
            }
            init = Some(Box::new(Stmt::Var(k, list)));
        } else if !self.is(T::Semi) {
            let is_let = self.kw(a::LET);
            let is_async = self.kw(a::ASYNC) && !wait;
            let start = self.tok.start;
            let old = self.cover.take();
            let e = self.expression_in(false, false)?;
            let of = self.kw(a::OF);
            if (of || self.kw(a::IN)) && !(wait && !of) {
                if of && (is_let || (is_async && matches!(e, Expr::Var(..)))) {
                    return self.unexpected();
                }
                let pat = self.to_pattern(e, start)?;
                self.cover = old;
                return self.for_each(scope, None, pat, None, of, wait, pos);
            }
            self.no_cover()?;
            self.cover = old;
            init = Some(Box::new(Stmt::Expr(e)));
        }
        if wait {
            return self.unexpected();
        }
        self.expect(T::Semi)?;
        let test = if self.is(T::Semi) { None } else { Some(self.expression(true)?) };
        self.expect(T::Semi)?;
        let step = if self.is(T::RParen) { None } else { Some(self.expression(true)?) };
        self.expect(T::RParen)?;
        let body = self.loop_body()?;
        self.leave();
        Ok(Stmt::For { scope, init, test, step, body })
    }
    /// `for (let of ...`: is `of` the variable?
    fn let_of(&mut self) -> P<bool> {
        let (at, tok) = (self.lex.at, self.tok);
        self.lex.next(self.core)?;
        let n = self.lex.next(self.core)?;
        self.lex.at = at;
        self.tok = tok;
        Ok(matches!(n.t, T::Assign | T::Semi | T::Comma) || (n.t == T::Name && matches!(n.name, a::OF | a::IN)))
    }
    #[allow(clippy::too_many_arguments)]
    fn for_each(&mut self, scope: ScopeId, kind: Option<VarKind>, pat: Pat, init: Option<Expr>, is_of: bool, wait: bool, pos: Pos) -> P<Stmt> {
        self.advance()?;
        let of = if is_of { self.assign(true)? } else { self.expression(true)? };
        self.expect(T::RParen)?;
        // The expression is evaluated before the variables exist.
        let mut names = Vec::new();
        names_of(&pat, &mut names);
        if matches!(kind, Some(VarKind::Let | VarKind::Const)) {
            names.iter().for_each(|n| self.settle(n.0));
        }
        let body = self.loop_body()?;
        self.leave();
        Ok(if is_of { Stmt::ForOf { scope, kind, pat, of, body, wait, pos } } else { Stmt::ForIn { scope, kind, pat, init, of, body, pos } })
    }

    fn try_statement(&mut self) -> P<Stmt> {
        self.advance()?;
        let b = self.block()?;
        let mut catch = None;
        if self.eat_kw(a::CATCH)? {
            let scope = self.enter(ScopeKind::Block);
            let mut pat = None;
            if self.eat(T::LParen)? {
                let p = self.binding_pattern()?;
                let mut names = Vec::new();
                names_of(&p, &mut names);
                let simple = matches!(p, Pat::Name(..));
                for (n, pos) in names {
                    self.declare(n, if simple { Kind::Catch } else { Kind::Let }, pos)?;
                    let i = self.scopes[scope as usize].map[&n] as usize;
                    self.scopes[scope as usize].vars[i].pos = 0;
                }
                self.expect(T::RParen)?;
                pat = Some(p);
            }
            let body = self.block()?;
            for d in 0..self.scopes[body.scope as usize].vars.len() {
                let d = &self.scopes[body.scope as usize].vars[d];
                if self.scopes[scope as usize].map.contains_key(&d.name) && d.kind != Kind::Pseudo {
                    return self.taken(d.name, d.pos);
                }
            }
            self.leave();
            catch = Some((scope, pat, body));
        }
        let finally = if self.eat_kw(a::FINALLY)? { Some(self.block()?) } else { None };
        if catch.is_none() && finally.is_none() {
            return fail("Missing catch or finally after try", self.tok.start);
        }
        Ok(Stmt::Try(b, catch, finally))
    }

    fn switch(&mut self) -> P<Stmt> {
        self.advance()?;
        let v = self.parens()?;
        self.expect(T::LBrace)?;
        let scope = self.enter(ScopeKind::Switch);
        self.ctx.breaks += 1;
        let mut cases = Vec::new();
        let mut has_default = false;
        while !self.eat(T::RBrace)? {
            let test = if self.eat_kw(a::DEFAULT)? {
                if has_default {
                    return fail("More than one default clause in switch statement", self.tok.start);
                }
                has_default = true;
                None
            } else {
                self.expect_kw(a::CASE)?;
                Some(self.expression(true)?)
            };
            self.expect(T::Colon)?;
            let mut body = Vec::new();
            while !self.is(T::RBrace) && !self.kw(a::CASE) && !self.kw(a::DEFAULT) {
                body.push(self.statement_item()?);
            }
            cases.push((test, body));
        }
        self.ctx.breaks -= 1;
        self.leave();
        Ok(Stmt::Switch(v, scope, cases))
    }

    // Modules.

    fn module_name(&mut self) -> P<Key> {
        // Any string will do as a name, too.
        if !matches!(self.tok.t, T::Name | T::Str) {
            return self.unexpected();
        }
        let n = self.tok.name;
        self.advance()?;
        Ok(n)
    }
    fn request(&mut self) -> P<u32> {
        if !self.is(T::Str) {
            return self.unexpected();
        }
        let from = self.tok.name;
        self.advance()?;
        let mut json = false;
        if self.eat_kw(a::WITH)? {
            self.expect(T::LBrace)?;
            while !self.eat(T::RBrace)? {
                let start = self.tok.start;
                let key = self.module_name()?;
                self.expect(T::Colon)?;
                let value = self.tok.name;
                self.expect(T::Str)?;
                if self.core.text_of(key) != "type" || self.core.text_of(value) != "json" {
                    return fail("Import attribute is not supported", start);
                }
                json = true;
                if !self.is(T::RBrace) {
                    self.expect(T::Comma)?;
                }
            }
        }
        let list = &mut self.module.requests;
        Ok(match list.iter().position(|&r| r == (from, json)) {
            Some(i) => i as u32,
            None => {
                list.push((from, json));
                list.len() as u32 - 1
            }
        })
    }
    fn import(&mut self) -> P<Stmt> {
        self.advance()?;
        if self.is(T::Str) {
            self.request()?;
            self.semicolon()?;
            return Ok(Stmt::Empty);
        }
        let mut list: Vec<(Option<Key>, Key)> = Vec::new();
        let mut more = true;
        if self.is(T::Name) {
            let (n, p) = self.binding_name()?;
            self.declare(n, Kind::Import, p)?;
            list.push((Some(a::DEFAULT), n));
            more = self.eat(T::Comma)?;
        }
        if more && self.eat(T::Star)? {
            self.expect_kw(a::AS)?;
            let (n, p) = self.binding_name()?;
            self.declare(n, Kind::Import, p)?;
            list.push((None, n));
        } else if more {
            self.expect(T::LBrace)?;
            while !self.eat(T::RBrace)? {
                let t = self.tok;
                let what = self.module_name()?;
                let (n, p) = if self.eat_kw(a::AS)? {
                    self.binding_name()?
                } else {
                    if t.t != T::Name {
                        return self.unexpected();
                    }
                    self.check_name(what, t.start)?;
                    self.check_target(what, t.start)?;
                    (what, t.start)
                };
                self.declare(n, Kind::Import, p)?;
                list.push((Some(what), n));
                if !self.is(T::RBrace) {
                    self.expect(T::Comma)?;
                }
            }
        }
        self.expect_kw(a::FROM)?;
        let from = self.request()?;
        self.semicolon()?;
        self.module.imports.extend(list.into_iter().map(|(name, local)| ImportEntry { from, name, local }));
        Ok(Stmt::Empty)
    }
    fn export_name(&mut self, name: Key, pos: Pos) -> P<()> {
        if !self.exported.insert(name) {
            return fail(format!("Duplicate export of '{}'", self.core.text_of(name)), pos);
        }
        Ok(())
    }
    fn export_local(&mut self, name: Key, local: Key, pos: Pos) -> P<()> {
        self.export_name(name, pos)?;
        self.module.exports.push(ExportEntry::Local { name, local });
        self.local_exports.push((local, pos));
        Ok(())
    }
    fn export(&mut self) -> P<Stmt> {
        let start = self.tok.start;
        self.advance()?;
        if self.eat_kw(a::DEFAULT)? {
            let pos = self.tok.start;
            let next = self.peek()?;
            let is_func = self.kw(a::FUNCTION) || (self.kw(a::ASYNC) && next.t == T::Name && next.name == a::FUNCTION && !next.nl);
            if is_func || self.kw(a::CLASS) {
                let is_async = is_func && self.eat_kw(a::ASYNC)?;
                self.advance()?;
                let is_gen = is_func && self.eat(T::Star)?;
                let named = self.is(T::Name) && !self.kw(a::EXTENDS);
                let name = if named { self.binding_name()?.0 } else { a::STAR_DEFAULT };
                self.export_local(a::DEFAULT, name, pos)?;
                if is_func {
                    let s = self.declare_function(name, pos, is_async, is_gen, pos)?;
                    if let (false, Stmt::Func(f, _)) = (named, &s) {
                        let _ = f.name.set(a::DEFAULT);
                    }
                    return Ok(s);
                }
                self.declare(name, Kind::Class, pos)?;
                let c = self.class(Some(name), pos)?;
                self.settle(name);
                return Ok(Stmt::Class(Box::new(c)));
            }
            self.export_local(a::DEFAULT, a::STAR_DEFAULT, pos)?;
            self.declare(a::STAR_DEFAULT, Kind::Const, pos)?;
            let e = self.assign(true)?;
            self.settle(a::STAR_DEFAULT);
            self.semicolon()?;
            return Ok(Stmt::Var(VarKind::Const, vec![(Pat::Name(a::STAR_DEFAULT, pos), Some(e))]));
        }
        if self.eat(T::Star)? {
            let name = if self.eat_kw(a::AS)? { Some(self.module_name()?) } else { None };
            self.expect_kw(a::FROM)?;
            let from = self.request()?;
            self.semicolon()?;
            match name {
                Some(name) => {
                    self.export_name(name, start)?;
                    self.module.exports.push(ExportEntry::From { name, from, what: None });
                }
                None => self.module.exports.push(ExportEntry::Star(from)),
            }
            return Ok(Stmt::Empty);
        }
        if self.eat(T::LBrace)? {
            let mut list = Vec::new();
            while !self.eat(T::RBrace)? {
                let t = self.tok;
                let local = self.module_name()?;
                let name = if self.eat_kw(a::AS)? { self.module_name()? } else { local };
                list.push((local, name, t));
                if !self.is(T::RBrace) {
                    self.expect(T::Comma)?;
                }
            }
            let from = if self.eat_kw(a::FROM)? { Some(self.request()?) } else { None };
            self.semicolon()?;
            for (local, name, t) in list {
                match from {
                    Some(from) => {
                        self.export_name(name, t.start)?;
                        self.module.exports.push(ExportEntry::From { name, from, what: Some(local) });
                    }
                    None => {
                        if t.t != T::Name {
                            return fail("Unexpected string", t.start);
                        }
                        self.check_name(local, t.start)?;
                        self.export_local(name, local, t.start)?;
                    }
                }
            }
            return Ok(Stmt::Empty);
        }
        let pos = self.tok.start;
        let s = self.statement_item()?;
        let mut names = Vec::new();
        match &s {
            Stmt::Var(_, list) => list.iter().for_each(|(p, _)| names_of(p, &mut names)),
            Stmt::Func(f, _) => names.push((*f.name.get().unwrap_or(&Key::NONE), pos)),
            Stmt::Class(c) => names.push((c.name.unwrap_or(Key::NONE), pos)),
            _ => return fail("Unexpected token after export", pos),
        }
        for (n, p) in names {
            self.export_local(n, n, p)?;
        }
        Ok(s)
    }

    // Functions and classes.

    /// Everything of a function from its parameters on.
    fn function(&mut self, kind: FuncKind, is_async: bool, is_gen: bool, start: Pos, name: Option<Key>) -> P<Func> {
        self.deeper()?;
        let scope = self.enter(ScopeKind::Func);
        let old = std::mem::take(&mut self.ctx);
        let method = matches!(kind, FuncKind::Method | FuncKind::Accessor | FuncKind::Ctor | FuncKind::DerivedCtor);
        self.ctx = Ctx { is_async, is_gen, returns: true, super_prop: method, super_call: kind == FuncKind::DerivedCtor, new_target: true, ..Ctx::default() };
        if kind == FuncKind::DerivedCtor {
            // Tells that `this` may be missing, even where `super` is never called.
            self.refs.push((scope, a::CALLEE, 0));
        }
        self.expect(T::LParen)?;
        self.ctx.params = true;
        let (params, rest) = self.params(T::RParen)?;
        self.ctx.params = false;
        self.expect(T::RParen)?;
        let f = self.function_rest(kind, is_async, is_gen, start, scope, params, rest, false)?;
        if let Some(n) = name {
            let _ = f.name.set(n);
        }
        self.ctx = old;
        self.depth -= 1;
        Ok(f)
    }

    fn params(&mut self, end: T) -> P<(Vec<Elem>, Option<Pat>)> {
        let mut params = Vec::new();
        while !self.is(end) {
            if self.eat(T::Dots)? {
                let rest = self.binding_pattern()?;
                if !self.is(end) {
                    return fail("Rest parameter must be last formal parameter", self.tok.start);
                }
                return Ok((params, Some(rest)));
            }
            params.push(self.binding_elem()?);
            if !self.is(end) {
                self.expect(T::Comma)?;
            }
        }
        Ok((params, None))
    }

    /// The body of a function whose parameters were read. An arrow function may be an expression.
    #[allow(clippy::too_many_arguments)]
    fn function_rest(&mut self, kind: FuncKind, is_async: bool, is_gen: bool, start: Pos, scope: ScopeId, params: Vec<Elem>, rest: Option<Pat>, no_in: bool) -> P<Func> {
        let simple = rest.is_none() && params.iter().all(|p| p.default.is_none() && matches!(p.pat, Pat::Name(..)));
        let mut names = Vec::new();
        params.iter().for_each(|p| names_of(&p.pat, &mut names));
        if let Some(r) = &rest {
            names_of(r, &mut names);
        }
        let mut seen = QuickSet::default();
        let twice = names.iter().find(|n| !seen.insert(n.0)).copied();
        let refs = self.refs.len();
        for &(n, p) in &names {
            self.declare(n, Kind::Param, p)?;
        }
        debug_assert_eq!(refs, self.refs.len());
        // A parameter is not usable before its own default is known.
        let mut mine = Vec::new();
        for e in &params {
            mine.clear();
            names_of(&e.pat, &mut mine);
            let s = &mut self.scopes[scope as usize];
            for (n, _) in &mine {
                let i = s.map[n] as usize;
                s.vars[i].pos = e.end;
            }
        }
        let has_expr = params.iter().any(|p| p.default.is_some() || !matches!(p.pat, Pat::Name(..))) || matches!(rest, Some(Pat::Array(..) | Pat::Object(..)));
        let body_scope = if has_expr { self.enter(ScopeKind::Body) } else { scope };
        let was_strict = self.lex.strict;
        let mut value = None;
        let mut body = Vec::new();
        if kind == FuncKind::Arrow && !self.is(T::LBrace) {
            self.ctx.returns = false;
            value = Some(self.assign(!no_in)?);
        } else {
            if !self.is(T::LBrace) {
                return self.unexpected();
            }
            self.lex.octal = None;
            self.advance()?;
            body = self.body_statements(T::RBrace, simple)?;
        }
        let strict = self.lex.strict;
        if let Some((_, p)) = twice {
            if strict || !simple || kind == FuncKind::Arrow || kind == FuncKind::Method {
                return fail("Duplicate parameter name not allowed in this context", p);
            }
        }
        if strict && !was_strict {
            for &(n, p) in &names {
                self.check_name(n, p)?;
                self.check_target(n, p)?;
            }
            self.scopes[scope as usize].strict = true;
        }
        if has_expr {
            self.leave();
        }
        self.scope = self.scopes[scope as usize].parent.unwrap_or(0);
        // What follows the brace is read by the rules outside.
        self.lex.strict = was_strict;
        let end = if value.is_some() { self.prev_end } else { self.tok.end };
        if value.is_none() {
            self.advance()?;
        }
        let length = params.iter().position(|p| p.default.is_some()).unwrap_or(params.len()) as u32;
        Ok(Func { name: OnceCell::new(), kind, is_async, is_gen, strict, params, rest, length, scope, body_scope, body, value, start, end })
    }

    /// An arrow function, if one starts here. `is_async`: after `async`.
    fn arrow(&mut self, is_async: bool, no_in: bool, start: Pos) -> P<Option<Expr>> {
        let old = self.ctx.clone();
        // One name needs no parentheses.
        let scope;
        let (params, rest);
        if self.is(T::Name) {
            let n = self.peek()?;
            if n.t != T::Arrow || n.nl {
                return Ok(None);
            }
            scope = self.enter(ScopeKind::Arrow);
            self.ctx.is_async |= is_async;
            let (name, pos) = self.binding_name()?;
            params = vec![Elem { pat: Pat::Name(name, pos), default: None, end: 0 }];
            rest = None;
        } else {
            let n = self.peek()?;
            if !matches!(n.t, T::Name | T::LBrace | T::LBrack | T::RParen | T::Dots) {
                return Ok(None);
            }
            // What is in parentheses may hold more of them: each is tried only once.
            let at = self.tok.start;
            if self.not_arrows.contains(&at) {
                return Ok(None);
            }
            let found = self.attempt(|p| {
                let scope = p.enter(ScopeKind::Arrow);
                p.ctx.is_async = is_async;
                p.ctx.is_gen = false;
                p.ctx.params = true;
                p.advance()?;
                let (params, rest) = p.params(T::RParen)?;
                p.expect(T::RParen)?;
                if !p.is(T::Arrow) || p.tok.nl {
                    return p.unexpected();
                }
                Ok((scope, params, rest))
            });
            match found {
                Some(f) => (scope, params, rest) = f,
                None => {
                    self.not_arrows.insert(at);
                    return Ok(None);
                }
            }
        }
        self.deeper()?;
        self.expect(T::Arrow)?;
        self.ctx = Ctx { is_async, is_gen: false, returns: true, labels: Vec::new(), loops: 0, breaks: 0, static_block: false, params: false, ..old.clone() };
        let f = self.function_rest(FuncKind::Arrow, is_async, false, start, scope, params, rest, no_in)?;
        self.ctx = old;
        self.depth -= 1;
        Ok(Some(Expr::Func(Rc::new(f))))
    }

    fn class(&mut self, name: Option<Key>, start: Pos) -> P<ClassDef> {
        self.deeper()?;
        // All of a class is strict.
        let was = std::mem::replace(&mut self.lex.strict, true);
        let scope = self.enter(ScopeKind::Class);
        if let Some(n) = name.filter(|&n| n != a::STAR_DEFAULT) {
            self.add_var(scope, n, Kind::Const, u32::MAX);
        }
        let parent = if self.eat_kw(a::EXTENDS)? { Some(self.left_hand_side()?) } else { None };
        if !self.is(T::LBrace) {
            return self.unexpected();
        }
        self.advance()?;
        let mut class = ClassDef { name, scope, parent, ctor: None, members: Vec::new(), init: None, fixed_init: None, start, end: 0 };
        // The functions that set up fields: of objects, and of the class itself.
        let mut inits: [Option<(ScopeId, Vec<Stmt>)>; 2] = [None, None];
        let mut private_methods = Vec::new();
        let mut private: QuickMap<Key, (MemberKind, bool, bool)> = QuickMap::default();
        while !self.is(T::RBrace) {
            if self.eat(T::Semi)? {
                continue;
            }
            self.member(&mut class, &mut inits, &mut private_methods, &mut private)?;
        }
        class.end = self.tok.end;
        // As text, the constructor is the class.
        if let Some(f) = class.ctor.as_mut().and_then(Rc::get_mut) {
            (f.start, f.end) = (class.start, class.end);
        }
        for (i, slot) in inits.into_iter().enumerate() {
            let mine: Vec<Stmt> = private_methods.extract_if(.., |m: &mut (bool, Stmt)| m.0 == (i == 1)).map(|m| m.1).collect();
            let (s, stmts) = match slot {
                Some(x) => x,
                None if mine.is_empty() => continue,
                None => (self.init_scope(scope), Vec::new()),
            };
            for m in &mine {
                if let Stmt::PrivateMember(_, name, var) = m {
                    self.refs.push((s, *name, u32::MAX));
                    self.refs.push((s, *var, u32::MAX));
                }
            }
            self.refs.push((s, a::THIS, 0));
            let body = mine.into_iter().chain(stmts).collect();
            let f = Func {
                name: OnceCell::new(),
                kind: FuncKind::Field,
                is_async: false,
                is_gen: false,
                strict: true,
                params: Vec::new(),
                rest: None,
                length: 0,
                scope: s,
                body_scope: s,
                body,
                value: None,
                start,
                end: class.end,
            };
            *(if i == 0 { &mut class.init } else { &mut class.fixed_init }) = Some(Rc::new(f));
        }
        self.leave();
        self.lex.strict = was;
        self.advance()?;
        self.depth -= 1;
        Ok(class)
    }

    fn init_scope(&mut self, class: ScopeId) -> ScopeId {
        let old = std::mem::replace(&mut self.scope, class);
        let s = self.enter(ScopeKind::Func);
        self.add_var(s, a::FIELDS, Kind::Pseudo, 0);
        self.scope = old;
        s
    }

    fn member(&mut self, class: &mut ClassDef, inits: &mut [Option<(ScopeId, Vec<Stmt>)>; 2], private_methods: &mut Vec<(bool, Stmt)>, private: &mut QuickMap<Key, (MemberKind, bool, bool)>) -> P<()> {
        let start = self.tok.start;
        let mut fixed = false;
        // `static`, `async`, `get` and `set` may be names, too.
        let ends = |t: T| matches!(t, T::LParen | T::Assign | T::Semi | T::RBrace | T::End);
        if self.kw(a::STATIC) && !ends(self.peek()?.t) {
            fixed = true;
            self.advance()?;
            if self.is(T::LBrace) {
                return self.static_block(class.scope, inits);
            }
        }
        let (mut is_async, mut is_gen, mut kind) = (false, false, MemberKind::Method);
        if self.kw(a::ASYNC) {
            let n = self.peek()?;
            if !ends(n.t) && !n.nl {
                is_async = true;
                self.advance()?;
            }
        }
        if self.eat(T::Star)? {
            is_gen = true;
        }
        if !is_async && !is_gen && (self.kw(a::GET) || self.kw(a::SET)) {
            let n = self.peek()?;
            if !ends(n.t) && !(n.nl && n.t == T::Star) {
                kind = if self.kw(a::GET) { MemberKind::Get } else { MemberKind::Set };
                self.advance()?;
            }
        }
        let t = self.tok;
        let key = if self.is(T::Private) {
            let n = self.tok.name;
            self.advance()?;
            PropKey::Private(n)
        } else {
            self.prop_key()?
        };
        let named = |k: Key| matches!(key, PropKey::Name(n) if n == k) && matches!(t.t, T::Name | T::Str);
        if self.is(T::LParen) {
            let is_ctor = named(a::CONSTRUCTOR) && !fixed;
            if is_ctor && (kind != MemberKind::Method || is_async || is_gen) {
                return fail("Class constructor may not be an accessor, a generator or async", t.start);
            }
            if fixed && named(a::PROTOTYPE) {
                return fail("Classes may not have a static property named 'prototype'", t.start);
            }
            let fk = match kind {
                _ if is_ctor && class.parent.is_some() => FuncKind::DerivedCtor,
                _ if is_ctor => FuncKind::Ctor,
                MemberKind::Method => FuncKind::Method,
                _ => FuncKind::Accessor,
            };
            let name = match key {
                PropKey::Name(n) | PropKey::Private(n) if kind == MemberKind::Method => Some(n),
                _ => None,
            };
            let f = self.function(fk, is_async, is_gen, start, if is_ctor { None } else { name })?;
            self.check_accessor(kind, &f)?;
            if is_ctor {
                if class.ctor.is_some() {
                    return fail("A class may only have one constructor", t.start);
                }
                class.ctor = Some(Rc::new(f));
                return Ok(());
            }
            let mut var = Key::NONE;
            if let PropKey::Private(n) = key {
                self.declare_private(class.scope, n, kind, fixed, t.start, private)?;
                var = self.temp(class.scope);
                private_methods.push((fixed, Stmt::PrivateMember(kind, n, var)));
            }
            class.members.push(Member { fixed, kind, key, func: Some(Rc::new(f)), var });
            return Ok(());
        }
        if kind != MemberKind::Method || is_async || is_gen {
            return self.unexpected();
        }
        // A field.
        if named(a::CONSTRUCTOR) || (fixed && named(a::PROTOTYPE)) {
            return fail("Classes may not have a field named 'constructor'", t.start);
        }
        if let PropKey::Private(n) = key {
            // Fields are told from methods by the kind that methods never have.
            self.declare_private(class.scope, n, MemberKind::Key, fixed, t.start, private)?;
        }
        if inits[fixed as usize].is_none() {
            inits[fixed as usize] = Some((self.init_scope(class.scope), Vec::new()));
        }
        let s = inits[fixed as usize].as_ref().unwrap().0;
        let key = match key {
            PropKey::Computed(e) => {
                let var = self.temp(class.scope);
                self.refs.push((s, var, u32::MAX));
                class.members.push(Member { fixed, kind: MemberKind::Key, key: PropKey::Computed(e), func: None, var });
                PropKey::Computed(Expr::Var(var, start))
            }
            PropKey::Private(n) => {
                self.refs.push((s, n, u32::MAX));
                key
            }
            k => k,
        };
        let mut value = None;
        if self.eat(T::Assign)? {
            let old_scope = std::mem::replace(&mut self.scope, s);
            let old = std::mem::take(&mut self.ctx);
            self.ctx = Ctx { super_prop: true, new_target: true, field: true, ..Ctx::default() };
            value = Some(self.assign(true)?);
            self.ctx = old;
            self.scope = old_scope;
        }
        self.semicolon()?;
        inits[fixed as usize].as_mut().unwrap().1.push(Stmt::Field(key, value));
        Ok(())
    }

    fn check_accessor(&self, kind: MemberKind, f: &Func) -> P<()> {
        if kind == MemberKind::Get && (!f.params.is_empty() || f.rest.is_some()) {
            return fail("Getter must not have any formal parameters.", f.start);
        }
        if kind == MemberKind::Set && (f.params.len() != 1 || f.rest.is_some()) {
            return fail("Setter must have exactly one formal parameter.", f.start);
        }
        Ok(())
    }

    fn declare_private(&mut self, scope: ScopeId, name: Key, kind: MemberKind, fixed: bool, pos: Pos, seen: &mut QuickMap<Key, (MemberKind, bool, bool)>) -> P<()> {
        if self.core.text_of(name) == "#constructor" {
            return fail("Classes may not have a private field named '#constructor'", pos);
        }
        if let Some(old) = seen.get_mut(&name) {
            // A getter and a setter may share a name.
            let pair = matches!((old.0, kind), (MemberKind::Get, MemberKind::Set) | (MemberKind::Set, MemberKind::Get));
            if !pair || old.1 != fixed || old.2 {
                return self.taken(name, pos);
            }
            old.2 = true;
            return Ok(());
        }
        seen.insert(name, (kind, fixed, false));
        self.add_var(scope, name, Kind::Private, 0);
        Ok(())
    }

    fn static_block(&mut self, class: ScopeId, inits: &mut [Option<(ScopeId, Vec<Stmt>)>; 2]) -> P<()> {
        if inits[1].is_none() {
            inits[1] = Some((self.init_scope(class), Vec::new()));
        }
        let old_scope = std::mem::replace(&mut self.scope, inits[1].as_ref().unwrap().0);
        let old = std::mem::take(&mut self.ctx);
        self.ctx = Ctx { super_prop: true, new_target: true, field: true, static_block: true, ..Ctx::default() };
        self.advance()?;
        let scope = self.enter(ScopeKind::Body);
        let body = self.block_rest()?;
        self.scope = old_scope;
        self.ctx = old;
        inits[1].as_mut().unwrap().1.push(Stmt::Block(Block { scope, body }));
        Ok(())
    }

    fn prop_key(&mut self) -> P<PropKey> {
        let t = self.tok;
        match t.t {
            T::Name => {
                self.advance()?;
                Ok(PropKey::Name(t.name))
            }
            T::Str => {
                self.advance()?;
                let Some(s) = self.core.atoms.list.get(t.name.0 as usize).map(|v| v.as_str()) else { return self.unexpected() };
                Ok(PropKey::Name(self.core.key_of_plain(s)))
            }
            T::Num => {
                self.advance()?;
                let s = crate::number::to_string(t.num);
                Ok(PropKey::Name(self.core.intern_str(&s)))
            }
            T::Big => {
                self.advance()?;
                let text = self.core.text_of(t.name);
                let n = crate::bigint::BigInt::parse(&text).unwrap_or_default().to_string();
                Ok(PropKey::Name(self.core.intern_str(&n)))
            }
            T::LBrack => {
                self.advance()?;
                let e = self.assign(true)?;
                self.expect(T::RBrack)?;
                Ok(PropKey::Computed(e))
            }
            _ => self.unexpected(),
        }
    }

    // Expressions.

    fn no_cover(&mut self) -> P<()> {
        match self.cover.take() {
            Some(p) => fail("Invalid shorthand property initializer", p),
            None => Ok(()),
        }
    }

    /// An expression with commas. `with_in`: `in` is an operator here.
    pub fn expression(&mut self, with_in: bool) -> P<Expr> {
        self.expression_in(with_in, true)
    }
    fn expression_in(&mut self, with_in: bool, check: bool) -> P<Expr> {
        let old = if check { self.cover.take() } else { None };
        let e = self.assign_in(with_in)?;
        let e = if self.is(T::Comma) {
            let mut list = vec![e];
            while self.eat(T::Comma)? {
                list.push(self.assign_in(with_in)?);
            }
            Expr::Seq(list)
        } else {
            e
        };
        if check {
            self.no_cover()?;
            self.cover = old;
        }
        Ok(e)
    }
    fn assign(&mut self, with_in: bool) -> P<Expr> {
        let old = self.cover.take();
        let e = self.assign_in(with_in)?;
        self.no_cover()?;
        self.cover = old;
        Ok(e)
    }

    fn scope_is_top(&self) -> bool {
        let mut s = self.scope;
        loop {
            let sc = &self.scopes[s as usize];
            if sc.is_func() {
                return s == 0;
            }
            s = sc.parent.unwrap_or(0);
        }
    }

    fn assign_in(&mut self, with_in: bool) -> P<Expr> {
        self.deeper()?;
        let e = self.assign_deep(with_in);
        self.depth -= 1;
        e
    }
    fn assign_deep(&mut self, with_in: bool) -> P<Expr> {
        let start = self.tok.start;
        if self.is(T::Name) {
            if self.kw(a::YIELD) && self.ctx.is_gen {
                if self.ctx.params {
                    return self.unexpected();
                }
                return self.yields(with_in);
            }
            if self.kw(a::ASYNC) {
                let n = self.peek()?;
                if !n.nl && (n.t == T::Name && n.name != a::FUNCTION && !matches!(n.name, a::IN | a::INSTANCEOF | a::OF) || n.t == T::LParen) {
                    let (at, tok, prev) = (self.lex.at, self.tok, self.prev_end);
                    self.advance()?;
                    if let Some(e) = self.arrow(true, !with_in, start)? {
                        return Ok(e);
                    }
                    (self.lex.at, self.tok, self.prev_end) = (at, tok, prev);
                }
            }
            if self.tok.name.0 >= STRICT_WORDS.0 {
                if let Some(e) = self.arrow(false, !with_in, start)? {
                    return Ok(e);
                }
            }
        } else if self.is(T::LParen) {
            if let Some(e) = self.arrow(false, !with_in, start)? {
                return Ok(e);
            }
        }
        let old = self.cover.take();
        let left = self.conditional(with_in)?;
        let pos = self.tok.start;
        let t = self.tok.t;
        if (t as u8) < T::Assign as u8 {
            self.cover = self.cover.or(old);
            return Ok(left);
        }
        let paren = self.paren_end == self.prev_end;
        if t == T::Assign {
            if paren && matches!(left, Expr::Array(_) | Expr::Object(_)) {
                return fail("Invalid destructuring assignment target", start);
            }
            let pat = match left {
                Expr::Array(_) | Expr::Object(_) => {
                    self.cover = None;
                    self.to_pattern(left, start)?
                }
                e => self.simple_target(e, start)?,
            };
            self.cover = old;
            self.advance()?;
            let right = self.assign_in(with_in)?;
            return Ok(Expr::Assign(Box::new(pat), Box::new(right), pos));
        }
        self.no_cover()?;
        self.cover = old;
        let left = match self.simple_target(left, start)? {
            Pat::Name(n, p) => Expr::Var(n, p),
            Pat::Expr(e) => e,
            _ => return self.unexpected(),
        };
        self.advance()?;
        let right = Box::new(self.assign_in(with_in)?);
        let left = Box::new(left);
        let op = match t {
            T::PlusEq => BinOp::Add,
            T::MinusEq => BinOp::Sub,
            T::StarEq => BinOp::Mul,
            T::SlashEq => BinOp::Div,
            T::PercentEq => BinOp::Mod,
            T::StarStarEq => BinOp::Exp,
            T::ShlEq => BinOp::Shl,
            T::ShrEq => BinOp::Shr,
            T::UShrEq => BinOp::UShr,
            T::AndEq => BinOp::BitAnd,
            T::OrEq => BinOp::BitOr,
            T::XorEq => BinOp::BitXor,
            T::AndAndEq => return Ok(Expr::AssignLog(LogOp::And, left, right, pos)),
            T::OrOrEq => return Ok(Expr::AssignLog(LogOp::Or, left, right, pos)),
            _ => return Ok(Expr::AssignLog(LogOp::Nullish, left, right, pos)),
        };
        Ok(Expr::AssignOp(op, left, right, pos))
    }

    /// An expression that is not a pattern but can be assigned to.
    fn simple_target(&mut self, e: Expr, pos: Pos) -> P<Pat> {
        match e {
            Expr::Var(n, p) if n != a::THIS && n != a::NEW_TARGET => {
                self.check_target(n, p)?;
                self.writes.push((self.scope, n));
                Ok(Pat::Name(n, p))
            }
            Expr::Index(o, i, false, p) if matches!(*o, Expr::Var(a::ARGUMENTS, _)) => {
                self.writes.push((self.scope, a::ARGUMENTS));
                Ok(Pat::Expr(Expr::Index(o, i, false, p)))
            }
            Expr::Member(_, _, false, _) | Expr::Index(_, _, false, _) | Expr::Private(_, _, false, _) | Expr::SuperMember(..) | Expr::SuperIndex(..) => Ok(Pat::Expr(e)),
            // Assigning to a call only fails when it is run, for the sake of old pages.
            Expr::Call(_, _, false, _) if !self.strict() => Ok(Pat::Expr(e)),
            _ => fail("Invalid left-hand side in assignment", pos),
        }
    }

    fn to_pattern(&mut self, e: Expr, pos: Pos) -> P<Pat> {
        match e {
            Expr::Array(list) => {
                let mut elems = Vec::new();
                let n = list.len();
                for (i, e) in list.into_iter().enumerate() {
                    match e {
                        Expr::Hole => elems.push(None),
                        Expr::Spread(e) => {
                            if i + 1 != n {
                                return fail("Rest element must be last element", pos);
                            }
                            let rest = self.to_pattern(*e, pos)?;
                            return Ok(Pat::Array(elems, Some(Box::new(rest)), pos));
                        }
                        e => elems.push(Some(self.to_elem(e, pos)?)),
                    }
                }
                Ok(Pat::Array(elems, None, pos))
            }
            Expr::Object(list) => {
                let mut props = Vec::new();
                let n = list.len();
                for (i, p) in list.into_iter().enumerate() {
                    match p.kind {
                        PropKind::Spread => {
                            if i + 1 != n {
                                return fail("Rest element must be last element", pos);
                            }
                            let rest = self.simple_target(p.value, pos)?;
                            return Ok(Pat::Object(props, Some(Box::new(rest)), pos));
                        }
                        PropKind::Value | PropKind::Shorthand | PropKind::Proto => {
                            let e = self.to_elem(p.value, pos)?;
                            props.push((p.key, e));
                        }
                        _ => return fail("Invalid destructuring assignment target", pos),
                    }
                }
                Ok(Pat::Object(props, None, pos))
            }
            e => self.simple_target(e, pos).map_err(|_| ("Invalid destructuring assignment target".to_string(), pos)),
        }
    }
    fn to_elem(&mut self, e: Expr, pos: Pos) -> P<Elem> {
        match e {
            Expr::Assign(p, d, _) => Ok(Elem { pat: *p, default: Some(*d), end: 0 }),
            Expr::Cover(p, _) => match *p {
                Pat::Object(mut l, _, _) => Ok(l.pop().unwrap().1),
                _ => self.unexpected(),
            },
            e => Ok(Elem { pat: self.to_pattern(e, pos)?, default: None, end: 0 }),
        }
    }

    fn yields(&mut self, with_in: bool) -> P<Expr> {
        let pos = self.tok.start;
        self.advance()?;
        if self.tok.nl || matches!(self.tok.t, T::RParen | T::RBrack | T::RBrace | T::Comma | T::Semi | T::Colon | T::End) || self.kw(a::IN) || self.kw(a::OF) {
            return Ok(Expr::Yield(None, pos));
        }
        if self.eat(T::Star)? {
            return Ok(Expr::YieldStar(Box::new(self.assign(with_in)?), pos));
        }
        Ok(Expr::Yield(Some(Box::new(self.assign(with_in)?)), pos))
    }

    fn conditional(&mut self, with_in: bool) -> P<Expr> {
        let c = self.binary(0, with_in)?;
        if self.is(T::Quest) {
            self.advance()?;
            let yes = self.assign(true)?;
            self.expect(T::Colon)?;
            let no = self.assign(with_in)?;
            return Ok(Expr::Cond(Box::new(c), Box::new(yes), Box::new(no)));
        }
        Ok(c)
    }

    fn operator(&self, with_in: bool) -> Option<(u8, Result<BinOp, LogOp>)> {
        use BinOp::*;
        Some(match self.tok.t {
            T::QuestQuest => (1, Err(LogOp::Nullish)),
            T::OrOr => (2, Err(LogOp::Or)),
            T::AndAnd => (3, Err(LogOp::And)),
            T::Or => (4, Ok(BitOr)),
            T::Xor => (5, Ok(BitXor)),
            T::And => (6, Ok(BitAnd)),
            T::EqEq => (7, Ok(Eq)),
            T::NotEq => (7, Ok(Ne)),
            T::EqEqEq => (7, Ok(SEq)),
            T::NotEqEq => (7, Ok(SNe)),
            T::Lt => (8, Ok(Lt)),
            T::Le => (8, Ok(Le)),
            T::Gt => (8, Ok(Gt)),
            T::Ge => (8, Ok(Ge)),
            T::Name if self.kw(a::IN) && with_in => (8, Ok(In)),
            T::Name if self.kw(a::INSTANCEOF) => (8, Ok(InstanceOf)),
            T::Shl => (9, Ok(Shl)),
            T::Shr => (9, Ok(Shr)),
            T::UShr => (9, Ok(UShr)),
            T::Plus => (10, Ok(Add)),
            T::Minus => (10, Ok(Sub)),
            T::Star => (11, Ok(Mul)),
            T::Slash => (11, Ok(Div)),
            T::Percent => (11, Ok(Mod)),
            T::StarStar => (12, Ok(Exp)),
            _ => return None,
        })
    }

    fn binary(&mut self, min: u8, with_in: bool) -> P<Expr> {
        let start = self.tok.start;
        let mut left = if self.is(T::Private) {
            // `#x in object`
            let (n, pos) = (self.tok.name, self.tok.start);
            self.advance()?;
            if !self.kw(a::IN) || min > 8 || !with_in {
                return self.unexpected();
            }
            self.use_name(n, pos);
            self.advance()?;
            let r = self.binary(9, with_in)?;
            Expr::PrivateIn(n, Box::new(r), pos)
        } else {
            self.unary()?
        };
        while let Some((prec, op)) = self.operator(with_in) {
            if prec <= min && !(prec == 12 && min == 12) {
                break;
            }
            let pos = self.tok.start;
            let paren = self.paren_end == self.prev_end;
            if prec == 12 && !paren && matches!(left, Expr::Unary(..) | Expr::Await(..)) {
                return fail("Unary operator used immediately before exponentiation expression. Parenthesis must be used to disambiguate operator precedence", start);
            }
            self.advance()?;
            // Only powers group to the right.
            let right = self.binary(if prec == 12 { 11 } else { prec }, with_in)?;
            let right_paren = self.paren_end == self.prev_end;
            if let Err(op) = op {
                let mixes = |e: &Expr| matches!(e, Expr::Log(o, ..) if (*o == LogOp::Nullish) != (op == LogOp::Nullish));
                if (mixes(&left) && !paren) || (mixes(&right) && !right_paren) {
                    return fail("Unexpected token '??'", pos);
                }
            }
            left = match op {
                Ok(op) => Expr::Bin(op, Box::new(left), Box::new(right), pos),
                Err(op) => Expr::Log(op, Box::new(left), Box::new(right)),
            };
        }
        Ok(left)
    }

    fn unary(&mut self) -> P<Expr> {
        let pos = self.tok.start;
        let op = match self.tok.t {
            T::Minus => UnOp::Neg,
            T::Plus => UnOp::Plus,
            T::Not => UnOp::Not,
            T::Tilde => UnOp::BitNot,
            T::PlusPlus | T::MinusMinus => {
                let by = if self.is(T::PlusPlus) { 1 } else { -1 };
                self.advance()?;
                self.deeper()?;
                let e = self.unary()?;
                self.depth -= 1;
                let e = self.update_target(e, pos)?;
                return Ok(Expr::Update(true, by, Box::new(e), pos));
            }
            T::Name if self.kw(a::TYPEOF) => UnOp::TypeOf,
            T::Name if self.kw(a::VOID) => UnOp::Void,
            T::Name if self.kw(a::DELETE) => UnOp::Delete,
            T::Name if self.kw(a::AWAIT) && (self.ctx.is_async || (self.is_module && self.scope_is_top())) => {
                if self.ctx.params {
                    return self.unexpected();
                }
                if self.is_module && self.scope_is_top() {
                    self.module.has_await = true;
                }
                self.advance()?;
                self.deeper()?;
                let e = self.unary()?;
                self.depth -= 1;
                return Ok(Expr::Await(Box::new(e), pos));
            }
            _ => {
                let e = self.left_hand_side()?;
                if matches!(self.tok.t, T::PlusPlus | T::MinusMinus) && !self.tok.nl {
                    let by = if self.is(T::PlusPlus) { 1 } else { -1 };
                    let e = self.update_target(e, pos)?;
                    let pos = self.tok.start;
                    self.advance()?;
                    return Ok(Expr::Update(false, by, Box::new(e), pos));
                }
                return Ok(e);
            }
        };
        self.advance()?;
        self.deeper()?;
        let e = self.unary()?;
        self.depth -= 1;
        if op == UnOp::Delete {
            if self.strict() && matches!(e, Expr::Var(n, _) if n != a::THIS) {
                return fail("Delete of an unqualified identifier in strict mode.", pos);
            }
            fn private(e: &Expr) -> bool {
                match e {
                    Expr::Private(..) => true,
                    Expr::Chain(e) => private(e),
                    _ => false,
                }
            }
            if private(&e) {
                return fail("Private fields can not be deleted", pos);
            }
        }
        if let (UnOp::Neg, Expr::Num(n)) = (op, &e) {
            return Ok(if self.is(T::StarStar) { Expr::Unary(op, Box::new(e), pos) } else { Expr::Num(-n) });
        }
        Ok(Expr::Unary(op, Box::new(e), pos))
    }
    fn update_target(&mut self, e: Expr, pos: Pos) -> P<Expr> {
        match self.simple_target(e, pos) {
            Ok(Pat::Name(n, p)) => Ok(Expr::Var(n, p)),
            Ok(Pat::Expr(e)) => Ok(e),
            _ => fail("Invalid left-hand side expression in prefix or postfix operation", pos),
        }
    }

    fn arguments(&mut self) -> P<Vec<Expr>> {
        self.expect(T::LParen)?;
        let mut args = Vec::new();
        while !self.is(T::RParen) {
            if self.eat(T::Dots)? {
                args.push(Expr::Spread(Box::new(self.assign(true)?)));
            } else {
                args.push(self.assign(true)?);
            }
            if !self.is(T::RParen) {
                self.expect(T::Comma)?;
            }
        }
        self.advance()?;
        Ok(args)
    }

    fn new_expression(&mut self) -> P<Expr> {
        let pos = self.tok.start;
        self.advance()?;
        if self.eat(T::Dot)? {
            if !self.kw(a::TARGET) || !self.ctx.new_target {
                return self.unexpected();
            }
            self.advance()?;
            self.use_name(a::NEW_TARGET, pos);
            return Ok(Expr::Var(a::NEW_TARGET, pos));
        }
        self.deeper()?;
        if self.kw(a::IMPORT) && self.peek()?.t == T::LParen {
            return self.unexpected();
        }
        let callee = if self.kw(a::NEW) { self.new_expression()? } else { self.primary()? };
        let callee = self.members(callee, false)?;
        self.depth -= 1;
        let args = if self.is(T::LParen) { self.arguments()? } else { Vec::new() };
        Ok(Expr::New(Box::new(callee), args, pos))
    }

    fn left_hand_side(&mut self) -> P<Expr> {
        let e = if self.kw(a::NEW) { self.new_expression()? } else { self.primary()? };
        self.members(e, true)
    }

    /// What can follow an expression: members, calls, templates.
    fn members(&mut self, mut e: Expr, calls: bool) -> P<Expr> {
        let mut chain = false;
        loop {
            let pos = self.tok.start;
            match self.tok.t {
                T::Dot => {
                    self.advance()?;
                    e = self.member_name(e, false)?;
                }
                T::QuestDot => {
                    if !calls {
                        return fail("Invalid optional chain from new expression", pos);
                    }
                    chain = true;
                    self.advance()?;
                    e = match self.tok.t {
                        T::LParen => Expr::Call(Box::new(e), self.arguments()?, true, pos),
                        T::LBrack => {
                            self.advance()?;
                            let i = self.expression(true)?;
                            self.expect(T::RBrack)?;
                            Expr::Index(Box::new(e), Box::new(i), true, pos)
                        }
                        T::Template => return fail("Invalid tagged template on optional chain", pos),
                        _ => self.member_name(e, true)?,
                    };
                }
                T::LBrack => {
                    self.advance()?;
                    let i = self.expression(true)?;
                    self.expect(T::RBrack)?;
                    e = Expr::Index(Box::new(e), Box::new(i), false, pos);
                }
                T::LParen if calls => {
                    if matches!(e, Expr::Var(a::EVAL, _)) {
                        let s = self.scope as usize;
                        self.scopes[s].eval = true;
                        // `super` may be used in it, where a method is around it.
                        if self.ctx.super_prop {
                            self.use_name(a::HOME, pos);
                        }
                        if self.ctx.super_call {
                            self.use_name(a::CALLEE, pos);
                        }
                    }
                    e = Expr::Call(Box::new(e), self.arguments()?, false, pos);
                }
                T::Template => {
                    if chain {
                        return fail("Invalid tagged template on optional chain", pos);
                    }
                    let mut quasis = Vec::new();
                    let mut exprs = Vec::new();
                    loop {
                        let (q, last) = self.lex.template(self.core)?;
                        quasis.push(q);
                        if last {
                            break;
                        }
                        self.advance()?;
                        exprs.push(self.expression(true)?);
                        if !self.is(T::RBrace) {
                            return self.unexpected();
                        }
                    }
                    self.tok.end = self.lex.at as Pos;
                    self.advance()?;
                    e = Expr::Tagged(Box::new(e), Rc::new(quasis), exprs, pos);
                }
                _ => return Ok(if chain { Expr::Chain(Box::new(e)) } else { e }),
            }
        }
    }
    fn member_name(&mut self, e: Expr, optional: bool) -> P<Expr> {
        let t = self.tok;
        match t.t {
            T::Name => {
                self.advance()?;
                Ok(Expr::Member(Box::new(e), t.name, optional, t.start))
            }
            T::Private => {
                self.advance()?;
                self.use_name(t.name, t.start);
                Ok(Expr::Private(Box::new(e), t.name, optional, t.start))
            }
            _ => self.unexpected(),
        }
    }

    fn primary(&mut self) -> P<Expr> {
        let t = self.tok;
        match t.t {
            T::Num => {
                self.advance()?;
                Ok(Expr::Num(t.num))
            }
            T::Str => {
                self.advance()?;
                Ok(Expr::Str(t.name))
            }
            T::Big => {
                self.advance()?;
                Ok(Expr::Big(self.core.text_of(t.name)))
            }
            T::LParen => {
                self.advance()?;
                let e = self.expression(true)?;
                self.expect(T::RParen)?;
                self.paren_end = self.prev_end;
                Ok(e)
            }
            T::LBrack => {
                self.advance()?;
                let mut list = Vec::new();
                loop {
                    if self.eat(T::RBrack)? {
                        return Ok(Expr::Array(list));
                    }
                    if self.eat(T::Comma)? {
                        list.push(Expr::Hole);
                        continue;
                    }
                    if self.eat(T::Dots)? {
                        let e = self.assign_in(true)?;
                        list.push(Expr::Spread(Box::new(e)));
                    } else {
                        list.push(self.assign_in(true)?);
                    }
                    if !self.is(T::RBrack) {
                        self.expect(T::Comma)?;
                        if matches!(list.last(), Some(Expr::Spread(_))) && self.is(T::RBrack) {
                            // `[...a,]` is an array but no pattern.
                            self.cover = self.cover.or(None);
                        }
                    }
                }
            }
            T::LBrace => self.object(),
            T::Slash | T::SlashEq => {
                let (p, f) = self.lex.regex(t.start, self.core)?;
                let (ps, fs) = (self.core.atoms.list[p.0 as usize].as_str().chars().units(), self.core.text_of(f));
                if let Err(m) = crate::regex::check(&ps, &fs) {
                    return fail(format!("Invalid regular expression: /{}/{}: {m}", self.core.text_of(p), fs), t.start);
                }
                self.tok.end = self.lex.at as Pos;
                self.advance()?;
                Ok(Expr::Regex(p, f))
            }
            T::Template => {
                let mut texts = Vec::new();
                let mut exprs = Vec::new();
                loop {
                    let (q, last) = self.lex.template(self.core)?;
                    let Some(c) = q.cooked else { return fail("Invalid escape sequence in template", t.start) };
                    texts.push(c);
                    if last {
                        break;
                    }
                    self.advance()?;
                    exprs.push(self.expression(true)?);
                    if !self.is(T::RBrace) {
                        return self.unexpected();
                    }
                }
                self.tok.end = self.lex.at as Pos;
                self.advance()?;
                Ok(Expr::Template(texts, exprs))
            }
            T::Name => {
                if !t.escaped {
                    match t.name {
                        a::FUNCTION => return self.function_expression(false, t.start),
                        a::ASYNC => {
                            let n = self.peek()?;
                            if n.t == T::Name && n.name == a::FUNCTION && !n.nl && !n.escaped {
                                self.advance()?;
                                return self.function_expression(true, t.start);
                            }
                        }
                        a::CLASS => {
                            self.advance()?;
                            let name = if self.is(T::Name) && !self.kw(a::EXTENDS) {
                                let was = std::mem::replace(&mut self.lex.strict, true);
                                let n = self.binding_name()?.0;
                                self.lex.strict = was;
                                Some(n)
                            } else {
                                None
                            };
                            return Ok(Expr::Class(Box::new(self.class(name, t.start)?)));
                        }
                        a::THIS => {
                            self.advance()?;
                            self.use_name(a::THIS, t.start);
                            return Ok(Expr::Var(a::THIS, t.start));
                        }
                        a::NULL => {
                            self.advance()?;
                            return Ok(Expr::Null);
                        }
                        a::TRUE | a::FALSE => {
                            self.advance()?;
                            return Ok(Expr::Bool(t.name == a::TRUE));
                        }
                        a::SUPER => return self.super_expression(),
                        a::IMPORT => {
                            self.advance()?;
                            if self.eat(T::Dot)? {
                                if !self.kw(a::META) || !self.is_module {
                                    return fail("Cannot use 'import.meta' outside a module", t.start);
                                }
                                self.advance()?;
                                return Ok(Expr::ImportMeta);
                            }
                            self.expect(T::LParen)?;
                            let what = self.assign(true)?;
                            let mut opts = None;
                            if self.eat(T::Comma)? && !self.is(T::RParen) {
                                opts = Some(Box::new(self.assign(true)?));
                                self.eat(T::Comma)?;
                            }
                            self.expect(T::RParen)?;
                            return Ok(Expr::Import(Box::new(what), opts, t.start));
                        }
                        _ => {}
                    }
                }
                self.check_name(t.name, t.start)?;
                if t.name == a::ARGUMENTS && self.ctx.field {
                    return fail("'arguments' is not allowed in class field initializer or static initialization block", t.start);
                }
                self.advance()?;
                self.use_name(t.name, t.start);
                Ok(Expr::Var(t.name, t.start))
            }
            _ => self.unexpected(),
        }
    }

    fn super_expression(&mut self) -> P<Expr> {
        let pos = self.tok.start;
        self.advance()?;
        if self.is(T::LParen) {
            if !self.ctx.super_call {
                return fail("'super' keyword unexpected here", pos);
            }
            let args = self.arguments()?;
            self.use_name(a::CALLEE, pos);
            self.use_name(a::NEW_TARGET, pos);
            self.use_name(a::THIS, pos);
            return Ok(Expr::SuperCall(args, pos));
        }
        if !self.ctx.super_prop {
            return fail("'super' keyword unexpected here", pos);
        }
        self.use_name(a::HOME, pos);
        self.use_name(a::THIS, pos);
        if self.eat(T::LBrack)? {
            let i = self.expression(true)?;
            self.expect(T::RBrack)?;
            return Ok(Expr::SuperIndex(Box::new(i), pos));
        }
        self.expect(T::Dot)?;
        if !self.is(T::Name) {
            return self.unexpected();
        }
        let n = self.tok.name;
        self.advance()?;
        Ok(Expr::SuperMember(n, pos))
    }

    fn function_expression(&mut self, is_async: bool, start: Pos) -> P<Expr> {
        self.advance()?;
        let is_gen = self.eat(T::Star)?;
        let mut name = None;
        if self.is(T::Name) {
            let old = (self.ctx.is_async, self.ctx.is_gen, self.ctx.static_block);
            (self.ctx.is_async, self.ctx.is_gen, self.ctx.static_block) = (is_async, is_gen, false);
            name = Some(self.binding_name()?);
            (self.ctx.is_async, self.ctx.is_gen, self.ctx.static_block) = old;
        }
        let f = self.function(FuncKind::Normal, is_async, is_gen, start, name.map(|n| n.0))?;
        if let Some((n, pos)) = name {
            // Its own name is a variable inside it, unless something there has that name.
            if !self.scopes[f.scope as usize].map.contains_key(&n) {
                self.add_var(f.scope, n, Kind::FuncName, pos);
            }
        }
        Ok(Expr::Func(Rc::new(f)))
    }

    fn object(&mut self) -> P<Expr> {
        self.advance()?;
        let mut props = Vec::new();
        let mut proto = false;
        while !self.is(T::RBrace) {
            let start = self.tok.start;
            if self.eat(T::Dots)? {
                let e = self.assign_in(true)?;
                props.push(Prop { key: PropKey::Name(Key::NONE), value: e, kind: PropKind::Spread });
            } else {
                let (mut is_async, mut is_gen, mut kind) = (false, false, PropKind::Value);
                let ends = |t: T| matches!(t, T::LParen | T::Colon | T::Comma | T::RBrace | T::Assign);
                if self.kw(a::ASYNC) {
                    let n = self.peek()?;
                    if !ends(n.t) && !n.nl {
                        is_async = true;
                        self.advance()?;
                    }
                }
                if self.eat(T::Star)? {
                    is_gen = true;
                }
                if !is_async && !is_gen && (self.kw(a::GET) || self.kw(a::SET)) && !ends(self.peek()?.t) {
                    kind = if self.kw(a::GET) { PropKind::Get } else { PropKind::Set };
                    self.advance()?;
                }
                let t = self.tok;
                let key = self.prop_key()?;
                if self.is(T::LParen) || is_async || is_gen || kind != PropKind::Value {
                    let fk = if kind == PropKind::Value { FuncKind::Method } else { FuncKind::Accessor };
                    let name = match key {
                        PropKey::Name(n) if kind == PropKind::Value => Some(n),
                        _ => None,
                    };
                    let f = self.function(fk, is_async, is_gen, start, name)?;
                    let k = match kind {
                        PropKind::Get => MemberKind::Get,
                        PropKind::Set => MemberKind::Set,
                        _ => MemberKind::Method,
                    };
                    self.check_accessor(k, &f)?;
                    if kind == PropKind::Value {
                        kind = PropKind::Method;
                    }
                    props.push(Prop { key, value: Expr::Func(Rc::new(f)), kind });
                } else if self.eat(T::Colon)? {
                    let is_proto = matches!(key, PropKey::Name(a::PROTO));
                    let value = self.assign_in(true)?;
                    if is_proto {
                        if proto {
                            self.cover = self.cover.or(Some(t.start));
                        }
                        proto = true;
                    }
                    props.push(Prop { key, value, kind: if is_proto { PropKind::Proto } else { PropKind::Value } });
                } else {
                    let PropKey::Name(n) = key else { return self.unexpected() };
                    if t.t != T::Name {
                        return self.unexpected();
                    }
                    self.check_name(n, t.start)?;
                    if n == a::ARGUMENTS && self.ctx.field {
                        return fail("'arguments' is not allowed in class field initializer or static initialization block", t.start);
                    }
                    self.use_name(n, t.start);
                    let mut value = Expr::Var(n, t.start);
                    if self.is(T::Assign) {
                        let at = self.tok.start;
                        self.advance()?;
                        let d = self.assign(true)?;
                        self.check_target(n, t.start)?;
                        self.cover = self.cover.or(Some(at));
                        value = Expr::Cover(Box::new(Pat::Object(vec![(PropKey::Name(n), Elem { pat: Pat::Name(n, t.start), default: Some(d), end: 0 })], None, at)), at);
                    }
                    props.push(Prop { key, value, kind: PropKind::Shorthand });
                }
            }
            if !self.is(T::RBrace) {
                self.expect(T::Comma)?;
            }
        }
        self.advance()?;
        Ok(Expr::Object(props))
    }
}

/// The names that a pattern declares.
pub fn names_of(p: &Pat, out: &mut Vec<(Key, Pos)>) {
    match p {
        Pat::Name(n, p) => out.push((*n, *p)),
        Pat::Expr(_) => {}
        Pat::Array(list, rest, _) => {
            list.iter().flatten().for_each(|e| names_of(&e.pat, out));
            if let Some(r) = rest {
                names_of(r, out);
            }
        }
        Pat::Object(list, rest, _) => {
            list.iter().for_each(|e| names_of(&e.1.pat, out));
            if let Some(r) = rest {
                names_of(r, out);
            }
        }
    }
}
