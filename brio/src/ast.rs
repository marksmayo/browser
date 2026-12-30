//! The syntax tree, and the scopes that the parser found in it.

use crate::atoms::QuickMap;
use crate::value::Key;
use std::cell::OnceCell;
use std::rc::Rc;

pub type ScopeId = u32;
/// An offset in the source.
pub type Pos = u32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum BinOp {
    Add, Sub, Mul, Div, Mod, Exp, BitAnd, BitOr, BitXor, Shl, Shr, UShr,
    Eq, Ne, SEq, SNe, Lt, Le, Gt, Ge, In, InstanceOf,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LogOp { And, Or, Nullish }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UnOp { Neg, Plus, Not, BitNot, TypeOf, Void, Delete }

pub struct Quasi {
    /// None where an escape made no sense, which only tags may see.
    pub cooked: Option<Key>,
    pub raw: Key,
}

pub enum Expr {
    Num(f64),
    Str(Key),
    Big(String),
    Null,
    Bool(bool),
    /// The place of an array element that is not there.
    Hole,
    Regex(Key, Key),
    Template(Vec<Key>, Vec<Expr>),
    Tagged(Box<Expr>, Rc<Vec<Quasi>>, Vec<Expr>, Pos),
    Var(Key, Pos),
    Array(Vec<Expr>),
    Object(Vec<Prop>),
    Func(Rc<Func>),
    Class(Box<ClassDef>),
    Unary(UnOp, Box<Expr>, Pos),
    /// Prefix, by how much, of what.
    Update(bool, i32, Box<Expr>, Pos),
    Bin(BinOp, Box<Expr>, Box<Expr>, Pos),
    Log(LogOp, Box<Expr>, Box<Expr>),
    Assign(Box<Pat>, Box<Expr>, Pos),
    AssignOp(BinOp, Box<Expr>, Box<Expr>, Pos),
    AssignLog(LogOp, Box<Expr>, Box<Expr>, Pos),
    Cond(Box<Expr>, Box<Expr>, Box<Expr>),
    /// Whether `?.` stands before the arguments.
    Call(Box<Expr>, Vec<Expr>, bool, Pos),
    New(Box<Expr>, Vec<Expr>, Pos),
    Member(Box<Expr>, Key, bool, Pos),
    Index(Box<Expr>, Box<Expr>, bool, Pos),
    Private(Box<Expr>, Key, bool, Pos),
    SuperMember(Key, Pos),
    SuperIndex(Box<Expr>, Pos),
    SuperCall(Vec<Expr>, Pos),
    /// Where a chain with `?.` in it ends.
    Chain(Box<Expr>),
    Seq(Vec<Expr>),
    Spread(Box<Expr>),
    Yield(Option<Box<Expr>>, Pos),
    YieldStar(Box<Expr>, Pos),
    Await(Box<Expr>, Pos),
    PrivateIn(Key, Box<Expr>, Pos),
    ImportMeta,
    Import(Box<Expr>, Option<Box<Expr>>, Pos),
    /// `{a = 1}` where a pattern may yet turn out to be meant.
    Cover(Box<Pat>, Pos),
}

pub enum PropKey {
    Name(Key),
    Computed(Expr),
    Private(Key),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PropKind { Value, Method, Get, Set, Proto, Spread, Shorthand }

pub struct Prop {
    pub key: PropKey,
    pub value: Expr,
    pub kind: PropKind,
}

pub struct Elem {
    pub pat: Pat,
    pub default: Option<Expr>,
    /// Where it ends; of parameters only.
    pub end: Pos,
}

pub enum Pat {
    Name(Key, Pos),
    /// Something else that can be assigned to.
    Expr(Expr),
    Array(Vec<Option<Elem>>, Option<Box<Pat>>, Pos),
    Object(Vec<(PropKey, Elem)>, Option<Box<Pat>>, Pos),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VarKind { Var, Let, Const }

pub struct Block {
    pub scope: ScopeId,
    pub body: Vec<Stmt>,
}

pub enum Stmt {
    Empty,
    Expr(Expr),
    Var(VarKind, Vec<(Pat, Option<Expr>)>),
    /// Made at the top of its scope. The flag: where it stands, copy it to the variable of the function too.
    Func(Rc<Func>, bool),
    Class(Box<ClassDef>),
    Return(Option<Expr>, Pos),
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    For { scope: ScopeId, init: Option<Box<Stmt>>, test: Option<Expr>, step: Option<Expr>, body: Box<Stmt> },
    ForIn { scope: ScopeId, kind: Option<VarKind>, pat: Pat, init: Option<Expr>, of: Expr, body: Box<Stmt>, pos: Pos },
    ForOf { scope: ScopeId, kind: Option<VarKind>, pat: Pat, of: Expr, body: Box<Stmt>, wait: bool, pos: Pos },
    While(Expr, Box<Stmt>),
    DoWhile(Box<Stmt>, Expr),
    Break(Option<Key>),
    Continue(Option<Key>),
    Throw(Expr, Pos),
    Try(Block, Option<(ScopeId, Option<Pat>, Block)>, Option<Block>),
    Switch(Expr, ScopeId, Vec<(Option<Expr>, Vec<Stmt>)>),
    Block(Block),
    Labeled(Vec<Key>, Box<Stmt>),
    With(Expr, ScopeId, Box<Stmt>, Pos),
    /// A field of the object being made. The name may be a variable of the class.
    Field(PropKey, Option<Expr>),
    /// A private method of it: its kind, name, and the variable that holds the function.
    PrivateMember(MemberKind, Key, Key),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MemberKind {
    Method,
    Get,
    Set,
    /// The computed name of a field, to be kept until objects are made.
    Key,
}

pub struct Member {
    pub fixed: bool,
    pub kind: MemberKind,
    pub key: PropKey,
    pub func: Option<Rc<Func>>,
    /// The variable of the class to keep the key or the private method in.
    pub var: Key,
}

pub struct ClassDef {
    pub name: Option<Key>,
    /// Where the name and the private names live.
    pub scope: ScopeId,
    pub parent: Option<Expr>,
    pub ctor: Option<Rc<Func>>,
    pub members: Vec<Member>,
    /// Sets up the fields of a new object.
    pub init: Option<Rc<Func>>,
    /// Sets up the static fields and runs the static blocks.
    pub fixed_init: Option<Rc<Func>>,
    pub start: Pos,
    pub end: Pos,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FuncKind { Normal, Arrow, Method, Accessor, Ctor, DerivedCtor, Field, Script, Module, Eval }

pub struct Func {
    pub name: OnceCell<Key>,
    pub kind: FuncKind,
    pub is_async: bool,
    pub is_gen: bool,
    pub strict: bool,
    pub params: Vec<Elem>,
    pub rest: Option<Pat>,
    /// How many arguments it says it expects.
    pub length: u32,
    pub scope: ScopeId,
    /// The scope of the body where parameters with expressions need their own.
    pub body_scope: ScopeId,
    pub body: Vec<Stmt>,
    /// An arrow function that is one expression.
    pub value: Option<Expr>,
    pub start: Pos,
    pub end: Pos,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Var, Param, Func, Let, Const, Class,
    /// The name of a function expression inside it.
    FuncName,
    Catch,
    /// `this` and its like.
    Pseudo,
    Private,
    Import,
}

impl Kind {
    pub fn lexical(self) -> bool {
        matches!(self, Kind::Let | Kind::Const | Kind::Class)
    }
}

#[derive(Clone)]
pub struct Decl {
    pub name: Key,
    pub kind: Kind,
    pub pos: Pos,
    /// Used by an inner function, so it lives in the scope's cell, in this slot.
    pub slot: Option<u32>,
    /// It may be looked at before its declaration has run.
    pub early: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ScopeKind { Script, Module, Eval, Func, Arrow, Body, Block, Switch, Class, With }

pub struct Scope {
    pub parent: Option<ScopeId>,
    pub kind: ScopeKind,
    pub vars: Vec<Decl>,
    pub map: QuickMap<Key, u32>,
    /// How many variables live in a cell; none, no cell.
    pub cells: u32,
    /// There is a direct `eval` in here, so any name may be used.
    pub eval: bool,
    pub strict: bool,
    /// Its parameters or `arguments` are written to, which each shows in the other.
    pub writes: bool,
    /// Function declarations of the scope, to be made when it is entered.
    pub funcs: Vec<Rc<Func>>,
    /// Names that a `var` in here declares further out.
    pub lifted: Vec<Key>,
}

impl Scope {
    pub fn is_func(&self) -> bool {
        matches!(self.kind, ScopeKind::Func | ScopeKind::Arrow | ScopeKind::Script | ScopeKind::Module | ScopeKind::Eval)
    }
}

pub struct ImportEntry {
    pub from: u32,
    /// None: the whole module.
    pub name: Option<Key>,
    pub local: Key,
}

pub enum ExportEntry {
    Local { name: Key, local: Key },
    From { name: Key, from: u32, what: Option<Key> },
    Star(u32),
}

#[derive(Default)]
pub struct ModuleInfo {
    /// Names of modules, and whether each is to be read as JSON.
    pub requests: Vec<(Key, bool)>,
    pub imports: Vec<ImportEntry>,
    pub exports: Vec<ExportEntry>,
    pub has_await: bool,
    /// Where the imports lead: a scope and a slot in it, or a value.
    pub links: std::cell::RefCell<Vec<(crate::value::Value, u32)>>,
}

/// A piece of source, parsed.
pub struct Program {
    pub source: Rc<Source>,
    pub scopes: Vec<Scope>,
    pub main: Option<Rc<Func>>,
    /// Of code given to a direct `eval`: the program and scope that it is in.
    pub outer: Option<(Rc<Program>, ScopeId)>,
    pub module: ModuleInfo,
}

pub struct Source {
    pub text: Vec<u16>,
    pub name: String,
    lines: OnceCell<Vec<u32>>,
}

impl Source {
    pub fn new(text: Vec<u16>, name: &str) -> Source {
        Source { text, name: name.to_string(), lines: OnceCell::new() }
    }
    /// Line and column of an offset, from 1.
    pub fn place(&self, pos: Pos) -> (usize, usize) {
        let lines = self.lines.get_or_init(|| {
            let mut v = vec![0];
            v.extend(self.text.iter().enumerate().filter(|(_, c)| **c == 10).map(|(i, _)| i as u32 + 1));
            v
        });
        let l = lines.partition_point(|&s| s <= pos) - 1;
        (l + 1, (pos - lines[l]) as usize + 1)
    }
}
