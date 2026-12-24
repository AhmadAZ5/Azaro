//! JavaScript source to a syntax tree. Covers the ES2015+ subset listed in docs/Script Engine.md;
//! anything else is a clear "not supported" error, so the page falls back to its plain version.

use std::collections::HashMap;
use std::rc::Rc;

pub type Atom = u32;

/// Names as small numbers, so a variable lookup compares integers. One table per page.
pub struct Atoms {
    map: HashMap<Rc<str>, Atom>,
    names: Vec<Rc<str>>,
}

macro_rules! atoms {
    ($($id:ident = $s:expr),* $(,)?) => {
        #[allow(non_camel_case_types, clippy::upper_case_acronyms)]
        #[repr(u32)]
        enum AtomId { $($id),* }
        /// Atoms every page has, at fixed numbers.
        pub mod a { $(pub const $id: u32 = super::AtomId::$id as u32;)* }
        const FIXED: &[&str] = &[$($s),*];
    };
}
atoms! {
    LENGTH = "length", PROTOTYPE = "prototype", CONSTRUCTOR = "constructor", NAME = "name", MESSAGE = "message",
    ARGUMENTS = "arguments", UNDEFINED = "undefined", INDEX = "index", INPUT = "input", LAST_INDEX = "lastIndex",
    TYPE = "type", TARGET = "target", CURRENT_TARGET = "currentTarget", KEY = "key", VALUE = "value",
    TO_STRING = "toString", TO_JSON = "toJSON", BUBBLES = "bubbles", EVENT = "event",
}

impl Atoms {
    pub fn new() -> Atoms {
        let mut t = Atoms { map: HashMap::new(), names: Vec::new() };
        for s in FIXED {
            t.get(s);
        }
        t
    }
    pub fn get(&mut self, s: &str) -> Atom {
        if let Some(&a) = self.map.get(s) {
            return a;
        }
        let rc: Rc<str> = s.into();
        self.names.push(rc.clone());
        self.map.insert(rc, self.names.len() as u32 - 1);
        self.names.len() as u32 - 1
    }
    pub fn name(&self, a: Atom) -> Rc<str> {
        self.names[a as usize].clone()
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Op {
    Add, Sub, Mul, Div, Rem, Pow, BitAnd, BitOr, BitXor, Shl, Shr, UShr,
    Eq, Ne, SEq, SNe, Lt, Gt, Le, Ge, In, InstanceOf,
    And, Or, Nullish,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Un { Neg, Plus, Not, BitNot, TypeOf, Void, Delete }

pub enum Expr {
    Num(f64),
    Str(Rc<String>),
    Tpl(Vec<Rc<String>>, Vec<Expr>),
    Regex(Rc<String>, Rc<String>),
    Ident(Atom),
    This,
    /// an empty place in an array
    Hole,
    Null,
    Bool(bool),
    Array(Vec<Expr>),
    Object(Vec<(Key, Expr)>),
    Func(Rc<Func>),
    Unary(Un, Box<Expr>),
    /// prefix, plus one or minus one, target
    Update(bool, f64, Box<Expr>),
    Binary(Op, Box<Expr>, Box<Expr>),
    Assign(Option<Op>, Box<Pat>, Box<Expr>),
    Cond(Box<Expr>, Box<Expr>, Box<Expr>),
    Call(Box<Expr>, Vec<Expr>, bool),
    New(Box<Expr>, Vec<Expr>),
    Member(Box<Expr>, Atom, bool),
    Index(Box<Expr>, Box<Expr>, bool),
    /// the end of an `a?.b.c` chain: a missing link makes the whole chain undefined
    Chain(Box<Expr>),
    Spread(Box<Expr>),
    Seq(Vec<Expr>),
}

pub enum Key { Name(Atom), Computed(Expr), Spread }

pub enum Pat {
    Ident(Atom),
    Expr(Expr),
    Array(Vec<Option<(Pat, Option<Expr>)>>, Option<Box<Pat>>),
    Object(Vec<(Key, Pat, Option<Expr>)>, Option<Box<Pat>>),
}

#[derive(Clone, Copy, PartialEq)]
pub enum DeclKind { Var, Let, Const }

/// let and const names, true for const
pub type Lex = Vec<(Atom, bool)>;

pub enum Stmt {
    Expr(Expr),
    Decl(DeclKind, Vec<(Pat, Option<Expr>)>),
    Block(Block),
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    /// `closure` is set when a function inside could keep a loop variable alive
    For { lex: Lex, init: Option<Box<Stmt>>, test: Option<Expr>, step: Option<Expr>, body: Box<Stmt>, closure: bool },
    /// `for (x of y)` when `of` is true, `for (x in y)` otherwise
    ForEach { kind: Option<DeclKind>, lex: Lex, pat: Pat, iter: Expr, of: bool, body: Box<Stmt> },
    While(Expr, Box<Stmt>),
    DoWhile(Box<Stmt>, Expr),
    Switch(Expr, Vec<(Option<Expr>, Vec<Stmt>)>, Scope),
    Try(Block, Option<(Option<Pat>, Lex, Block)>, Option<Block>),
    Return(Option<Expr>),
    Throw(Expr),
    Break,
    Continue,
    Empty,
}

#[derive(Default)]
pub struct Scope {
    pub lex: Lex,
    pub funcs: Vec<Rc<Func>>,
}

pub struct Block {
    pub scope: Scope,
    pub body: Vec<Stmt>,
}

pub struct Func {
    pub name: Atom,
    pub params: Vec<(Pat, Option<Expr>)>,
    pub rest: Option<Pat>,
    pub vars: Vec<Atom>,
    pub body: Block,
    pub arrow: bool,
    pub uses_args: bool,
    /// a named function expression can call itself by its name
    pub self_ref: bool,
}

#[derive(Clone, PartialEq, Debug)]
enum Tok {
    Eof,
    Num(f64),
    Str(String),
    Word(Atom),
    P(&'static str),
    Regex(String, String),
    /// a template literal starts; the parser reads its pieces
    Tick,
}

#[derive(Clone)]
struct LexState {
    pos: usize,
    tok: Tok,
    start: usize,
    nl: bool,
    /// a `/` here divides instead of starting a regular expression
    after_value: bool,
}

// Deeper trees are refused: evaluating and freeing a tree both recurse.
const MAX_NEST: usize = 100;
const MAX_CHAIN: usize = 400;

struct Parser<'a> {
    src: &'a str,
    b: &'a [u8],
    atoms: &'a mut Atoms,
    l: LexState,
    nest: usize,
    chain: usize,
    funcs_seen: usize,
    vars: Vec<Vec<Atom>>,
    scopes: Vec<Scope>,
    args_used: Vec<bool>,
}

type R<T> = Result<T, String>;

const PUNCT: &[&str] = &[
    ">>>=", "...", "===", "!==", "**=", "<<=", ">>=", ">>>", "&&=", "||=", "??=", "=>", "==", "!=", "<=", ">=", "&&", "||", "??", "?.", "++",
    "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<", ">>", "**", "{", "}", "(", ")", "[", "]", ";", ",", "<", ">", "+", "-",
    "*", "/", "%", "&", "|", "^", "!", "~", "?", ":", "=", ".",
];

const RESERVED: &[&str] = &[
    "break", "case", "catch", "class", "const", "continue", "debugger", "default", "delete", "do", "else", "export", "extends", "finally",
    "for", "function", "if", "import", "in", "instanceof", "new", "return", "super", "switch", "this", "throw", "try", "typeof", "var",
    "void", "while", "with", "null", "true", "false", "enum", "yield", "await",
];

pub fn parse(src: &str, atoms: &mut Atoms) -> R<Func> {
    let mut p = Parser {
        src,
        b: src.as_bytes(),
        atoms,
        l: LexState { pos: 0, tok: Tok::Eof, start: 0, nl: false, after_value: false },
        nest: 0,
        chain: 0,
        funcs_seen: 0,
        vars: vec![Vec::new()],
        scopes: vec![Scope::default()],
        args_used: vec![false],
    };
    let mut body = Vec::new();
    let r = (|| {
        p.next()?;
        while p.l.tok != Tok::Eof {
            body.push(p.stmt()?);
        }
        Ok(())
    })();
    r.map_err(|e: String| format!("{e} (line {} of the script)", src[..p.l.start.min(src.len())].matches('\n').count() + 1))?;
    let (vars, scope) = (p.vars.pop().unwrap_or_default(), p.scopes.pop().unwrap_or_default());
    Ok(Func { name: a::UNDEFINED, params: vec![], rest: None, vars, body: Block { scope, body }, arrow: false, uses_args: false, self_ref: false })
}

fn id_start(c: char) -> bool { c.is_alphabetic() || c == '_' || c == '$' }
fn id_part(c: char) -> bool { c.is_alphanumeric() || matches!(c, '_' | '$' | '\u{200c}' | '\u{200d}') }

impl Parser<'_> {
    // ---------- tokens ----------

    fn next(&mut self) -> R<()> {
        let t = self.lex()?;
        self.l.after_value = match &t {
            Tok::Num(_) | Tok::Str(_) | Tok::Regex(..) => true,
            Tok::Word(w) => {
                let n = self.atoms.name(*w);
                !RESERVED.contains(&&*n) || matches!(&*n, "this" | "null" | "true" | "false")
            }
            Tok::P(p) => matches!(*p, ")" | "]" | "}"),
            _ => false,
        };
        self.l.tok = t;
        Ok(())
    }

    fn peek_char(&self) -> Option<char> {
        self.src.get(self.l.pos..).and_then(|s| s.chars().next())
    }

    fn lex(&mut self) -> R<Tok> {
        self.l.nl = false;
        while let Some(c) = self.peek_char() {
            let rest = &self.b[self.l.pos..];
            if c.is_whitespace() || c == '\u{feff}' {
                self.l.nl |= c == '\n';
                self.l.pos += c.len_utf8();
            } else if rest.starts_with(b"//") || rest.starts_with(b"<!--") {
                self.l.pos += rest.iter().position(|&b| b == b'\n').unwrap_or(rest.len());
            } else if rest.starts_with(b"/*") {
                let Some(e) = self.src[self.l.pos + 2..].find("*/") else { return Err("a comment never ends".into()) };
                self.l.nl |= self.src[self.l.pos..self.l.pos + 2 + e].contains('\n');
                self.l.pos += e + 4;
            } else {
                break;
            }
        }
        self.l.start = self.l.pos;
        let Some(c) = self.peek_char() else { return Ok(Tok::Eof) };
        if c.is_ascii_digit() || (c == '.' && self.b.get(self.l.pos + 1).is_some_and(u8::is_ascii_digit)) {
            return self.number();
        }
        if id_start(c) {
            let s = self.l.pos;
            while let Some(c) = self.peek_char().filter(|&c| id_part(c)) {
                self.l.pos += c.len_utf8();
            }
            return Ok(Tok::Word(self.atoms.get(&self.src[s..self.l.pos])));
        }
        if c == '"' || c == '\'' {
            self.l.pos += 1;
            let mut out = String::new();
            loop {
                match self.peek_char() {
                    None | Some('\n') => return Err("a string never ends".into()),
                    Some(q) if q == c => {
                        self.l.pos += 1;
                        return Ok(Tok::Str(out));
                    }
                    Some('\\') => self.escape(&mut out)?,
                    Some(ch) => {
                        out.push(ch);
                        self.l.pos += ch.len_utf8();
                    }
                }
            }
        }
        if c == '`' {
            self.l.pos += 1;
            return Ok(Tok::Tick);
        }
        if c == '/' && !self.l.after_value {
            return self.regex();
        }
        let rest = &self.src[self.l.pos..];
        for p in PUNCT {
            if rest.starts_with(p) {
                // `a?.5:b` is a conditional, not a chain
                if *p == "?." && self.b.get(self.l.pos + 2).is_some_and(u8::is_ascii_digit) {
                    continue;
                }
                self.l.pos += p.len();
                return Ok(Tok::P(p));
            }
        }
        Err(format!("unexpected character {c}"))
    }

    fn number(&mut self) -> R<Tok> {
        let s = self.l.pos;
        let radix = match (self.b[s], self.b.get(s + 1).map(u8::to_ascii_lowercase)) {
            (b'0', Some(b'x')) => 16,
            (b'0', Some(b'b')) => 2,
            (b'0', Some(b'o')) => 8,
            _ => 0,
        };
        if radix > 0 {
            self.l.pos += 2;
            let from = self.l.pos;
            let mut v = 0.0;
            while let Some(&c) = self.b.get(self.l.pos) {
                match (c as char).to_digit(radix) {
                    Some(d) => v = v * radix as f64 + d as f64,
                    None if c == b'_' => {}
                    None => break,
                }
                self.l.pos += 1;
            }
            return if self.l.pos > from { Ok(Tok::Num(v)) } else { Err("bad number".into()) };
        }
        let digits = |p: &mut usize, b: &[u8]| {
            while b.get(*p).is_some_and(|c| c.is_ascii_digit() || *c == b'_') {
                *p += 1;
            }
        };
        digits(&mut self.l.pos, self.b);
        if self.b.get(self.l.pos) == Some(&b'.') {
            self.l.pos += 1;
            digits(&mut self.l.pos, self.b);
        }
        if matches!(self.b.get(self.l.pos), Some(b'e' | b'E')) {
            let mut p = self.l.pos + 1;
            if matches!(self.b.get(p), Some(b'+' | b'-')) {
                p += 1;
            }
            if self.b.get(p).is_some_and(u8::is_ascii_digit) {
                digits(&mut p, self.b);
                self.l.pos = p;
            }
        }
        if self.peek_char().is_some_and(id_start) {
            return Err("bad number".into());
        }
        self.src[s..self.l.pos].replace('_', "").parse().map(Tok::Num).map_err(|_| "bad number".into())
    }

    /// At a backslash: appends what the escape stands for.
    fn escape(&mut self, out: &mut String) -> R<()> {
        self.l.pos += 1;
        let Some(c) = self.peek_char() else { return Err("a string never ends".into()) };
        self.l.pos += c.len_utf8();
        let src = self.src;
        let hex = |p: &mut usize, n: usize| -> R<u32> {
            let v = src.get(*p..*p + n).and_then(|h| u32::from_str_radix(h, 16).ok()).ok_or("bad escape in a string")?;
            *p += n;
            Ok(v)
        };
        let p = &mut self.l.pos;
        match c {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            'b' => out.push('\u{8}'),
            'f' => out.push('\u{c}'),
            'v' => out.push('\u{b}'),
            '0' => out.push('\0'),
            '\n' | '\r' => {}
            'x' => out.push(char::from_u32(hex(p, 2)?).unwrap_or('\u{fffd}')),
            'u' => {
                let v = if src[*p..].starts_with('{') {
                    let e = src[*p..].find('}').ok_or("bad escape in a string")?;
                    let v = u32::from_str_radix(&src[*p + 1..*p + e], 16).map_err(|_| "bad escape in a string")?;
                    *p += e + 1;
                    v
                } else {
                    let hi = hex(p, 4)?;
                    if (0xD800..0xDC00).contains(&hi) && src[*p..].starts_with("\\u") {
                        *p += 2;
                        let lo = hex(p, 4)?;
                        0x10000 + ((hi - 0xD800) << 10) + (lo.wrapping_sub(0xDC00) & 0x3FF)
                    } else {
                        hi
                    }
                };
                out.push(char::from_u32(v).unwrap_or('\u{fffd}'));
            }
            c => out.push(c),
        }
        Ok(())
    }

    fn regex(&mut self) -> R<Tok> {
        self.l.pos += 1;
        let s = self.l.pos;
        let mut class = false;
        loop {
            match self.peek_char() {
                None | Some('\n') => return Err("a regular expression never ends".into()),
                Some('\\') => self.l.pos += 1,
                Some('[') => class = true,
                Some(']') => class = false,
                Some('/') if !class => break,
                _ => {}
            }
            self.l.pos += self.peek_char().map_or(0, char::len_utf8);
        }
        let body = self.src[s..self.l.pos].to_string();
        self.l.pos += 1;
        let f = self.l.pos;
        while let Some(c) = self.peek_char().filter(|&c| id_part(c)) {
            self.l.pos += c.len_utf8();
        }
        Ok(Tok::Regex(body, self.src[f..self.l.pos].to_string()))
    }

    // ---------- helpers ----------

    fn is(&self, p: &str) -> bool {
        matches!(&self.l.tok, Tok::P(q) if *q == p)
    }
    fn eat(&mut self, p: &str) -> R<bool> {
        let hit = self.is(p);
        if hit {
            self.next()?;
        }
        Ok(hit)
    }
    fn expect(&mut self, p: &str) -> R<()> {
        if self.eat(p)? { Ok(()) } else { Err(format!("expected {p} but found {}", self.show())) }
    }
    fn show(&self) -> String {
        if self.l.tok == Tok::Eof {
            return "the end".into();
        }
        let s: String = self.src[self.l.start..].chars().take(12).collect();
        format!("\"{}\"", s.split_whitespace().next().unwrap_or(""))
    }
    fn word(&self) -> Option<Rc<str>> {
        if let Tok::Word(w) = self.l.tok { Some(self.atoms.name(w)) } else { None }
    }
    fn is_word(&self, w: &str) -> bool {
        self.word().is_some_and(|x| &*x == w)
    }
    fn eat_word(&mut self, w: &str) -> R<bool> {
        let hit = self.is_word(w);
        if hit {
            self.next()?;
        }
        Ok(hit)
    }
    fn plain_word(&self) -> bool {
        self.word().is_some_and(|w| !RESERVED.contains(&&*w))
    }
    fn semi(&mut self) -> R<()> {
        if self.eat(";")? || self.l.nl || self.is("}") || self.l.tok == Tok::Eof { Ok(()) } else { Err(format!("unexpected {}", self.show())) }
    }
    fn ident(&mut self) -> R<Atom> {
        match self.l.tok {
            Tok::Word(w) if self.plain_word() => {
                self.next()?;
                Ok(w)
            }
            _ => Err(format!("expected a name but found {}", self.show())),
        }
    }
    fn deeper<T>(&mut self, f: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        if self.nest >= MAX_NEST {
            return Err("the script is nested too deeply".into());
        }
        self.nest += 1;
        let saved = std::mem::replace(&mut self.chain, 0);
        let r = f(self);
        self.chain = saved;
        self.nest -= 1;
        r
    }
    fn link(&mut self) -> R<()> {
        self.chain += 1;
        if self.chain > MAX_CHAIN { Err("an expression is too long".into()) } else { Ok(()) }
    }
    fn note_arguments(&mut self, w: Atom) {
        if let Some(u) = self.args_used.last_mut().filter(|_| w == a::ARGUMENTS) {
            *u = true;
        }
    }
    fn declare(&mut self, kind: DeclKind, pat: &Pat) -> R<()> {
        let mut names = Vec::new();
        pat_names(pat, &mut names);
        for n in names {
            if kind == DeclKind::Var {
                if let Some(v) = self.vars.last_mut().filter(|v| !v.contains(&n)) {
                    v.push(n);
                }
            } else if let Some(sc) = self.scopes.last_mut() {
                if sc.lex.iter().any(|l| l.0 == n) {
                    return Err(format!("{} is declared twice", self.atoms.name(n)));
                }
                sc.lex.push((n, kind == DeclKind::Const));
            }
        }
        Ok(())
    }
    fn pop_scope(&mut self) -> Scope {
        self.scopes.pop().unwrap_or_default()
    }

    // ---------- statements ----------

    fn stmts(&mut self) -> R<Vec<Stmt>> {
        self.expect("{")?;
        let mut body = Vec::new();
        while !self.is("}") {
            if self.l.tok == Tok::Eof {
                return Err("a { is never closed".into());
            }
            body.push(self.stmt()?);
        }
        self.next()?;
        Ok(body)
    }

    fn block(&mut self) -> R<Block> {
        self.scopes.push(Scope::default());
        let body = self.stmts()?;
        Ok(Block { scope: self.pop_scope(), body })
    }

    fn stmt(&mut self) -> R<Stmt> {
        self.deeper(Self::stmt_inner)
    }

    fn decl_kind(&self) -> Option<DeclKind> {
        match self.word().as_deref() {
            Some("var") => Some(DeclKind::Var),
            Some("const") => Some(DeclKind::Const),
            Some("let") => Some(DeclKind::Let),
            _ => None,
        }
    }

    fn decl_list(&mut self, kind: DeclKind, no_in: bool) -> R<Vec<(Pat, Option<Expr>)>> {
        let mut list = Vec::new();
        loop {
            let p = self.binding()?;
            self.declare(kind, &p)?;
            let init = if self.eat("=")? { Some(name_func(self.assign(no_in)?, &p)) } else { None };
            list.push((p, init));
            if !self.eat(",")? {
                return Ok(list);
            }
        }
    }

    fn stmt_inner(&mut self) -> R<Stmt> {
        if self.is("{") {
            return Ok(Stmt::Block(self.block()?));
        }
        if self.eat(";")? {
            return Ok(Stmt::Empty);
        }
        if let Some(k) = self.decl_kind() {
            self.next()?;
            let l = self.decl_list(k, false)?;
            self.semi()?;
            return Ok(Stmt::Decl(k, l));
        }
        match self.word().as_deref() {
            Some("function") => {
                self.next()?;
                if self.is("*") {
                    return Err("generator functions are not supported".into());
                }
                let name = self.ident()?;
                let f = Rc::new(self.func(name, false)?);
                if let Some(s) = self.scopes.last_mut() {
                    s.funcs.push(f);
                }
                Ok(Stmt::Empty)
            }
            Some("if") => {
                self.next()?;
                let c = self.paren()?;
                let t = Box::new(self.stmt()?);
                let e = if self.eat_word("else")? { Some(Box::new(self.stmt()?)) } else { None };
                Ok(Stmt::If(c, t, e))
            }
            Some("for") => self.for_stmt(),
            Some("while") => {
                self.next()?;
                let c = self.paren()?;
                Ok(Stmt::While(c, Box::new(self.stmt()?)))
            }
            Some("do") => {
                self.next()?;
                let b = Box::new(self.stmt()?);
                if !self.eat_word("while")? {
                    return Err("expected while after do".into());
                }
                let c = self.paren()?;
                self.eat(";")?;
                Ok(Stmt::DoWhile(b, c))
            }
            Some("switch") => self.switch_stmt(),
            Some("try") => self.try_stmt(),
            Some("return") => {
                self.next()?;
                let v = if self.is(";") || self.is("}") || self.l.nl || self.l.tok == Tok::Eof { None } else { Some(self.expr()?) };
                self.semi()?;
                Ok(Stmt::Return(v))
            }
            Some("throw") => {
                self.next()?;
                let v = self.expr()?;
                self.semi()?;
                Ok(Stmt::Throw(v))
            }
            Some(w @ ("break" | "continue")) => {
                self.next()?;
                if !self.l.nl && matches!(self.l.tok, Tok::Word(_)) {
                    return Err("labels are not supported".into());
                }
                self.semi()?;
                Ok(if w == "break" { Stmt::Break } else { Stmt::Continue })
            }
            Some(w @ ("class" | "import" | "export" | "with" | "debugger")) => Err(format!("{w} is not supported")),
            _ => {
                let e = self.expr()?;
                if self.is(":") {
                    return Err("labels are not supported".into());
                }
                self.semi()?;
                Ok(Stmt::Expr(e))
            }
        }
    }

    fn switch_stmt(&mut self) -> R<Stmt> {
        self.next()?;
        let d = self.paren()?;
        self.expect("{")?;
        self.scopes.push(Scope::default());
        let mut cases = Vec::new();
        while !self.eat("}")? {
            let test = if self.eat_word("default")? {
                None
            } else if self.eat_word("case")? {
                Some(self.expr()?)
            } else {
                return Err(format!("expected case but found {}", self.show()));
            };
            self.expect(":")?;
            let mut body = Vec::new();
            while !self.is("}") && !self.is_word("case") && !self.is_word("default") {
                body.push(self.stmt()?);
            }
            cases.push((test, body));
        }
        Ok(Stmt::Switch(d, cases, self.pop_scope()))
    }

    fn try_stmt(&mut self) -> R<Stmt> {
        self.next()?;
        let b = self.block()?;
        let c = if self.eat_word("catch")? {
            self.scopes.push(Scope::default());
            let mut p = None;
            if self.eat("(")? {
                let b = self.binding()?;
                self.declare(DeclKind::Let, &b)?;
                self.expect(")")?;
                p = Some(b);
            }
            let lex = self.pop_scope().lex;
            Some((p, lex, self.block()?))
        } else {
            None
        };
        let f = if self.eat_word("finally")? { Some(self.block()?) } else { None };
        if c.is_none() && f.is_none() {
            return Err("try needs catch or finally".into());
        }
        Ok(Stmt::Try(b, c, f))
    }

    fn paren(&mut self) -> R<Expr> {
        self.expect("(")?;
        let e = self.expr()?;
        self.expect(")")?;
        Ok(e)
    }

    fn for_stmt(&mut self) -> R<Stmt> {
        self.next()?;
        self.expect("(")?;
        self.scopes.push(Scope::default());
        let before = self.funcs_seen;
        let mut init = None;
        if let Some(k) = self.decl_kind() {
            self.next()?;
            let save = self.l.clone();
            let p = self.binding()?;
            if self.is_word("of") || self.is_word("in") {
                self.declare(k, &p)?;
                return self.for_each(Some(k), p);
            }
            self.l = save;
            init = Some(Box::new(Stmt::Decl(k, self.decl_list(k, true)?)));
        } else if !self.is(";") {
            let e = self.expr_in(true)?;
            if self.is_word("of") || self.is_word("in") {
                let p = to_pat(e)?;
                return self.for_each(None, p);
            }
            init = Some(Box::new(Stmt::Expr(e)));
        }
        self.expect(";")?;
        let test = if self.is(";") { None } else { Some(self.expr()?) };
        self.expect(";")?;
        let step = if self.is(")") { None } else { Some(self.expr()?) };
        self.expect(")")?;
        let body = Box::new(self.stmt()?);
        let lex = self.pop_scope().lex;
        Ok(Stmt::For { lex, init, test, step, body, closure: self.funcs_seen > before })
    }

    fn for_each(&mut self, kind: Option<DeclKind>, pat: Pat) -> R<Stmt> {
        let of = self.is_word("of");
        self.next()?;
        let iter = if of { self.assign(false)? } else { self.expr()? };
        self.expect(")")?;
        let body = Box::new(self.stmt()?);
        let lex = self.pop_scope().lex;
        Ok(Stmt::ForEach { kind, lex, pat, iter, of, body })
    }

    // ---------- functions and patterns ----------

    /// From the parameter list to the end of the body.
    fn func(&mut self, name: Atom, arrow: bool) -> R<Func> {
        self.funcs_seen += 1;
        self.vars.push(Vec::new());
        self.scopes.push(Scope::default());
        if !arrow {
            self.args_used.push(false);
        }
        let mut params = Vec::new();
        let mut rest = None;
        if arrow && !self.is("(") {
            params.push((Pat::Ident(self.ident()?), None));
        } else {
            self.expect("(")?;
            while !self.is(")") {
                if self.eat("...")? {
                    rest = Some(self.binding()?);
                    break;
                }
                let p = self.binding()?;
                let d = if self.eat("=")? { Some(self.assign(false)?) } else { None };
                params.push((p, d));
                if !self.eat(",")? {
                    break;
                }
            }
            self.expect(")")?;
        }
        let body = if !arrow {
            self.stmts()?
        } else {
            self.expect("=>")?;
            if self.is("{") { self.stmts()? } else { vec![Stmt::Return(Some(self.assign(false)?))] }
        };
        let uses_args = !arrow && self.args_used.pop().unwrap_or(false);
        let vars = self.vars.pop().unwrap_or_default();
        Ok(Func { name, params, rest, vars, body: Block { scope: self.pop_scope(), body }, arrow, uses_args, self_ref: false })
    }

    /// A name or a destructuring pattern in a declaration or parameter list.
    fn binding(&mut self) -> R<Pat> {
        self.deeper(|p| {
            if p.is("[") || p.is("{") {
                let pat = to_pat(p.primary()?)?;
                return if only_names(&pat) { Ok(pat) } else { Err("bad name in a declaration".into()) };
            }
            Ok(Pat::Ident(p.ident()?))
        })
    }

    // ---------- expressions ----------

    fn expr(&mut self) -> R<Expr> {
        self.expr_in(false)
    }

    fn expr_in(&mut self, no_in: bool) -> R<Expr> {
        let first = self.assign(no_in)?;
        if !self.is(",") {
            return Ok(first);
        }
        let mut v = vec![first];
        while self.eat(",")? {
            v.push(self.assign(no_in)?);
        }
        Ok(Expr::Seq(v))
    }

    fn assign(&mut self, no_in: bool) -> R<Expr> {
        self.deeper(|p| p.assign_inner(no_in))
    }

    /// At `(` or a name: does an arrow function start here?
    fn arrow_ahead(&mut self) -> R<bool> {
        let save = self.l.clone();
        let mut hit = false;
        if self.is("(") {
            self.next()?;
            if self.plain_word() || [")", "[", "{", "..."].iter().any(|p| self.is(p)) {
                let mut depth = 1;
                while depth > 0 {
                    match &self.l.tok {
                        Tok::P("(" | "[" | "{") => depth += 1,
                        Tok::P(")" | "]" | "}") => depth -= 1,
                        // a template cannot be skipped token by token, and is never in our parameters
                        Tok::Tick | Tok::Eof => break,
                        _ => {}
                    }
                    if self.next().is_err() {
                        break;
                    }
                }
                hit = depth == 0 && self.is("=>");
            }
        } else {
            self.next()?;
            hit = self.is("=>");
        }
        self.l = save;
        Ok(hit)
    }

    fn assign_inner(&mut self, no_in: bool) -> R<Expr> {
        if self.is_word("async") {
            let save = self.l.clone();
            self.next()?;
            if !self.l.nl && (matches!(self.l.tok, Tok::Word(_)) || self.is("(")) {
                return Err("async code is not supported".into());
            }
            self.l = save;
        }
        if (self.is("(") || self.plain_word()) && self.arrow_ahead()? {
            return Ok(Expr::Func(Rc::new(self.func(a::UNDEFINED, true)?)));
        }
        let left = self.binary(0, no_in)?;
        if self.eat("?")? {
            let t = self.assign(false)?;
            self.expect(":")?;
            let f = self.assign(no_in)?;
            return Ok(Expr::Cond(Box::new(left), Box::new(t), Box::new(f)));
        }
        let Tok::P(p) = self.l.tok else { return Ok(left) };
        let op = match p {
            "=" => None,
            "+=" => Some(Op::Add),
            "-=" => Some(Op::Sub),
            "*=" => Some(Op::Mul),
            "/=" => Some(Op::Div),
            "%=" => Some(Op::Rem),
            "**=" => Some(Op::Pow),
            "&=" => Some(Op::BitAnd),
            "|=" => Some(Op::BitOr),
            "^=" => Some(Op::BitXor),
            "<<=" => Some(Op::Shl),
            ">>=" => Some(Op::Shr),
            ">>>=" => Some(Op::UShr),
            "&&=" => Some(Op::And),
            "||=" => Some(Op::Or),
            "??=" => Some(Op::Nullish),
            _ => return Ok(left),
        };
        let pat = to_pat(left)?;
        if op.is_some() && matches!(pat, Pat::Array(..) | Pat::Object(..)) {
            return Err("this cannot be assigned to".into());
        }
        self.next()?;
        let mut r = self.assign(no_in)?;
        if op.is_none() {
            r = name_func(r, &pat);
        }
        Ok(Expr::Assign(op, Box::new(pat), Box::new(r)))
    }

    fn bin_op(&self, no_in: bool) -> Option<(Op, u8)> {
        Some(match &self.l.tok {
            Tok::P(p) => match *p {
                "??" => (Op::Nullish, 1),
                "||" => (Op::Or, 2),
                "&&" => (Op::And, 3),
                "|" => (Op::BitOr, 4),
                "^" => (Op::BitXor, 5),
                "&" => (Op::BitAnd, 6),
                "==" => (Op::Eq, 7),
                "!=" => (Op::Ne, 7),
                "===" => (Op::SEq, 7),
                "!==" => (Op::SNe, 7),
                "<" => (Op::Lt, 8),
                ">" => (Op::Gt, 8),
                "<=" => (Op::Le, 8),
                ">=" => (Op::Ge, 8),
                "<<" => (Op::Shl, 9),
                ">>" => (Op::Shr, 9),
                ">>>" => (Op::UShr, 9),
                "+" => (Op::Add, 10),
                "-" => (Op::Sub, 10),
                "*" => (Op::Mul, 11),
                "/" => (Op::Div, 11),
                "%" => (Op::Rem, 11),
                "**" => (Op::Pow, 12),
                _ => return None,
            },
            Tok::Word(_) if self.is_word("instanceof") => (Op::InstanceOf, 8),
            Tok::Word(_) if !no_in && self.is_word("in") => (Op::In, 8),
            _ => return None,
        })
    }

    fn binary(&mut self, min: u8, no_in: bool) -> R<Expr> {
        let mut left = self.unary()?;
        while let Some((op, prec)) = self.bin_op(no_in).filter(|o| o.1 > min) {
            self.link()?;
            self.next()?;
            // ** groups to the right
            let right = self.binary(if op == Op::Pow { prec - 1 } else { prec }, no_in)?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn unary(&mut self) -> R<Expr> {
        let un = match &self.l.tok {
            Tok::P("-") => Some(Un::Neg),
            Tok::P("+") => Some(Un::Plus),
            Tok::P("!") => Some(Un::Not),
            Tok::P("~") => Some(Un::BitNot),
            Tok::Word(_) => match self.word().as_deref() {
                Some("typeof") => Some(Un::TypeOf),
                Some("void") => Some(Un::Void),
                Some("delete") => Some(Un::Delete),
                _ => None,
            },
            _ => None,
        };
        if let Some(u) = un {
            self.next()?;
            let e = self.deeper(Self::unary)?;
            return Ok(match (u, e) {
                (Un::Neg, Expr::Num(n)) => Expr::Num(-n),
                (u, e) => Expr::Unary(u, Box::new(e)),
            });
        }
        let step = |p: &Self| if p.is("++") { Some(1.0) } else if p.is("--") { Some(-1.0) } else { None };
        if let Some(d) = step(self) {
            self.next()?;
            let e = self.deeper(Self::unary)?;
            return update(true, d, e);
        }
        let e = self.postfix()?;
        match step(self).filter(|_| !self.l.nl) {
            Some(d) => {
                self.next()?;
                update(false, d, e)
            }
            None => Ok(e),
        }
    }

    fn args(&mut self) -> R<Vec<Expr>> {
        let mut v = Vec::new();
        while !self.eat(")")? {
            v.push(self.item()?);
            if !self.is(")") {
                self.expect(",")?;
            }
        }
        Ok(v)
    }

    /// One argument or array element, `...x` included.
    fn item(&mut self) -> R<Expr> {
        Ok(if self.eat("...")? { Expr::Spread(Box::new(self.assign(false)?)) } else { self.assign(false)? })
    }

    fn prop_name(&mut self) -> R<Atom> {
        if let Tok::Word(w) = self.l.tok {
            self.next()?;
            return Ok(w);
        }
        Err(format!("expected a property name but found {}", self.show()))
    }

    fn index(&mut self) -> R<Box<Expr>> {
        let i = self.expr()?;
        self.expect("]")?;
        Ok(Box::new(i))
    }

    fn postfix(&mut self) -> R<Expr> {
        let mut e = if self.is_word("new") { self.deeper(Self::new_expr)? } else { self.primary()? };
        let mut chained = false;
        loop {
            if self.eat(".")? {
                e = Expr::Member(Box::new(e), self.prop_name()?, false);
            } else if self.eat("?.")? {
                chained = true;
                e = if self.eat("(")? {
                    Expr::Call(Box::new(e), self.args()?, true)
                } else if self.eat("[")? {
                    Expr::Index(Box::new(e), self.index()?, true)
                } else {
                    Expr::Member(Box::new(e), self.prop_name()?, true)
                };
            } else if self.eat("[")? {
                e = Expr::Index(Box::new(e), self.index()?, false);
            } else if self.eat("(")? {
                e = Expr::Call(Box::new(e), self.args()?, false);
            } else if self.l.tok == Tok::Tick {
                return Err("tagged templates are not supported".into());
            } else {
                return Ok(if chained { Expr::Chain(Box::new(e)) } else { e });
            }
            self.link()?;
        }
    }

    fn new_expr(&mut self) -> R<Expr> {
        self.next()?;
        let mut c = if self.is_word("new") { self.deeper(Self::new_expr)? } else { self.primary()? };
        loop {
            if self.eat(".")? {
                c = Expr::Member(Box::new(c), self.prop_name()?, false);
            } else if self.eat("[")? {
                c = Expr::Index(Box::new(c), self.index()?, false);
            } else {
                break;
            }
            self.link()?;
        }
        let args = if self.eat("(")? { self.args()? } else { Vec::new() };
        Ok(Expr::New(Box::new(c), args))
    }

    fn template(&mut self) -> R<Expr> {
        let mut strs = Vec::new();
        let mut exprs = Vec::new();
        let mut cur = String::new();
        loop {
            match self.peek_char() {
                None => return Err("a template never ends".into()),
                Some('`') => {
                    self.l.pos += 1;
                    strs.push(Rc::new(cur));
                    self.l.after_value = true;
                    self.next()?;
                    return Ok(Expr::Tpl(strs, exprs));
                }
                Some('$') if self.b.get(self.l.pos + 1) == Some(&b'{') => {
                    self.l.pos += 2;
                    strs.push(Rc::new(std::mem::take(&mut cur)));
                    self.l.after_value = false;
                    self.next()?;
                    exprs.push(self.expr()?);
                    if !self.is("}") {
                        return Err("expected } in a template".into());
                    }
                    // the text goes on right after that brace
                    self.l.pos = self.l.start + 1;
                }
                Some('\\') => self.escape(&mut cur)?,
                Some(c) => {
                    if c != '\r' {
                        cur.push(c);
                    }
                    self.l.pos += c.len_utf8();
                }
            }
        }
    }

    fn primary(&mut self) -> R<Expr> {
        let simple = match &self.l.tok {
            Tok::Num(n) => Some(Expr::Num(*n)),
            Tok::Str(s) => Some(Expr::Str(Rc::new(s.clone()))),
            Tok::Regex(b, f) => Some(Expr::Regex(Rc::new(b.clone()), Rc::new(f.clone()))),
            Tok::Word(_) => match self.word().as_deref() {
                Some("this") => Some(Expr::This),
                Some("null") => Some(Expr::Null),
                Some("true") => Some(Expr::Bool(true)),
                Some("false") => Some(Expr::Bool(false)),
                Some("undefined") => Some(Expr::Unary(Un::Void, Box::new(Expr::Null))),
                _ => None,
            },
            _ => None,
        };
        if let Some(e) = simple {
            self.next()?;
            return Ok(e);
        }
        match self.l.tok {
            Tok::Tick => self.deeper(Self::template),
            Tok::P("(") => self.paren(),
            Tok::P("[") => {
                self.next()?;
                let mut v = Vec::new();
                while !self.eat("]")? {
                    if self.eat(",")? {
                        v.push(Expr::Hole);
                        continue;
                    }
                    v.push(self.item()?);
                    if !self.is("]") {
                        self.expect(",")?;
                    }
                }
                Ok(Expr::Array(v))
            }
            Tok::P("{") => self.object(),
            Tok::Word(w) => match &*self.atoms.name(w) {
                "function" => {
                    self.next()?;
                    if self.is("*") {
                        return Err("generator functions are not supported".into());
                    }
                    let name = if self.is("(") { a::UNDEFINED } else { self.ident()? };
                    let mut f = self.func(name, false)?;
                    f.self_ref = name != a::UNDEFINED;
                    Ok(Expr::Func(Rc::new(f)))
                }
                n @ ("class" | "super" | "import" | "await" | "yield") => Err(format!("{n} is not supported")),
                _ => {
                    self.note_arguments(w);
                    Ok(Expr::Ident(self.ident()?))
                }
            },
            _ => Err(format!("unexpected {}", self.show())),
        }
    }

    fn object(&mut self) -> R<Expr> {
        self.next()?;
        let mut props = Vec::new();
        while !self.eat("}")? {
            props.push(if self.eat("...")? { (Key::Spread, self.assign(false)?) } else { self.property()? });
            if !self.is("}") {
                self.expect(",")?;
            }
        }
        Ok(Expr::Object(props))
    }

    fn property(&mut self) -> R<(Key, Expr)> {
        let tok = self.l.tok.clone();
        let (key, fname) = match &tok {
            Tok::Word(w) => (Key::Name(*w), *w),
            Tok::Str(s) => {
                let n = self.atoms.get(s);
                (Key::Name(n), n)
            }
            Tok::Num(n) => {
                let n = self.atoms.get(&super::num_str(*n));
                (Key::Name(n), n)
            }
            Tok::P("[") => {
                self.next()?;
                let e = self.assign(false)?;
                if !self.is("]") {
                    return Err("expected ]".into());
                }
                (Key::Computed(e), a::UNDEFINED)
            }
            _ => return Err(format!("unexpected {} in an object", self.show())),
        };
        let shorthand_ok = self.plain_word();
        self.next()?;
        if self.is("(") {
            return Ok((key, Expr::Func(Rc::new(self.func(fname, false)?))));
        }
        if self.eat(":")? {
            let v = self.assign(false)?;
            return Ok((key, name_func(v, &Pat::Ident(fname))));
        }
        if let (Tok::Word(w), true) = (&tok, shorthand_ok) {
            self.note_arguments(*w);
            if self.is(",") || self.is("}") {
                return Ok((key, Expr::Ident(*w)));
            }
            // `{a = 1}` only makes sense as a pattern; to_pat reads it as a default
            if self.eat("=")? {
                return Ok((key, Expr::Assign(None, Box::new(Pat::Ident(*w)), Box::new(self.assign(false)?))));
            }
        }
        Err(format!("{} in an object is not supported", self.show()))
    }
}

fn update(prefix: bool, d: f64, e: Expr) -> R<Expr> {
    match e {
        Expr::Ident(_) | Expr::Member(_, _, false) | Expr::Index(_, _, false) => Ok(Expr::Update(prefix, d, Box::new(e))),
        _ => Err("++ and -- need a variable".into()),
    }
}

/// `[a, b = 1] = ...` is first read as an array literal and turned into a pattern here.
fn to_pat(e: Expr) -> R<Pat> {
    Ok(match e {
        Expr::Ident(n) => Pat::Ident(n),
        Expr::Member(_, _, false) | Expr::Index(_, _, false) => Pat::Expr(e),
        Expr::Array(items) => {
            let mut out = Vec::new();
            let mut rest = None;
            for it in items {
                match it {
                    Expr::Hole => out.push(None),
                    Expr::Spread(x) => rest = Some(Box::new(to_pat(*x)?)),
                    x => out.push(Some(with_default(x)?)),
                }
            }
            Pat::Array(out, rest)
        }
        Expr::Object(props) => {
            let mut out = Vec::new();
            let mut rest = None;
            for (k, v) in props {
                if matches!(k, Key::Spread) {
                    rest = Some(Box::new(to_pat(v)?));
                } else {
                    let (p, d) = with_default(v)?;
                    out.push((k, p, d));
                }
            }
            Pat::Object(out, rest)
        }
        _ => return Err("this cannot be assigned to".into()),
    })
}

fn with_default(e: Expr) -> R<(Pat, Option<Expr>)> {
    match e {
        Expr::Assign(None, p, d) => Ok((*p, Some(*d))),
        e => Ok((to_pat(e)?, None)),
    }
}

/// `const f = () => 1` gives the function the name f, for error messages.
fn name_func(e: Expr, p: &Pat) -> Expr {
    match (e, p) {
        (Expr::Func(mut f), Pat::Ident(n)) => {
            if let Some(f) = Rc::get_mut(&mut f).filter(|f| f.name == a::UNDEFINED) {
                f.name = *n;
            }
            Expr::Func(f)
        }
        (e, _) => e,
    }
}

pub fn pat_names(p: &Pat, out: &mut Vec<Atom>) {
    match p {
        Pat::Ident(n) => out.push(*n),
        Pat::Expr(_) => {}
        Pat::Array(items, rest) => {
            items.iter().flatten().for_each(|(p, _)| pat_names(p, out));
            rest.iter().for_each(|p| pat_names(p, out));
        }
        Pat::Object(items, rest) => {
            items.iter().for_each(|(_, p, _)| pat_names(p, out));
            rest.iter().for_each(|p| pat_names(p, out));
        }
    }
}

fn only_names(p: &Pat) -> bool {
    match p {
        Pat::Ident(_) => true,
        Pat::Expr(_) => false,
        Pat::Array(items, rest) => items.iter().flatten().all(|(p, _)| only_names(p)) && rest.iter().all(|p| only_names(p)),
        Pat::Object(items, rest) => items.iter().all(|(_, p, _)| only_names(p)) && rest.iter().all(|p| only_names(p)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn err(src: &str) -> String {
        parse(src, &mut Atoms::new()).err().unwrap_or_default()
    }

    #[test]
    fn reads_the_supported_syntax() {
        for src in [
            "var a=1,b;let [c,,d=2,...e]=[1],{f,g:h=3,'i-j':k,...l}={};",
            "const o={a,b(){return 1},'c d':2,[a+1]:3,...b,5:1};",
            "for(let i=0,n=2;i<n;i++);for(const [k,v] of [])k;for(var q in {})q;for(x of y);",
            "x=>x;(a,{b},[c]=[],...d)=>{};()=>({});(a)+1;",
            "switch(a){case 1:case 2:b;break;default:c}",
            "try{a}catch{b}finally{c}try{a}catch({message}){b}",
            "a?.b?.[c]?.(d);a?.5:1;a??b;a**b**c;a=b/c/d;a=/[/]\\//g.test(b);",
            "`a${b+`${c}`}d`/2;do x++;while(x<3)y--\nz",
            "new Foo;new a.b(1).c;typeof a;void 0;delete a.b;-x;!y;[a[i],a[j]]=[1,2];a=b,c=d",
            "(function f(){return\n1})();if(a)b;else if(c)d;else e",
        ] {
            assert_eq!(err(src), "", "{src}");
        }
    }

    #[test]
    fn refuses_what_it_cannot_run_with_the_line() {
        for (src, want) in [
            ("a;\nclass A{}", "class is not supported (line 2"),
            ("async function f(){}", "async"),
            ("function* g(){}", "generator"),
            ("x={get a(){return 1}}", "not supported"),
            ("a b", "unexpected"),
            ("f(", "unexpected the end"),
            ("{", "never closed"),
            ("'abc", "never ends"),
            ("let a;let a", "declared twice"),
            ("1=2", "cannot be assigned"),
            ("y:for(;;){}", "labels"),
        ] {
            assert!(err(src).contains(want), "{src}: {}", err(src));
        }
    }

    #[test]
    fn refuses_trees_too_deep_to_walk() {
        assert!(err(&"(".repeat(5000)).contains("nested too deeply"));
        assert!(err(&"[".repeat(5000)).contains("nested too deeply"));
        assert!(err(&format!("x{}", "+1".repeat(5000))).contains("too long"));
        assert!(err(&format!("x{}", ".a".repeat(5000))).contains("too long"));
        assert!(err(&"if(a){".repeat(5000)).contains("nested too deeply"));
        assert!(err(&"!".repeat(5000)).contains("nested too deeply"));
    }
}
