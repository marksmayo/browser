//! Modules, and `eval` in the middle of a function.

use crate::ast::*;
use crate::atoms::*;
use crate::code::Code;
use crate::heap::{Heap, List};
use crate::interp::State;
use crate::object::Desc;
use crate::parser::Options;
use crate::realm::P;
use crate::value::*;
use crate::vm::Vm;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub struct Module {
    /// The full name it is known by.
    pub name: String,
    /// Where it was found, which the names in it are relative to.
    pub address: String,
    pub program: Rc<Program>,
    pub realm: Gc<crate::realm::Realm>,
    pub env: Value,
    /// What the names it imports from stand for.
    pub needs: RefCell<Vec<Rc<Module>>>,
    pub namespace: Cell<Value>,
    pub meta: Cell<Value>,
    linked: Cell<bool>,
    /// The promise of its evaluation, once that has begun.
    pub done: Cell<Value>,
    /// What it threw, if it did.
    pub error: Cell<Value>,
}

impl Module {
    pub fn trace(&self, h: &mut Heap) {
        h.mark_realm(self.realm);
        for v in [self.env, self.namespace.get(), self.meta.get(), self.done.get(), self.error.get()] {
            h.mark(v);
        }
        for l in self.program.module.links.borrow().iter() {
            h.mark(l.0);
        }
    }
}

/// The object with everything that a module exports.
pub struct Namespace {
    /// Names in order, with the scope and slot of each.
    pub names: Vec<(Key, Value, u32)>,
}

impl Namespace {
    pub fn trace(&self, h: &mut Heap) {
        self.names.iter().for_each(|n| h.mark(n.1));
    }
}

/// The slot of a link to a whole module: the value is the namespace itself.
const WHOLE: u32 = u32::MAX;

enum Found {
    At(Value, u32),
    None,
    Twice,
}

impl Vm {
    fn find_module(&self, name: &str) -> Option<Rc<Module>> {
        self.module_list.iter().find(|m| m.name == name && m.realm == self.realm).cloned()
    }

    /// The module that code at `from` calls `want`, loaded with all that it needs.
    fn need_module(&mut self, want: &str, from: &str, json: bool) -> Res<Rc<Module>> {
        let realm = self.realm;
        let full = match self.host.resolve(want, from, realm) {
            Ok(f) => f,
            Err(e) => return self.type_err(&e),
        };
        let name = if json { format!("json {full}") } else { full.clone() };
        if let Some(m) = self.find_module(&name) {
            return Ok(m);
        }
        let (address, text) = match self.host.load(&full) {
            Ok(x) => x,
            Err(e) => return self.type_err(&e),
        };
        if !json {
            return self.load_module(&name, &address, text);
        }
        // What JSON says is the default export of a module that does nothing.
        let text = Value::str(self.core.units(&text));
        let value = self.json_parse(text.as_str())?;
        let m = self.load_module(&name, &address, "var value; export { value as default }".encode_utf16().collect())?;
        let s = &m.program.scopes[0];
        if let Some(slot) = s.vars.first().and_then(|v| v.slot) {
            m.env.as_env().set(slot as usize, value);
        }
        Ok(m)
    }

    /// Parse a module and all that it needs.
    pub fn load_module(&mut self, name: &str, address: &str, text: Vec<u16>) -> Res<Rc<Module>> {
        let program = self.parse(text, address, Options { module: true, strict: true, outer: None, eval: false })?;
        let n = program.scopes[0].cells as usize;
        let mut e = self.core.heap.env(UNDEFINED, n);
        for d in &program.scopes[0].vars {
            if let Some(s) = d.slot {
                e.set(s as usize, if d.kind.lexical() { EMPTY } else { UNDEFINED });
            }
        }
        let m = Rc::new(Module {
            name: name.to_string(),
            address: address.to_string(),
            program,
            realm: self.realm,
            env: Value::env(e),
            needs: RefCell::new(Vec::new()),
            namespace: Cell::new(UNDEFINED),
            meta: Cell::new(UNDEFINED),
            linked: Cell::new(false),
            done: Cell::new(UNDEFINED),
            error: Cell::new(EMPTY),
        });
        self.module_list.push(m.clone());
        for i in 0..m.program.module.requests.len() {
            let (want, json) = m.program.module.requests[i];
            let want = self.core.text_of(want);
            let need = match self.need_module(&want, address, json) {
                Ok(n) => n,
                Err(e) => {
                    self.module_list.retain(|x| !Rc::ptr_eq(x, &m));
                    return Err(e);
                }
            };
            m.needs.borrow_mut().push(need);
        }
        Ok(m)
    }

    fn resolve_export(&mut self, m: &Rc<Module>, name: Key, seen: &mut Vec<(*const Module, Key)>) -> Found {
        if seen.contains(&(Rc::as_ptr(m), name)) {
            return Found::None;
        }
        seen.push((Rc::as_ptr(m), name));
        let p = m.program.clone();
        for e in &p.module.exports {
            match e {
                ExportEntry::Local { name: n, local } if *n == name => {
                    // Something imported and exported again comes from where it is.
                    if let Some(i) = p.module.imports.iter().find(|i| i.local == *local) {
                        let from = m.needs.borrow()[i.from as usize].clone();
                        return match i.name {
                            Some(n) => self.resolve_export(&from, n, seen),
                            None => Found::At(self.namespace(&from), WHOLE),
                        };
                    }
                    let s = &p.scopes[0];
                    let slot = s.map.get(local).and_then(|&i| s.vars[i as usize].slot).unwrap_or(0);
                    return Found::At(m.env, slot);
                }
                ExportEntry::From { name: n, from, what } if *n == name => {
                    let from = m.needs.borrow()[*from as usize].clone();
                    return match what {
                        Some(w) => self.resolve_export(&from, *w, seen),
                        None => Found::At(self.namespace(&from), WHOLE),
                    };
                }
                _ => {}
            }
        }
        if name == a::DEFAULT {
            return Found::None;
        }
        let mut found = Found::None;
        for e in &p.module.exports {
            let ExportEntry::Star(from) = e else { continue };
            let from = m.needs.borrow()[*from as usize].clone();
            match (self.resolve_export(&from, name, seen), &found) {
                (Found::Twice, _) => return Found::Twice,
                (Found::None, _) => {}
                (Found::At(x, i), Found::At(y, j)) if x != *y || i != *j => return Found::Twice,
                (f, _) => found = f,
            }
        }
        found
    }
    fn export_names(&self, m: &Rc<Module>, seen: &mut Vec<*const Module>) -> Vec<Key> {
        if seen.contains(&Rc::as_ptr(m)) {
            return Vec::new();
        }
        seen.push(Rc::as_ptr(m));
        let mut out = Vec::new();
        for e in &m.program.module.exports {
            match e {
                ExportEntry::Local { name, .. } | ExportEntry::From { name, .. } => out.push(*name),
                ExportEntry::Star(from) => {
                    for n in self.export_names(&m.needs.borrow()[*from as usize].clone(), seen) {
                        if n != a::DEFAULT && !out.contains(&n) {
                            out.push(n);
                        }
                    }
                }
            }
        }
        out
    }
    pub fn namespace(&mut self, m: &Rc<Module>) -> Value {
        if !m.namespace.get().is_undef() {
            return m.namespace.get();
        }
        let mut o = self.object_of(Class::Namespace, None, Data::Namespace(Box::new(Namespace { names: Vec::new() })));
        m.namespace.set(Value::obj(o));
        let tag = self.str("Module");
        self.put(o, sym::TO_STRING_TAG, tag, 0);
        o.flags = (o.flags | EXOTIC) & !EXTENSIBLE;
        let mut names = Vec::new();
        for n in self.export_names(m, &mut Vec::new()) {
            if let Found::At(e, s) = self.resolve_export(m, n, &mut Vec::new()) {
                names.push((self.core.text_of(n).encode_utf16().collect::<Vec<u16>>(), (n, e, s)));
            }
        }
        names.sort_by(|a, b| a.0.cmp(&b.0));
        o.namespace().unwrap().names = names.into_iter().map(|n| n.1).collect();
        Value::obj(o)
    }

    /// Tell each module where to find what it imports, and make its functions.
    fn link(&mut self, m: &Rc<Module>) -> Res<()> {
        if m.linked.replace(true) {
            return Ok(());
        }
        let needs = m.needs.borrow().clone();
        for n in &needs {
            self.link(n)?;
        }
        let p = m.program.clone();
        for i in &p.module.imports {
            let from = needs[i.from as usize].clone();
            let l = match i.name {
                None => (self.namespace(&from), WHOLE),
                Some(n) => match self.resolve_export(&from, n, &mut Vec::new()) {
                    Found::At(e, s) => (e, s),
                    f => {
                        let (n, twice) = (self.core.text_of(n), matches!(f, Found::Twice));
                        m.linked.set(false);
                        let what = if twice { "contains conflicting star exports for name" } else { "does not provide an export named" };
                        return self.syntax_err(&format!("The requested module '{}' {what} '{n}'", from.name));
                    }
                },
            };
            p.module.links.borrow_mut().push(l);
        }
        for e in &p.module.exports {
            if let ExportEntry::From { name, what: Some(_), .. } = e {
                if !matches!(self.resolve_export(m, *name, &mut Vec::new()), Found::At(..)) {
                    let n = self.core.text_of(*name);
                    return self.syntax_err(&format!("The requested module does not provide an export named '{n}'"));
                }
            }
        }
        let s = &p.scopes[0];
        for f in &s.funcs {
            let o = self.closure(Rc::new(Code::new(f.clone(), p.clone())), m.env);
            if let Some(slot) = f.name.get().and_then(|n| s.map.get(n)).and_then(|&i| s.vars[i as usize].slot) {
                m.env.as_env().set(slot as usize, Value::obj(o));
            }
        }
        Ok(())
    }

    /// Run a module after those that it needs. Gives a promise for the end of it.
    pub fn evaluate(&mut self, m: &Rc<Module>) -> Res {
        self.link(m)?;
        Ok(self.evaluate_linked(m))
    }
    fn evaluate_linked(&mut self, m: &Rc<Module>) -> Value {
        if !m.done.get().is_undef() {
            return m.done.get();
        }
        let done = self.new_promise();
        m.done.set(Value::obj(done));
        let mut waits = List::new();
        for n in m.needs.borrow().clone() {
            let p = self.evaluate_linked(&n);
            let e = n.error.get();
            if !e.is_empty() {
                m.error.set(e);
                self.reject_promise(done, e);
                if let Some(d) = done.promise() {
                    d.handled = true;
                }
                return m.done.get();
            }
            // One that waits for something, and is not waiting for us.
            if p.as_obj().promise().is_some_and(|p| p.state == crate::builtins::promise::Settled::No) && !n.running_below(m) {
                waits.push(p);
            }
        }
        if waits.is_empty() {
            self.run_module(m, done);
        } else {
            let m = m.clone();
            let left = Rc::new(Cell::new(waits.len()));
            for &w in waits.iter() {
                let (m1, m2, left) = (m.clone(), m.clone(), left.clone());
                let ok = self.host_function("", 1, Rc::new(move |vm, _, _| {
                    left.set(left.get() - 1);
                    if left.get() == 0 {
                        let done = m1.done.get().as_obj();
                        vm.run_module(&m1, done);
                    }
                    Ok(UNDEFINED)
                }));
                let bad = self.host_function("", 1, Rc::new(move |vm, _, args| {
                    m2.error.set(args.get(0));
                    vm.reject_promise(m2.done.get().as_obj(), args.get(0));
                    Ok(UNDEFINED)
                }));
                self.promise_then(w.as_obj(), Value::obj(ok), Value::obj(bad), UNDEFINED);
            }
        }
        m.done.get()
    }
    fn run_module(&mut self, m: &Rc<Module>, done: Gc<Obj>) {
        let realm = std::mem::replace(&mut self.realm, m.realm);
        let r = self.run_program(m.program.clone(), m.env, UNDEFINED);
        self.realm = realm;
        match r {
            Ok(v) if m.program.module.has_await => {
                // The promise of the function that the module is, unless it threw before waiting.
                if let Some(p) = v.as_obj().promise() {
                    if p.state == crate::builtins::promise::Settled::Bad {
                        m.error.set(p.value);
                    }
                }
                self.resolve_promise(done, v);
            }
            Ok(_) => self.resolve_promise(done, UNDEFINED),
            Err(e) => {
                m.error.set(e);
                self.reject_promise(done, e);
            }
        }
    }

    pub fn import_value(&mut self, p: &Rc<Program>, i: usize) -> Res {
        let (e, s) = p.module.links.borrow()[i];
        if s == WHOLE {
            return Ok(e);
        }
        let v = e.as_env().get(s as usize);
        if v.is_empty() {
            let n = self.core.text_of(p.module.imports[i].local);
            return self.ref_err(&format!("Cannot access '{n}' before initialization"));
        }
        Ok(v)
    }
    pub fn import_meta(&mut self, p: &Rc<Program>) -> Res {
        let Some(m) = self.module_list.iter().find(|m| Rc::ptr_eq(&m.program, p)).cloned() else { return Ok(UNDEFINED) };
        if m.meta.get().is_undef() {
            let o = self.object_of(Class::Object, None, Data::None);
            let u = self.str(&m.address);
            self.put_name(o, "url", u, ALL);
            let (address, realm) = (m.address.clone(), m.realm);
            let f = self.host_function("resolve", 1, Rc::new(move |vm, _, args| {
                let want = vm.to_text(args.get(0))?;
                match vm.host.resolve(&want, &address, realm) {
                    Ok(u) => Ok(vm.str(&u)),
                    Err(e) => vm.type_err(&e),
                }
            }));
            self.put_name(o, "resolve", Value::obj(f), ALL);
            m.meta.set(Value::obj(o));
        }
        Ok(m.meta.get())
    }

    /// `import(name)`: a promise for the module.
    pub fn dynamic_import(&mut self, name: Value, options: Value, from: &str) -> Res {
        let p = self.new_promise();
        match self.import_now(name, options, from) {
            Ok((ns, done)) => {
                let give = self.host_function("", 1, Rc::new(|vm, _, _| Ok(vm.callee.as_obj().native().unwrap().data[0])));
                give.native().unwrap().data.push(ns);
                self.promise_then(done.as_obj(), Value::obj(give), UNDEFINED, Value::obj(p));
            }
            Err(e) => self.reject_promise(p, e),
        }
        Ok(Value::obj(p))
    }
    fn import_now(&mut self, name: Value, options: Value, from: &str) -> Res<(Value, Value)> {
        let want = self.to_text(name)?;
        let json = self.wants_json(options)?;
        let m = self.need_module(&want, from, json)?;
        let done = self.evaluate(&m)?;
        Ok((self.namespace(&m), done))
    }

    /// Do the options of an import say `with: { type: "json" }`?
    fn wants_json(&mut self, options: Value) -> Res<bool> {
        if options.is_undef() {
            return Ok(false);
        }
        let Some(o) = options.to_obj() else { return self.type_err("The second argument of import() must be an object") };
        let with = self.get_name(o, "with")?;
        if with.is_undef() {
            return Ok(false);
        }
        let Some(w) = with.to_obj() else { return self.type_err("The 'with' option of import() must be an object") };
        let mut json = false;
        for k in self.own_keys(w)? {
            let v = self.get(w, k)?;
            if self.core.text_of(k) != "type" || !v.is_str() || v.as_str().to_string() != "json" {
                return self.type_err("Import attribute is not supported");
            }
            json = true;
        }
        Ok(json)
    }

    // The object of a namespace.

    pub(crate) fn namespace_find(&self, o: Gc<Obj>, k: Key) -> Option<(Value, u32)> {
        o.namespace()?.names.iter().find(|n| n.0 == k).map(|n| (n.1, n.2))
    }
    pub fn namespace_get(&mut self, o: Gc<Obj>, k: Key) -> Res {
        match self.namespace_find(o, k) {
            Some((v, WHOLE)) => Ok(v),
            Some((e, s)) => {
                let v = e.as_env().get(s as usize);
                if v.is_empty() {
                    let n = self.core.text_of(k);
                    return self.ref_err(&format!("Cannot access '{n}' before initialization"));
                }
                Ok(v)
            }
            None => Ok(self.plain_own(o, k).map_or(UNDEFINED, |d| d.value)),
        }
    }
    pub fn namespace_own(&mut self, o: Gc<Obj>, k: Key) -> Res<Option<Desc>> {
        if self.namespace_find(o, k).is_none() {
            return Ok(self.plain_own(o, k));
        }
        Ok(Some(Desc::data(self.namespace_get(o, k)?, WRITABLE | ENUMERABLE)))
    }
    pub fn namespace_define(&mut self, o: Gc<Obj>, k: Key, d: Desc) -> Res<bool> {
        use crate::object::*;
        let Some(old) = self.namespace_own(o, k)? else { return Ok(false) };
        let differs = |h: u8, f: u8| d.has & h != 0 && (d.flags ^ old.flags) & f != 0;
        if d.is_accessor() || differs(HAS_CONFIGURABLE, CONFIGURABLE) || differs(HAS_ENUMERABLE, ENUMERABLE) || differs(HAS_WRITABLE, WRITABLE) {
            return Ok(false);
        }
        Ok(d.has & HAS_VALUE == 0 || self.same_value(d.value, old.value))
    }
    pub fn namespace_keys(&mut self, o: Gc<Obj>) -> Vec<Key> {
        let mut out: Vec<Key> = o.namespace().map_or(Vec::new(), |n| n.names.iter().map(|n| n.0).collect());
        out.push(sym::TO_STRING_TAG);
        out
    }

    // Eval.

    /// `eval(source)` from inside a function: `scope` of the running code, whose cell is `env`.
    pub fn direct_eval(&mut self, x: Value, scope: ScopeId, env: Value) -> Res {
        if !x.is_str() {
            return Ok(x);
        }
        let f = self.frames.last().unwrap();
        let code = unsafe { &*f.code };
        let (outer, strict) = ((code.program.clone(), scope), code.strict);
        let p = self.parse(x.as_str().chars().units(), "eval", Options { module: false, strict, outer: Some(outer.clone()), eval: true })?;
        if !p.scopes[0].strict {
            self.declare_eval(&p, outer, env)?;
        }
        self.run_program(p, env, self.realm.this)
    }
    /// `eval` called in any other way: as a script of its own.
    pub fn indirect_eval(&mut self, x: Value) -> Res {
        if !x.is_str() {
            return Ok(x);
        }
        let p = self.parse(x.as_str().chars().units(), "eval", Options { module: false, strict: false, outer: None, eval: true })?;
        if !p.scopes[0].strict {
            self.declare_in_global(&p)?;
        }
        self.run_program(p, UNDEFINED, self.realm.this)
    }
    fn declare_in_global(&mut self, p: &Program) -> Res<()> {
        let global = self.realm.global;
        for d in p.scopes[0].vars.iter().filter(|d| matches!(d.kind, Kind::Var | Kind::Func)) {
            if self.realm.lex_map.contains_key(&d.name) {
                let n = self.core.text_of(d.name);
                return self.syntax_err(&format!("Identifier '{n}' has already been declared"));
            }
            if self.get_own(global, d.name)?.is_none() {
                self.put(global, d.name, UNDEFINED, ALL);
            }
        }
        Ok(())
    }
    /// Variables of a sloppy `eval` belong to the function around it.
    fn declare_eval(&mut self, p: &Program, outer: (Rc<Program>, ScopeId), mut env: Value) -> Res<()> {
        let names: Vec<Key> = p.scopes[0].vars.iter().filter(|d| matches!(d.kind, Kind::Var | Kind::Func)).map(|d| d.name).collect();
        let mut at = Some(outer);
        while let Some((prog, scope)) = at {
            let mut s = Some(scope);
            while let Some(i) = s {
                let sc = &prog.scopes[i as usize];
                let own = sc.cells > 0 && sc.kind != ScopeKind::Script;
                for n in &names {
                    if sc.map.get(n).is_some_and(|&i| sc.vars[i as usize].kind.lexical()) {
                        let n = self.core.text_of(*n);
                        return self.syntax_err(&format!("Identifier '{n}' has already been declared"));
                    }
                }
                if let Some(&w) = sc.map.get(&a::WITH_OBJ).filter(|_| sc.kind != ScopeKind::With) {
                    if let Some(slot) = sc.vars[w as usize].slot {
                        let o = env.as_env().get(slot as usize).as_obj();
                        for n in names {
                            // A variable or parameter of the function serves as it is.
                            if !sc.map.contains_key(&n) && self.get_own(o, n)?.is_none() {
                                self.put(o, n, UNDEFINED, ALL);
                            }
                        }
                        return Ok(());
                    }
                }
                if own {
                    env = env.as_env().parent;
                }
                s = sc.parent;
            }
            at = prog.outer.clone();
        }
        self.declare_in_global(p)
    }
}

impl Module {
    /// Is this one in the middle of running, below the other in a circle?
    fn running_below(&self, m: &Rc<Module>) -> bool {
        fn reaches(from: &Module, to: *const Module, seen: &mut Vec<*const Module>) -> bool {
            if std::ptr::eq(from, to) {
                return true;
            }
            if seen.contains(&(from as *const Module)) {
                return false;
            }
            seen.push(from);
            from.needs.borrow().iter().any(|n| reaches(n, to, seen))
        }
        let _ = State::Done;
        reaches(self, Rc::as_ptr(m), &mut Vec::new())
    }
}

impl Vm {
    /// Run source as a module; the errors of its first run come back at once.
    pub fn eval_module(&mut self, text: &str, name: &str) -> Res {
        let m = self.load_module(name, name, text.encode_utf16().collect())?;
        let done = self.evaluate(&m)?;
        if !m.error.get().is_empty() {
            if let Some(p) = done.as_obj().promise() {
                p.handled = true;
            }
            return Err(m.error.get());
        }
        let _ = P::Object;
        Ok(done)
    }
}
