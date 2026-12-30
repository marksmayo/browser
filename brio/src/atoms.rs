//! Property names, variable names and keywords as numbers. The ones the engine itself asks for
//! have a constant.

use crate::heap::{Heap, LIVE};
use crate::value::*;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// A quick hash for the short keys of the engine's own tables.
#[derive(Default, Clone, Copy)]
pub struct Quick(u64);

impl Hasher for Quick {
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 29)
    }
    fn write(&mut self, b: &[u8]) {
        for c in b.chunks(8) {
            let mut w = [0u8; 8];
            w[..c.len()].copy_from_slice(c);
            self.write_u64(u64::from_le_bytes(w));
        }
    }
    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    fn write_u32(&mut self, v: u32) {
        self.write_u64(v as u64);
    }
    fn write_usize(&mut self, v: usize) {
        self.write_u64(v as u64);
    }
}

pub type QuickMap<K, V> = HashMap<K, V, BuildHasherDefault<Quick>>;
pub type QuickSet<K> = std::collections::HashSet<K, BuildHasherDefault<Quick>>;

pub struct Atoms {
    map: QuickMap<Box<[u16]>, u32>,
    /// The string or symbol of each atom.
    pub list: Vec<Value>,
}

macro_rules! atoms {
    ($($name:ident $text:literal,)*) => {
        #[allow(non_camel_case_types, dead_code, clippy::upper_case_acronyms)]
        #[repr(u32)]
        enum Nth { NONE, $($name,)* COUNT }
        #[allow(dead_code)]
        pub mod a {
            use super::*;
            $(pub const $name: Key = Key(Nth::$name as u32);)*
        }
        const TEXTS: &[&str] = &[$($text,)*];
        const COUNT: u32 = Nth::COUNT as u32;
    };
}

atoms! {
    // Words that cannot be names, then those that sometimes cannot: the lexer goes by the order.
    BREAK "break", CASE "case", CATCH "catch", CLASS "class", CONST "const", CONTINUE "continue", DEBUGGER "debugger",
    DEFAULT "default", DELETE "delete", DO "do", ELSE "else", ENUM "enum", EXPORT "export", EXTENDS "extends", FALSE "false",
    FINALLY "finally", FOR "for", FUNCTION "function", IF "if", IMPORT "import", IN "in", INSTANCEOF "instanceof", NEW "new",
    NULL "null", RETURN "return", SUPER "super", SWITCH "switch", THIS "this", THROW "throw", TRUE "true", TRY "try",
    TYPEOF "typeof", VAR "var", VOID "void", WHILE "while", WITH "with",
    IMPLEMENTS "implements", INTERFACE "interface", LET "let", PACKAGE "package", PRIVATE "private", PROTECTED "protected",
    PUBLIC "public", STATIC "static", YIELD "yield",
    AWAIT "await", ASYNC "async", OF "of", GET "get", SET "set", AS "as", FROM "from", META "meta", TARGET "target",
    EVAL "eval", ARGUMENTS "arguments", UNDEFINED "undefined", NAN "NaN", INFINITY "Infinity",
    // Variables that scripts cannot name.
    NEW_TARGET "%new.target", HOME "%home", CALLEE "%callee", WITH_OBJ "%with", FIELDS "%fields", STAR_DEFAULT "*default*",
    EMPTY "", ANONYMOUS "anonymous",
    LENGTH "length", PROTOTYPE "prototype", CONSTRUCTOR "constructor", NAME "name", MESSAGE "message", STACK "stack", CAUSE "cause",
    ERRORS "errors", TO_STRING "toString", VALUE_OF "valueOf", TO_JSON "toJSON", JOIN "join", PROTO "__proto__", CALLER "caller",
    VALUE "value", WRITABLE "writable", ENUMERABLE "enumerable", CONFIGURABLE "configurable", DONE "done", NEXT "next",
    THROW_ "throw ", INDEX "index", INPUT "input", GROUPS "groups", INDICES "indices", LAST_INDEX "lastIndex", SOURCE "source",
    FLAGS "flags", GLOBAL "global", IGNORE_CASE "ignoreCase", MULTILINE "multiline", DOT_ALL "dotAll", UNICODE "unicode",
    UNICODE_SETS "unicodeSets", STICKY "sticky", HAS_INDICES "hasIndices", EXEC "exec", RAW "raw", THEN "then", RESOLVE "resolve",
    PROMISE "promise", REJECT "reject", STATUS "status", REASON "reason", ADD "add", HAS "has", KEYS "keys", SIZE "size",
    APPLY "apply", CONSTRUCT "construct", DEFINE_PROPERTY "defineProperty", DELETE_PROPERTY "deleteProperty",
    GET_OWN_PROPERTY_DESCRIPTOR "getOwnPropertyDescriptor", GET_PROTOTYPE_OF "getPrototypeOf", IS_EXTENSIBLE "isExtensible",
    OWN_KEYS "ownKeys", PREVENT_EXTENSIONS "preventExtensions", SET_PROTOTYPE_OF "setPrototypeOf", PROXY "proxy", REVOKE "revoke",
    CALLEE_ "callee", NUMBER "number", STRING "string", BOOLEAN "boolean", SYMBOL "symbol", OBJECT "object", BIGINT "bigint",
    TO_ISO_STRING "toISOString", BYTE_LENGTH "byteLength", BYTE_OFFSET "byteOffset", BUFFER "buffer", MAX_BYTE_LENGTH "maxByteLength",
    WITH_RESOLVERS "withResolvers", USE_STRICT "use strict", USING "using", A "a", B "b", ZERO "0", ONE "1",
}

/// The first atom that is only reserved in strict code, the first that never is.
pub const STRICT_WORDS: Key = a::IMPLEMENTS;
pub const FREE_WORDS: Key = a::AWAIT;

/// The well-known symbols, in the order of their atoms after the constants above.
macro_rules! symbols {
    ($($name:ident $text:literal,)*) => {
        #[allow(non_camel_case_types, dead_code)]
        #[repr(u32)]
        enum SymNth { $($name,)* }
        #[allow(dead_code)]
        pub mod sym {
            use super::*;
            $(pub const $name: Key = Key(COUNT + SymNth::$name as u32);)*
        }
        pub const SYMBOLS: &[&str] = &[$($text,)*];
    };
}

symbols! {
    ITERATOR "iterator", ASYNC_ITERATOR "asyncIterator", HAS_INSTANCE "hasInstance", TO_PRIMITIVE "toPrimitive",
    TO_STRING_TAG "toStringTag", SPECIES "species", IS_CONCAT_SPREADABLE "isConcatSpreadable", UNSCOPABLES "unscopables",
    MATCH "match", MATCH_ALL "matchAll", REPLACE "replace", SEARCH "search", SPLIT "split",
}

/// The heap and the names in it: what the parser needs of the machine.
pub struct Core {
    pub heap: Heap,
    pub atoms: Atoms,
}

impl Core {
    pub fn new() -> Core {
        let mut c = Core { heap: Heap::new(), atoms: Atoms { map: QuickMap::default(), list: vec![EMPTY] } };
        for t in TEXTS {
            let units: Vec<u16> = t.encode_utf16().collect();
            c.add(&units);
        }
        debug_assert_eq!(c.atoms.list.len() as u32, COUNT);
        for s in SYMBOLS {
            let about = c.text(&format!("Symbol.{s}"));
            c.symbol(Value::str(about), false);
        }
        c
    }

    fn add(&mut self, units: &[u16]) -> Key {
        let k = Key(self.atoms.list.len() as u32);
        let mut s = self.units(units);
        // One that looks like an index is that as a key.
        s.key = index_of(units).map_or(k, Key::index);
        self.atoms.list.push(Value::str(s));
        self.atoms.map.insert(units.into(), k.0);
        k
    }

    /// The name with this text. Text that looks like an array index gives the index.
    pub fn intern(&mut self, units: &[u16]) -> Key {
        if let Some(i) = index_of(units) {
            return Key::index(i);
        }
        self.atom(units)
    }

    /// The name with this text, whatever it looks like.
    pub fn atom(&mut self, units: &[u16]) -> Key {
        match self.atoms.map.get(units) {
            Some(&i) => Key(i),
            None => self.add(units),
        }
    }

    pub fn intern_str(&mut self, s: &str) -> Key {
        let units: Vec<u16> = s.encode_utf16().collect();
        self.intern(&units)
    }

    pub fn symbol(&mut self, about: Value, private: bool) -> Gc<Sym> {
        let key = Key(self.atoms.list.len() as u32);
        let s = self.heap.syms.alloc(Sym { mark: LIVE, private, key, about });
        self.atoms.list.push(Value::sym(s));
        s
    }

    pub fn is_symbol(&self, k: Key) -> bool {
        !k.is_index() && self.atoms.list[k.0 as usize].is_sym()
    }
    pub fn is_private(&self, k: Key) -> bool {
        !k.is_index() && self.atoms.list[k.0 as usize].is_sym() && self.atoms.list[k.0 as usize].as_sym().private
    }

    /// The text of a name.
    pub fn text_of(&self, k: Key) -> String {
        if k.is_index() {
            return k.as_index().to_string();
        }
        let v = self.atoms.list[k.0 as usize];
        if v.is_str() {
            v.as_str().to_string()
        } else {
            let about = v.as_sym().about;
            if v.as_sym().private { about.as_str().to_string() } else { format!("Symbol({})", if about.is_str() { about.as_str().to_string() } else { String::new() }) }
        }
    }

    /// The key of a string.
    #[inline]
    pub fn key_of(&mut self, mut s: Gc<Str>) -> Key {
        if s.key != Key::NONE {
            return s.key;
        }
        let k = match s.chars() {
            Chars::Two(u) => self.intern(u),
            Chars::One(b) if b.len() <= 64 => {
                let mut buf = [0u16; 64];
                for (o, &c) in buf.iter_mut().zip(b) {
                    *o = c as u16;
                }
                self.intern(&buf[..b.len()])
            }
            c => self.intern(&c.units()),
        };
        s.key = k;
        k
    }

    /// The key of a string constant, which is an atom but may look like an index.
    pub fn key_of_plain(&mut self, s: Gc<Str>) -> Key {
        index_of(&s.chars().units()).map_or(s.key, Key::index)
    }

    pub fn units(&mut self, u: &[u16]) -> Gc<Str> {
        if u.iter().all(|&c| c < 256) {
            self.heap.str(Text::One(u.iter().map(|&c| c as u8).collect()), u.len())
        } else {
            self.heap.str(Text::Two(u.into()), u.len())
        }
    }

    pub fn text(&mut self, s: &str) -> Gc<Str> {
        if s.is_ascii() {
            self.heap.str(Text::One(s.as_bytes().into()), s.len())
        } else {
            let u: Vec<u16> = s.encode_utf16().collect();
            self.units(&u)
        }
    }
}

/// Text being put together: bytes, as long as they will do.
#[derive(Default)]
pub struct Joined {
    one: Vec<u8>,
    two: Vec<u16>,
    wide: bool,
}

impl Joined {
    pub fn new() -> Joined {
        Joined::default()
    }
    #[inline]
    pub fn push(&mut self, c: u16) {
        if self.wide {
            self.two.push(c);
        } else if c < 256 {
            self.one.push(c as u8);
        } else {
            self.widen();
            self.two.push(c);
        }
    }
    #[cold]
    fn widen(&mut self) {
        self.wide = true;
        self.two = Vec::with_capacity(self.one.len() * 2);
        self.two.extend(self.one.iter().map(|&c| c as u16));
        self.one = Vec::new();
    }
    #[inline]
    pub fn chars(&mut self, c: Chars) {
        match c {
            Chars::One(b) if !self.wide => self.one.extend_from_slice(b),
            Chars::One(b) => self.two.extend(b.iter().map(|&c| c as u16)),
            Chars::Two(u) => {
                if !self.wide {
                    self.widen();
                }
                self.two.extend_from_slice(u);
            }
        }
    }
    pub fn len(&self) -> usize {
        self.one.len() + self.two.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn append(&mut self, o: Joined) {
        self.chars(if o.wide { Chars::Two(&o.two) } else { Chars::One(&o.one) });
    }
    pub fn text(self, core: &mut Core) -> Gc<Str> {
        if self.wide { core.units(&self.two) } else { core.heap.str(Text::One(self.one.as_slice().into()), self.one.len()) }
    }
}

impl Default for Core {
    fn default() -> Self {
        Core::new()
    }
}

/// The array index that text is the usual form of, if below 2^31.
pub fn index_of(u: &[u16]) -> Option<u32> {
    if u.is_empty() || u.len() > 10 || (u[0] == b'0' as u16 && u.len() > 1) {
        return None;
    }
    let mut n = 0u64;
    for &c in u {
        if !(48..58).contains(&c) {
            return None;
        }
        n = n * 10 + (c - 48) as u64;
    }
    (n < 0x8000_0000).then_some(n as u32)
}
