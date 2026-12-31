//! Brio, a JavaScript engine written from scratch: a parser, a compiler to bytecode for a machine
//! with registers, an interpreter with inline caches, a garbage collector and the built-in objects.

pub mod pool;
pub mod ast;
pub mod atoms;
pub mod bigint;
pub mod builtins;
pub mod code;
pub mod compiler;
pub mod convert;
pub mod heap;
pub mod interp;
pub mod jit;
pub mod lexer;
pub mod module;
pub mod normal;
pub mod number;
pub mod object;
pub mod parser;
pub mod realm;
pub mod regex;
pub mod value;
pub mod vm;

pub use value::{Args, Gc, Key, Obj, Res, Value};
pub use vm::Vm;
