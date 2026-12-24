//! Runs the syntax tree of a page's scripts. Values are reference counted; after each event a
//! sweep breaks the loops counting alone cannot free. Every limit in `Limits` ends the running
//! script with `Ab::Stop`, which a script cannot catch.

use super::builtins::{Ctor, Group};
use super::dom::{Dom, Id};
use super::parse::{Atom, Atoms, Block, DeclKind, Expr, Func, Key, Lex, Op, Pat, Scope, Stmt, Un, a, parse};
use super::regex::Regex;
use super::web::{Scroll, Web};
use super::{live_bytes, num_str};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub type ObjRef = Rc<Obj>;

#[derive(Clone)]
pub enum Value {
    Undef,
    Null,
    Bool(bool),
    Num(f64),
    Str(Rc<String>),
    Obj(ObjRef),
    /// a let or const before its line has run
    Unset,
}

pub enum Kind {
    Plain,
    Array(Vec<Value>),
    /// Uint8Array and friends: (lowest, highest) kept value, None for floats
    Typed(Option<(f64, f64)>, Vec<f64>),
    Closure(Rc<Func>, Rc<Env>, Value),
    Native(Group, &'static str),
    Bound(Value, Value, Vec<Value>),
    /// Math, JSON, console
    Space(Group),
    Ctor(Ctor),
    Regex(Rc<Regex>, Rc<String>, Rc<String>),
    Set(Vec<Value>),
    Map(Vec<(Value, Value)>),
    Date(f64),
    Error,
    /// default prevented, propagation stopped, stopped at once
    Event(bool, bool, bool),
    Node(Id),
    /// classList, style, dataset of an element; localStorage and location have no element
    Part(Group, Id),
}

#[derive(Default)]
pub struct Props {
    pub list: Vec<(Atom, Value)>,
    index: Option<HashMap<Atom, usize>>,
}

impl Props {
    fn pos(&self, k: Atom) -> Option<usize> {
        match &self.index {
            Some(m) => m.get(&k).copied(),
            None => self.list.iter().position(|p| p.0 == k),
        }
    }
    pub fn get(&self, k: Atom) -> Option<&Value> {
        self.pos(k).map(|i| &self.list[i].1)
    }
    pub fn set(&mut self, k: Atom, v: Value) {
        if let Some(i) = self.pos(k) {
            self.list[i].1 = v;
            return;
        }
        self.list.push((k, v));
        if let Some(m) = &mut self.index {
            m.insert(k, self.list.len() - 1);
        } else if self.list.len() > 12 {
            self.index = Some(self.list.iter().enumerate().map(|(i, p)| (p.0, i)).collect());
        }
    }
    pub fn remove(&mut self, k: Atom) {
        if let Some(i) = self.pos(k) {
            self.list.remove(i);
            if let Some(m) = &mut self.index {
                m.remove(&k);
                m.values_mut().filter(|v| **v > i).for_each(|v| *v -= 1);
            }
        }
    }
}

pub struct Obj {
    pub proto: RefCell<Option<ObjRef>>,
    pub props: RefCell<Props>,
    pub kind: RefCell<Kind>,
    pub frozen: Cell<bool>,
    mark: Cell<u32>,
}

pub struct Env {
    vars: RefCell<Vec<(Atom, Value, bool)>>,
    parent: Option<Rc<Env>>,
    mark: Cell<u32>,
    tracked: Cell<bool>,
}

impl Env {
    fn new(parent: Option<Rc<Env>>) -> Rc<Env> {
        Rc::new(Env { vars: RefCell::new(Vec::new()), parent, mark: Cell::new(0), tracked: Cell::new(false) })
    }
    fn declare(&self, n: Atom, v: Value, constant: bool) {
        let mut vars = self.vars.borrow_mut();
        match vars.iter_mut().find(|x| x.0 == n) {
            Some(x) => x.1 = v,
            None => vars.push((n, v, constant)),
        }
    }
}

// ---------- freeing without recursion ----------
// A million nested objects would overflow the stack if each freed the next one inside its own
// drop, so dropped children go on a list that the outermost drop empties.

#[allow(dead_code)] // only held so that dropping it frees it
enum Junk { V(Value), E(Rc<Env>) }

thread_local! {
    static TRASH: RefCell<Vec<Junk>> = const { RefCell::new(Vec::new()) };
    static EMPTYING: Cell<bool> = const { Cell::new(false) };
}

fn throw_away(items: impl Iterator<Item = Junk>) {
    let mut items = items.filter(|j| matches!(j, Junk::E(_) | Junk::V(Value::Obj(_)))).peekable();
    if items.peek().is_none() {
        return;
    }
    let _ = TRASH.try_with(|t| t.borrow_mut().extend(items));
    if EMPTYING.try_with(|e| e.replace(true)).unwrap_or(true) {
        return;
    }
    while let Ok(Some(j)) = TRASH.try_with(|t| t.borrow_mut().pop()) {
        drop(j);
    }
    let _ = EMPTYING.try_with(|e| e.set(false));
}

impl Obj {
    fn empty(&self) {
        let props = std::mem::take(&mut self.props.borrow_mut().list);
        self.props.borrow_mut().index = None;
        let kind = self.kind.replace(Kind::Plain);
        let proto = self.proto.take().map(|p| Junk::V(Value::Obj(p)));
        throw_away(props.into_iter().map(|p| Junk::V(p.1)).chain(proto));
        match kind {
            Kind::Array(v) | Kind::Set(v) => throw_away(v.into_iter().map(Junk::V)),
            Kind::Map(v) => throw_away(v.into_iter().flat_map(|(a, b)| [Junk::V(a), Junk::V(b)])),
            Kind::Closure(_, e, t) => throw_away([Junk::E(e), Junk::V(t)].into_iter()),
            Kind::Bound(f, t, args) => throw_away([f, t].into_iter().chain(args).map(Junk::V)),
            _ => {}
        }
    }
}

impl Drop for Obj {
    fn drop(&mut self) {
        self.empty();
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        let vars = std::mem::take(self.vars.get_mut());
        throw_away(vars.into_iter().map(|v| Junk::V(v.1)).chain(self.parent.take().map(Junk::E)));
    }
}

// ---------- the interpreter ----------

/// Why running stopped early.
pub enum Ab {
    Throw(Value),
    /// a limit was passed: the message for the user, not catchable by the script
    Stop(String),
    /// a missing link in `a?.b`
    Short,
}
pub type R<T = Value> = Result<T, Ab>;

pub enum Comp { Normal, Break, Continue, Return(Value) }

#[derive(Clone, Copy)]
pub struct Limits {
    pub steps: u64,
    pub time: Duration,
    /// for everything a page owns: scripts, values, elements
    pub heap: usize,
    pub stack: usize,
    pub string: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { steps: 40_000_000, time: Duration::from_millis(2000), heap: 8 << 20, stack: 5 << 20, string: 2 << 20 }
    }
}

/// What a property lookup finds.
pub enum Found { Val(Value), Builtin(Group, &'static str), Nothing }

pub struct Interp {
    pub atoms: Atoms,
    pub global: ObjRef,
    genv: Rc<Env>,
    pub this: Value,
    pub limits: Limits,
    steps: u64,
    deadline: Instant,
    cancel: Arc<AtomicBool>,
    stack_top: usize,
    /// thread allocation count when this page owned nothing
    heap_base: isize,
    used: isize,
    swept_at: isize,
    objs: Vec<Weak<Obj>>,
    envs: Vec<Weak<Env>>,
    epoch: u32,
    pub protos: HashMap<&'static str, ObjRef>,
    pub known: HashMap<(Group, Atom), Option<&'static str>>,
    pub dom: Dom,
    pub web: Web,
    pub seed: u64,
}

fn new_obj(kind: Kind, proto: Option<ObjRef>) -> ObjRef {
    Rc::new(Obj { proto: RefCell::new(proto), props: RefCell::default(), kind: RefCell::new(kind), frozen: Cell::new(false), mark: Cell::new(0) })
}

impl Interp {
    pub fn new(html: &str, web: Web, limits: Limits, cancel: Arc<AtomicBool>) -> Interp {
        let here = 0u8;
        let heap_base = live_bytes();
        let mut it = Interp {
            atoms: Atoms::new(),
            global: new_obj(Kind::Plain, None),
            genv: Env::new(None),
            this: Value::Undef,
            limits,
            steps: 0,
            deadline: Instant::now(),
            cancel,
            stack_top: &here as *const u8 as usize,
            heap_base,
            used: 0,
            swept_at: 0,
            objs: Vec::new(),
            envs: Vec::new(),
            epoch: 1,
            protos: HashMap::new(),
            known: HashMap::new(),
            dom: Dom::from_html(html),
            web,
            seed: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64 | 1),
        };
        it.setup_globals();
        it.used = live_bytes() - it.heap_base;
        it
    }

    // ---------- limits ----------

    /// Runs `f` with fresh limits and counts the memory it leaves behind.
    pub fn enter<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        self.steps = 0;
        self.deadline = Instant::now() + self.limits.time;
        self.heap_base = live_bytes() - self.used;
        let r = f(self);
        self.used = live_bytes() - self.heap_base;
        if self.used - self.swept_at > 256 << 10 {
            self.sweep();
            self.used = live_bytes() - self.heap_base;
            self.swept_at = self.used;
        }
        r
    }

    pub fn heap_used(&self) -> usize {
        (live_bytes() - self.heap_base).max(0) as usize
    }

    #[inline]
    pub fn tick(&mut self) -> R<()> {
        self.steps += 1;
        let here = 0u8;
        if self.steps & 1023 == 0 || self.stack_top.abs_diff(&here as *const u8 as usize) > self.limits.stack {
            return self.check(0);
        }
        Ok(())
    }

    /// For built in work that is long in itself, such as joining a big array.
    pub fn charge(&mut self, n: usize) -> R<()> {
        let before = self.steps;
        self.steps += n as u64;
        if before >> 10 != self.steps >> 10 { self.check(0) } else { Ok(()) }
    }

    /// Call before making something of `bytes` bytes.
    pub fn check(&mut self, bytes: usize) -> R<()> {
        let here = 0u8;
        let stop = |s: &str| Err(Ab::Stop(s.to_string()));
        if self.stack_top.abs_diff(&here as *const u8 as usize) > self.limits.stack {
            return stop("it called itself too many times");
        }
        if self.heap_used().saturating_add(bytes) > self.limits.heap {
            return stop("it used too much memory");
        }
        if self.steps > self.limits.steps || Instant::now() > self.deadline {
            return stop("it ran for too long");
        }
        if self.cancel.load(Ordering::Relaxed) {
            return stop("the page was closed");
        }
        Ok(())
    }

    pub fn check_string(&mut self, len: usize) -> R<()> {
        if len > self.limits.string {
            return Err(Ab::Stop("it made a text that is too long".into()));
        }
        if len > 4096 { self.check(len) } else { Ok(()) }
    }

    /// Runs the text of one script. The error is a message for the user.
    pub fn run(&mut self, src: &str) -> Result<(), String> {
        self.enter(|it| it.run_source(src).map(drop).map_err(|e| it.describe(e)))
    }

    pub fn run_source(&mut self, src: &str) -> R {
        // the tree takes several times the space of its text
        self.check(src.len() * 8)?;
        match parse(src, &mut self.atoms) {
            Ok(f) => self.run_script(&f),
            Err(e) => Err(Ab::Throw(Value::Str(Rc::new(e)))),
        }
    }

    pub fn global_closure(&mut self, f: &Rc<Func>) -> Value {
        let env = self.genv.clone();
        self.closure(f, &env)
    }

    // ---------- making values ----------

    pub fn obj(&mut self, kind: Kind, proto: Option<ObjRef>) -> ObjRef {
        let o = new_obj(kind, proto);
        if self.objs.len() == self.objs.capacity() {
            // most objects are short lived: forget the dead ones before the list grows
            self.objs.retain(|w| w.strong_count() > 0);
            let n = self.objs.len();
            self.objs.reserve(n.max(1024));
        }
        self.objs.push(Rc::downgrade(&o));
        o
    }
    pub fn proto(&self, name: &'static str) -> Option<ObjRef> {
        self.protos.get(name).cloned()
    }
    pub fn plain(&mut self) -> ObjRef {
        let p = self.proto("Object");
        self.obj(Kind::Plain, p)
    }
    pub fn array(&mut self, v: Vec<Value>) -> Value {
        let p = self.proto("Array");
        Value::Obj(self.obj(Kind::Array(v), p))
    }
    pub fn str(&self, s: impl Into<String>) -> Value {
        Value::Str(Rc::new(s.into()))
    }
    pub fn native(&mut self, g: Group, n: &'static str) -> Value {
        let p = self.proto("Function");
        Value::Obj(self.obj(Kind::Native(g, n), p))
    }
    pub fn error_value(&mut self, kind: &'static str, msg: &str) -> Value {
        let p = self.proto(kind);
        let o = self.obj(Kind::Error, p);
        o.props.borrow_mut().set(a::MESSAGE, self.str(msg));
        Value::Obj(o)
    }
    pub fn fail<T>(&mut self, kind: &'static str, msg: impl AsRef<str>) -> R<T> {
        let v = self.error_value(kind, msg.as_ref());
        Err(Ab::Throw(v))
    }
    pub fn type_error<T>(&mut self, msg: impl AsRef<str>) -> R<T> {
        self.fail("TypeError", msg)
    }

    /// What an uncaught error says, for the status bar.
    pub fn describe(&mut self, e: Ab) -> String {
        match e {
            Ab::Stop(s) => s,
            Ab::Short => String::new(),
            Ab::Throw(v) => match self.to_str(&v) {
                Ok(s) => s.chars().take(160).collect(),
                Err(_) => "unknown error".into(),
            },
        }
    }

    // ---------- conversions ----------

    pub fn truthy(&self, v: &Value) -> bool {
        match v {
            Value::Undef | Value::Null | Value::Unset => false,
            Value::Bool(b) => *b,
            Value::Num(n) => *n != 0.0 && !n.is_nan(),
            Value::Str(s) => !s.is_empty(),
            Value::Obj(_) => true,
        }
    }

    /// Objects become a string or number first.
    pub fn primitive(&mut self, v: &Value, number: bool) -> R {
        let Value::Obj(o) = v else { return Ok(v.clone()) };
        self.tick()?;
        let date = match &*o.kind.borrow() {
            Kind::Date(t) => Some(*t),
            _ => None,
        };
        if let Some(t) = date.filter(|_| number) {
            return Ok(Value::Num(t));
        }
        let order = if number { ["valueOf", "toString"] } else { ["toString", "valueOf"] };
        for name in order {
            let k = self.atoms.get(name);
            if let Found::Val(f) = self.lookup(v, k)? {
                if self.callable(&f) {
                    let r = self.call(&f, v.clone(), vec![])?;
                    if !matches!(r, Value::Obj(_)) {
                        return Ok(r);
                    }
                }
            } else if name == "toString" {
                let s = self.object_text(o)?;
                return Ok(Value::Str(s));
            }
        }
        self.type_error("Cannot convert object to primitive value")
    }

    fn object_text(&mut self, o: &ObjRef) -> R<Rc<String>> {
        enum T { Join, Err, Text(String) }
        let t = match &*o.kind.borrow() {
            Kind::Array(_) | Kind::Typed(..) => T::Join,
            Kind::Error => T::Err,
            Kind::Regex(_, s, f) => T::Text(format!("/{s}/{f}")),
            Kind::Closure(f, ..) => T::Text(format!("function {}() {{ ... }}", self.atoms.name(f.name))),
            Kind::Native(_, n) => T::Text(format!("function {n}() {{ [native code] }}")),
            Kind::Ctor(_) | Kind::Bound(..) => T::Text("function () { [native code] }".into()),
            Kind::Date(t) => T::Text(super::builtins::date_text(*t)),
            Kind::Node(_) => T::Text("[object HTMLElement]".into()),
            _ => T::Text("[object Object]".into()),
        };
        Ok(match t {
            T::Text(s) => Rc::new(s),
            T::Join => return self.join(&Value::Obj(o.clone()), ","),
            T::Err => {
                let v = Value::Obj(o.clone());
                let (n, m) = (self.get(&v, a::NAME)?, self.get(&v, a::MESSAGE)?);
                let (n, m) = (self.to_str(&n)?, self.to_str(&m)?);
                Rc::new(if m.is_empty() { n.to_string() } else { format!("{n}: {m}") })
            }
        })
    }

    pub fn join(&mut self, v: &Value, sep: &str) -> R<Rc<String>> {
        self.tick()?;
        let items = self.items(v)?;
        let mut out = String::new();
        for (i, x) in items.iter().enumerate() {
            if i > 0 {
                out.push_str(sep);
            }
            if !matches!(x, Value::Undef | Value::Null) {
                out.push_str(&*self.to_str(x)?);
            }
            self.charge(1)?;
            self.check_string(out.len())?;
        }
        Ok(Rc::new(out))
    }

    pub fn to_str(&mut self, v: &Value) -> R<Rc<String>> {
        Ok(match v {
            Value::Str(s) => s.clone(),
            Value::Num(n) => Rc::new(num_str(*n)),
            Value::Bool(b) => Rc::new(b.to_string()),
            Value::Null => Rc::new("null".into()),
            Value::Undef | Value::Unset => Rc::new("undefined".into()),
            Value::Obj(_) => {
                let p = self.primitive(v, false)?;
                return self.to_str(&p);
            }
        })
    }

    pub fn to_num(&mut self, v: &Value) -> R<f64> {
        Ok(match v {
            Value::Num(n) => *n,
            Value::Undef | Value::Unset => f64::NAN,
            Value::Null => 0.0,
            Value::Bool(b) => *b as u8 as f64,
            Value::Str(s) => super::str_num(s),
            Value::Obj(_) => {
                let p = self.primitive(v, true)?;
                return self.to_num(&p);
            }
        })
    }

    pub fn to_i32(&mut self, v: &Value) -> R<i32> {
        Ok(self.to_u32(v)? as i32)
    }
    pub fn to_u32(&mut self, v: &Value) -> R<u32> {
        let n = self.to_num(v)?;
        if !n.is_finite() {
            return Ok(0);
        }
        Ok(n.trunc().rem_euclid(4294967296.0) as u32)
    }
    pub fn to_key(&mut self, v: &Value) -> R<Atom> {
        let s = self.to_str(v)?;
        Ok(self.atoms.get(&s))
    }

    /// Everything a `for (x of v)` would visit.
    pub fn items(&mut self, v: &Value) -> R<Vec<Value>> {
        let out = match v {
            Value::Str(s) => {
                let s = s.clone();
                self.check(s.len() * 48)?;
                return Ok(s.chars().map(|c| Value::Str(Rc::new(c.to_string()))).collect());
            }
            Value::Obj(o) => {
                let n = match &*o.kind.borrow() {
                    Kind::Array(v) | Kind::Set(v) => v.len(),
                    Kind::Typed(_, v) => v.len(),
                    Kind::Map(v) => v.len() * 6,
                    _ => 0,
                };
                self.charge(n / 16)?;
                self.check(n * 16)?;
                let pairs = match &*o.kind.borrow() {
                    Kind::Array(v) | Kind::Set(v) => return Ok(v.clone()),
                    Kind::Typed(_, v) => return Ok(v.iter().map(|&n| Value::Num(n)).collect()),
                    Kind::Map(v) => Some(v.clone()),
                    _ => None,
                };
                pairs.map(|p| p.into_iter().map(|(k, v)| self.array(vec![k, v])).collect())
            }
            _ => None,
        };
        match out {
            Some(v) => Ok(v),
            None => self.type_error("value is not iterable"),
        }
    }

    // ---------- properties ----------

    pub fn builtin_name(&mut self, g: Group, k: Atom) -> Option<&'static str> {
        if let Some(r) = self.known.get(&(g, k)) {
            return *r;
        }
        let name = self.atoms.name(k);
        let r = g.names().iter().copied().find(|n| **n == *name);
        self.known.insert((g, k), r);
        r
    }

    pub fn lookup(&mut self, v: &Value, k: Atom) -> R<Found> {
        let (group, proto) = match v {
            Value::Obj(o) => return self.lookup_obj(o, k),
            Value::Str(s) => {
                if k == a::LENGTH {
                    let n = if s.is_ascii() { s.len() } else { s.encode_utf16().count() };
                    self.charge(n / 64)?;
                    return Ok(Found::Val(Value::Num(n as f64)));
                }
                (Group::Str, "String")
            }
            Value::Num(_) => (Group::Num, "Number"),
            Value::Bool(_) => (Group::Bool, "Boolean"),
            _ => {
                let (n, what) = (self.atoms.name(k), if matches!(v, Value::Null) { "null" } else { "undefined" });
                return self.type_error(format!("Cannot read properties of {what} (reading '{n}')"));
            }
        };
        if let Some(p) = self.protos.get(proto) {
            if let Some(x) = p.props.borrow().get(k) {
                return Ok(Found::Val(x.clone()));
            }
        }
        Ok(self.builtin_name(group, k).map_or(Found::Nothing, |n| Found::Builtin(group, n)))
    }

    fn lookup_obj(&mut self, o: &ObjRef, k: Atom) -> R<Found> {
        if let Some(x) = o.props.borrow().get(k) {
            return Ok(Found::Val(x.clone()));
        }
        // the parts that are computed, not stored
        enum Own { Val(Value), Web, Index(usize), None }
        let own = match &*o.kind.borrow() {
            Kind::Array(v) if k == a::LENGTH => Own::Val(Value::Num(v.len() as f64)),
            Kind::Typed(_, v) if k == a::LENGTH => Own::Val(Value::Num(v.len() as f64)),
            Kind::Array(v) => match index_of(&self.atoms.name(k)) {
                Some(i) if i < v.len() => Own::Val(v[i].clone()),
                _ => Own::None,
            },
            Kind::Typed(..) => index_of(&self.atoms.name(k)).map_or(Own::None, Own::Index),
            Kind::Set(v) if &*self.atoms.name(k) == "size" => Own::Val(Value::Num(v.len() as f64)),
            Kind::Map(v) if &*self.atoms.name(k) == "size" => Own::Val(Value::Num(v.len() as f64)),
            Kind::Closure(f, ..) if k == a::NAME => Own::Val(Value::Str(Rc::new(self.atoms.name(f.name).to_string()))),
            Kind::Closure(f, ..) if k == a::LENGTH => Own::Val(Value::Num(f.params.len() as f64)),
            Kind::Closure(f, ..) if k == a::PROTOTYPE && !f.arrow => Own::Index(usize::MAX),
            Kind::Regex(re, s, f) => match &*self.atoms.name(k) {
                "source" => Own::Val(Value::Str(s.clone())),
                "flags" => Own::Val(Value::Str(f.clone())),
                "global" => Own::Val(Value::Bool(re.global)),
                "lastIndex" => Own::Val(Value::Num(0.0)),
                _ => Own::None,
            },
            Kind::Event(p, ..) if &*self.atoms.name(k) == "defaultPrevented" => Own::Val(Value::Bool(*p)),
            Kind::Node(_) | Kind::Part(..) => Own::Web,
            _ => Own::None,
        };
        match own {
            Own::Val(v) => return Ok(Found::Val(v)),
            Own::Web => {
                if let Some(v) = self.web_get(o, k)? {
                    return Ok(Found::Val(v));
                }
            }
            // a function gets its prototype object the first time it is asked for
            Own::Index(usize::MAX) => {
                let p = self.plain();
                p.props.borrow_mut().set(a::CONSTRUCTOR, Value::Obj(o.clone()));
                o.props.borrow_mut().set(a::PROTOTYPE, Value::Obj(p.clone()));
                return Ok(Found::Val(Value::Obj(p)));
            }
            Own::Index(i) => {
                if let Kind::Typed(_, v) = &*o.kind.borrow() {
                    return Ok(Found::Val(v.get(i).map_or(Value::Undef, |n| Value::Num(*n))));
                }
            }
            Own::None => {}
        }
        let mut p = o.proto.borrow().clone();
        let mut hops = 0;
        while let Some(q) = p {
            if let Some(x) = q.props.borrow().get(k) {
                return Ok(Found::Val(x.clone()));
            }
            p = q.proto.borrow().clone();
            hops += 1;
            if hops > 100 {
                return self.type_error("prototype chain is too long");
            }
        }
        let g = if Rc::ptr_eq(o, &self.global) { Group::Window } else { Group::of(&o.kind.borrow()) };
        if let Some(n) = self.builtin_name(g, k) {
            return Ok(Found::Builtin(g, n));
        }
        if matches!(&*o.kind.borrow(), Kind::Closure(..) | Kind::Native(..) | Kind::Bound(..) | Kind::Ctor(_)) {
            if let Some(n) = self.builtin_name(Group::Func, k) {
                return Ok(Found::Builtin(Group::Func, n));
            }
        }
        Ok(self.builtin_name(Group::Obj, k).map_or(Found::Nothing, |n| Found::Builtin(Group::Obj, n)))
    }

    pub fn get(&mut self, v: &Value, k: Atom) -> R {
        Ok(match self.lookup(v, k)? {
            Found::Val(v) => v,
            Found::Builtin(g, n) => self.native(g, n),
            Found::Nothing => Value::Undef,
        })
    }

    pub fn get_named(&mut self, v: &Value, k: &str) -> R {
        let k = self.atoms.get(k);
        self.get(v, k)
    }

    pub fn get_key(&mut self, v: &Value, k: &Value) -> R {
        if let Value::Num(n) = k {
            let i = *n as usize;
            if i as f64 == *n {
                match v {
                    Value::Obj(o) => match &*o.kind.borrow() {
                        Kind::Array(v) => return Ok(v.get(i).cloned().unwrap_or(Value::Undef)),
                        Kind::Typed(_, v) => return Ok(v.get(i).map_or(Value::Undef, |n| Value::Num(*n))),
                        _ => {}
                    },
                    Value::Str(s) => {
                        let c = if s.is_ascii() {
                            s.get(i..i + 1).map(str::to_string)
                        } else {
                            self.steps += s.len() as u64 / 64;
                            s.encode_utf16().nth(i).map(|u| String::from_utf16_lossy(&[u]))
                        };
                        return Ok(c.map_or(Value::Undef, |c| Value::Str(Rc::new(c))));
                    }
                    _ => {}
                }
            }
        }
        if let (Value::Str(_), Value::Str(s)) = (v, k) {
            if let Some(i) = index_of(s) {
                return self.get_key(v, &Value::Num(i as f64));
            }
        }
        if matches!(v, Value::Undef | Value::Null) {
            return self.get(v, a::UNDEFINED);
        }
        let k = self.to_key(k)?;
        self.get(v, k)
    }

    pub fn set(&mut self, o: &Value, k: Atom, v: Value) -> R<()> {
        let o = match o {
            Value::Obj(o) => o,
            Value::Undef | Value::Null => {
                let n = self.atoms.name(k);
                return self.type_error(format!("Cannot set properties of {} (setting '{n}')", if matches!(o, Value::Null) { "null" } else { "undefined" }));
            }
            _ => return Ok(()),
        };
        if o.frozen.get() {
            return Ok(());
        }
        enum How { Plain, Web, Index(usize), Len }
        let how = match &*o.kind.borrow() {
            Kind::Array(_) | Kind::Typed(..) if k == a::LENGTH => How::Len,
            Kind::Array(_) | Kind::Typed(..) => index_of(&self.atoms.name(k)).map_or(How::Plain, How::Index),
            Kind::Node(_) | Kind::Part(..) => How::Web,
            _ => How::Plain,
        };
        match how {
            How::Index(i) => return self.set_index(o, i, v),
            How::Len => {
                let n = self.to_num(&v)? as usize;
                self.resize(o, n)?;
                return Ok(());
            }
            How::Web => {
                if self.web_set(o, k, &v)? {
                    return Ok(());
                }
            }
            How::Plain => {}
        }
        o.props.borrow_mut().set(k, v);
        Ok(())
    }

    fn resize(&mut self, o: &ObjRef, n: usize) -> R<()> {
        let len = if let Kind::Array(v) = &*o.kind.borrow() { v.len() } else { return Ok(()) };
        self.check(n.saturating_sub(len).saturating_mul(24))?;
        if let Kind::Array(v) = &mut *o.kind.borrow_mut() {
            v.resize(n, Value::Undef);
        }
        Ok(())
    }

    fn set_index(&mut self, o: &ObjRef, i: usize, v: Value) -> R<()> {
        let typed = if let Kind::Typed(r, _) = &*o.kind.borrow() { Some(*r) } else { None };
        if let Some(range) = typed {
            let n = self.to_num(&v)?;
            if let Kind::Typed(_, a) = &mut *o.kind.borrow_mut() {
                if let Some(x) = a.get_mut(i) {
                    *x = typed_value(range, n);
                }
            }
            return Ok(());
        }
        let (len, full) = if let Kind::Array(a) = &*o.kind.borrow() { (a.len(), a.len() == a.capacity()) } else { (0, false) };
        if i < len || (i == len && !full) {
            let mut v = v;
            if let Kind::Array(a) = &mut *o.kind.borrow_mut() {
                // what was there is dropped after the borrow ends
                if i == len { a.push(std::mem::replace(&mut v, Value::Undef)) } else { std::mem::swap(&mut a[i], &mut v) }
            }
            return Ok(());
        }
        self.check((i - len + len / 2 + 1).saturating_mul(48))?;
        if let Kind::Array(a) = &mut *o.kind.borrow_mut() {
            if i > a.len() {
                a.resize(i, Value::Undef);
            }
            a.push(v);
        }
        Ok(())
    }

    pub fn set_key(&mut self, o: &Value, k: &Value, v: Value) -> R<()> {
        if let (Value::Obj(o), Value::Num(n)) = (o, k) {
            let i = *n as usize;
            if i as f64 == *n && !o.frozen.get() && matches!(&*o.kind.borrow(), Kind::Array(_) | Kind::Typed(..)) {
                return self.set_index(o, i, v);
            }
        }
        let k = self.to_key(k)?;
        self.set(o, k, v)
    }

    /// Own property names the way `for in` and Object.keys list them: numbers first, in order.
    pub fn keys(&mut self, v: &Value) -> R<Vec<Rc<str>>> {
        let o = match v {
            Value::Obj(o) => o,
            Value::Str(s) => return Ok((0..s.encode_utf16().count()).map(|i| i.to_string().into()).collect()),
            _ => return Ok(vec![]),
        };
        let mut out: Vec<Rc<str>> = match &*o.kind.borrow() {
            Kind::Array(v) => (0..v.len()).map(|i| i.to_string().into()).collect(),
            Kind::Typed(_, v) => (0..v.len()).map(|i| i.to_string().into()).collect(),
            Kind::Part(g, id) => self.web_keys(*g, *id).into_iter().map(|s| s.into()).collect(),
            _ => vec![],
        };
        let names: Vec<Rc<str>> = o.props.borrow().list.iter().map(|p| self.atoms.name(p.0)).collect();
        self.charge(names.len() + out.len())?;
        let mut nums: Vec<(usize, Rc<str>)> = names.iter().filter_map(|n| index_of(n).map(|i| (i, n.clone()))).collect();
        nums.sort_by_key(|n| n.0);
        out.extend(nums.into_iter().map(|n| n.1));
        out.extend(names.into_iter().filter(|n| index_of(n).is_none()));
        Ok(out)
    }

    // ---------- operators ----------

    pub fn add(&mut self, l: Value, r: Value) -> R {
        if let (Value::Num(x), Value::Num(y)) = (&l, &r) {
            return Ok(Value::Num(x + y));
        }
        let (l, r) = (
            if matches!(l, Value::Obj(_)) { self.primitive(&l, true)? } else { l },
            if matches!(r, Value::Obj(_)) { self.primitive(&r, true)? } else { r },
        );
        if matches!(l, Value::Str(_)) || matches!(r, Value::Str(_)) {
            let rs = self.to_str(&r)?;
            let mut ls = if let Value::Str(s) = l { s } else { self.to_str(&l)? };
            self.check_string(ls.len() + rs.len())?;
            self.steps += (rs.len() / 64) as u64;
            // a text nobody else holds grows in place, so building a long one stays quick
            if let Some(s) = Rc::get_mut(&mut ls) {
                s.push_str(&rs);
                return Ok(Value::Str(ls));
            }
            self.steps += (ls.len() / 64) as u64;
            let mut s = String::with_capacity(ls.len() + rs.len());
            s.push_str(&ls);
            s.push_str(&rs);
            return Ok(Value::Str(Rc::new(s)));
        }
        Ok(Value::Num(self.to_num(&l)? + self.to_num(&r)?))
    }

    pub fn strict_eq(&self, l: &Value, r: &Value) -> bool {
        match (l, r) {
            (Value::Num(a), Value::Num(b)) => a == b,
            (Value::Str(a), Value::Str(b)) => a == b,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Obj(a), Value::Obj(b)) => Rc::ptr_eq(a, b),
            (Value::Undef, Value::Undef) | (Value::Null, Value::Null) => true,
            _ => false,
        }
    }

    /// Like ===, but NaN equals NaN: how Set, Map and includes compare.
    pub fn same(&self, l: &Value, r: &Value) -> bool {
        matches!((l, r), (Value::Num(a), Value::Num(b)) if a.is_nan() && b.is_nan()) || self.strict_eq(l, r)
    }

    fn loose_eq(&mut self, l: &Value, r: &Value) -> R<bool> {
        use Value::*;
        Ok(match (l, r) {
            (Undef | Null, Undef | Null) => true,
            (Undef | Null, _) | (_, Undef | Null) => false,
            (Num(_), Num(_)) | (Str(_), Str(_)) | (Bool(_), Bool(_)) | (Obj(_), Obj(_)) => self.strict_eq(l, r),
            (Obj(_), _) => {
                let p = self.primitive(l, true)?;
                self.loose_eq(&p, r)?
            }
            (_, Obj(_)) => {
                let p = self.primitive(r, true)?;
                self.loose_eq(l, &p)?
            }
            _ => self.to_num(l)? == self.to_num(r)?,
        })
    }

    fn binary(&mut self, op: Op, l: Value, r: Value) -> R {
        if let (Value::Num(x), Value::Num(y)) = (&l, &r) {
            let (x, y) = (*x, *y);
            match op {
                Op::Add => return Ok(Value::Num(x + y)),
                Op::Sub => return Ok(Value::Num(x - y)),
                Op::Mul => return Ok(Value::Num(x * y)),
                Op::Div => return Ok(Value::Num(x / y)),
                Op::Lt => return Ok(Value::Bool(x < y)),
                Op::Gt => return Ok(Value::Bool(x > y)),
                Op::Le => return Ok(Value::Bool(x <= y)),
                Op::Ge => return Ok(Value::Bool(x >= y)),
                _ => {}
            }
        }
        Ok(match op {
            Op::Add => return self.add(l, r),
            Op::SEq => Value::Bool(self.strict_eq(&l, &r)),
            Op::SNe => Value::Bool(!self.strict_eq(&l, &r)),
            Op::Eq => Value::Bool(self.loose_eq(&l, &r)?),
            Op::Ne => Value::Bool(!self.loose_eq(&l, &r)?),
            Op::Lt | Op::Gt | Op::Le | Op::Ge => {
                let (l, r) = (self.primitive(&l, true)?, self.primitive(&r, true)?);
                let ord = if let (Value::Str(a), Value::Str(b)) = (&l, &r) {
                    Some(a.cmp(b))
                } else {
                    self.to_num(&l)?.partial_cmp(&self.to_num(&r)?)
                };
                Value::Bool(ord.is_some_and(|o| match op {
                    Op::Lt => o.is_lt(),
                    Op::Gt => o.is_gt(),
                    Op::Le => o.is_le(),
                    _ => o.is_ge(),
                }))
            }
            Op::Sub => Value::Num(self.to_num(&l)? - self.to_num(&r)?),
            Op::Mul => Value::Num(self.to_num(&l)? * self.to_num(&r)?),
            Op::Div => Value::Num(self.to_num(&l)? / self.to_num(&r)?),
            Op::Rem => Value::Num(self.to_num(&l)? % self.to_num(&r)?),
            Op::Pow => Value::Num(super::pow(self.to_num(&l)?, self.to_num(&r)?)),
            Op::BitAnd => Value::Num((self.to_i32(&l)? & self.to_i32(&r)?) as f64),
            Op::BitOr => Value::Num((self.to_i32(&l)? | self.to_i32(&r)?) as f64),
            Op::BitXor => Value::Num((self.to_i32(&l)? ^ self.to_i32(&r)?) as f64),
            Op::Shl => Value::Num(self.to_i32(&l)?.wrapping_shl(self.to_u32(&r)?) as f64),
            Op::Shr => Value::Num(self.to_i32(&l)?.wrapping_shr(self.to_u32(&r)?) as f64),
            Op::UShr => Value::Num(self.to_u32(&l)?.wrapping_shr(self.to_u32(&r)?) as f64),
            Op::In => {
                let k = self.to_key(&l)?;
                if !matches!(r, Value::Obj(_)) {
                    return self.type_error("right side of 'in' is not an object");
                }
                Value::Bool(!matches!(self.lookup(&r, k)?, Found::Nothing))
            }
            Op::InstanceOf => {
                let Value::Obj(c) = &r else { return self.type_error("right side of 'instanceof' is not callable") };
                let want = self.get(&r, a::PROTOTYPE)?;
                let elem = matches!(&*c.kind.borrow(), Kind::Ctor(Ctor::Element));
                let Value::Obj(o) = &l else { return Ok(Value::Bool(false)) };
                if elem {
                    return Ok(Value::Bool(matches!(&*o.kind.borrow(), Kind::Node(_))));
                }
                let mut p = o.proto.borrow().clone();
                let mut hit = false;
                for _ in 0..100 {
                    let Some(q) = p else { break };
                    if matches!(&want, Value::Obj(w) if Rc::ptr_eq(w, &q)) {
                        hit = true;
                        break;
                    }
                    p = q.proto.borrow().clone();
                }
                Value::Bool(hit)
            }
            Op::And | Op::Or | Op::Nullish => Value::Undef,
        })
    }

    // ---------- calls ----------

    pub fn callable(&self, v: &Value) -> bool {
        matches!(v, Value::Obj(o) if matches!(&*o.kind.borrow(), Kind::Closure(..) | Kind::Native(..) | Kind::Bound(..) | Kind::Ctor(_)))
    }

    pub fn call(&mut self, f: &Value, this: Value, args: Vec<Value>) -> R {
        enum C { Fn(Rc<Func>, Rc<Env>, Value), Nat(Group, &'static str), Bound(Value, Value, Vec<Value>), Ctor(Ctor) }
        let c = match f {
            Value::Obj(o) => match &*o.kind.borrow() {
                Kind::Closure(f, e, t) => Some(C::Fn(f.clone(), e.clone(), if f.arrow { t.clone() } else { this.clone() })),
                Kind::Native(g, n) => Some(C::Nat(*g, n)),
                Kind::Bound(f, t, a) => Some(C::Bound(f.clone(), t.clone(), a.clone())),
                Kind::Ctor(c) => Some(C::Ctor(*c)),
                _ => None,
            },
            _ => None,
        };
        match c {
            Some(C::Fn(f, e, this)) => self.run_func(&f, e, this, args),
            Some(C::Nat(g, n)) => self.builtin(g, n, &this, &args),
            Some(C::Bound(f, t, mut pre)) => {
                self.tick()?;
                pre.extend(args);
                self.call(&f, t, pre)
            }
            Some(C::Ctor(c)) => self.construct_builtin(c, &args, false),
            None => self.type_error("value is not a function"),
        }
    }

    fn run_func(&mut self, f: &Rc<Func>, parent: Rc<Env>, this: Value, args: Vec<Value>) -> R {
        self.tick()?;
        let env = Env::new(Some(parent));
        {
            let mut vars = env.vars.borrow_mut();
            vars.reserve(f.params.len() + f.vars.len() + f.body.scope.lex.len() + f.body.scope.funcs.len());
            if f.uses_args {
                let v = self.array(args.clone());
                vars.push((a::ARGUMENTS, v, false));
            }
        }
        let saved = std::mem::replace(&mut self.this, this);
        let r = self.run_body(f, &env, args);
        self.this = saved;
        r
    }

    fn run_body(&mut self, f: &Rc<Func>, env: &Rc<Env>, args: Vec<Value>) -> R {
        let extra = if f.rest.is_some() && args.len() > f.params.len() { args[f.params.len()..].to_vec() } else { vec![] };
        let mut args = args.into_iter();
        for (p, default) in &f.params {
            let mut v = args.next().unwrap_or(Value::Undef);
            if let (Value::Undef, Some(d)) = (&v, default) {
                v = self.eval(d, env)?;
            }
            self.bind(p, v, env, Some(DeclKind::Let))?;
        }
        if let Some(p) = &f.rest {
            let v = self.array(extra);
            self.bind(p, v, env, Some(DeclKind::Let))?;
        }
        for n in &f.vars {
            let mut vars = env.vars.borrow_mut();
            if !vars.iter().any(|v| v.0 == *n) {
                vars.push((*n, Value::Undef, false));
            }
        }
        self.open_scope(&f.body.scope, env);
        for s in &f.body.body {
            if let Comp::Return(v) = self.exec(s, env)? {
                return Ok(v);
            }
        }
        Ok(Value::Undef)
    }

    pub fn construct(&mut self, f: &Value, args: Vec<Value>) -> R {
        let Value::Obj(o) = f else { return self.type_error("value is not a constructor") };
        let ctor = match &*o.kind.borrow() {
            Kind::Ctor(c) => Some(*c),
            Kind::Closure(f, ..) if !f.arrow => None,
            _ => return Err(Ab::Throw(self.error_value("TypeError", "value is not a constructor"))),
        };
        if let Some(c) = ctor {
            return self.construct_builtin(c, &args, true);
        }
        let p = self.get(f, a::PROTOTYPE)?;
        let o = self.obj(Kind::Plain, if let Value::Obj(p) = p { Some(p) } else { None });
        let this = Value::Obj(o);
        let r = self.call(f, this.clone(), args)?;
        Ok(if matches!(r, Value::Obj(_)) { r } else { this })
    }

    // ---------- variables ----------

    fn read_var(&mut self, n: Atom, env: &Rc<Env>) -> R {
        let mut e = Some(env);
        while let Some(x) = e {
            if let Some(v) = x.vars.borrow().iter().find(|v| v.0 == n) {
                if matches!(v.1, Value::Unset) {
                    break;
                }
                return Ok(v.1.clone());
            }
            e = x.parent.as_ref();
        }
        let name = self.atoms.name(n);
        if e.is_some() {
            return self.fail("ReferenceError", format!("{name} is used before its line has run"));
        }
        let g = Value::Obj(self.global.clone());
        match self.lookup(&g, n)? {
            Found::Val(v) => return Ok(v),
            Found::Builtin(g @ Group::Window, b) => return Ok(self.native(g, b)),
            _ => {}
        }
        // browsers also give every element with an id a global name
        if let Some(id) = self.dom.by_id(&name) {
            return Ok(self.node(id));
        }
        self.fail("ReferenceError", format!("{name} is not defined"))
    }

    fn write_var(&mut self, n: Atom, v: Value, env: &Rc<Env>) -> R<()> {
        let mut e = Some(env);
        while let Some(x) = e {
            if let Some(slot) = x.vars.borrow_mut().iter_mut().find(|v| v.0 == n) {
                if slot.2 || matches!(slot.1, Value::Unset) {
                    break;
                }
                slot.1 = v;
                return Ok(());
            }
            e = x.parent.as_ref();
        }
        if e.is_some() {
            let name = self.atoms.name(n);
            return self.type_error(format!("{name} cannot be changed here"));
        }
        let g = Value::Obj(self.global.clone());
        self.set(&g, n, v)
    }

    /// Takes a text variable out of its slot, so `s += x` can grow it in place.
    fn take_text(&mut self, n: Atom, env: &Rc<Env>, held: &Rc<String>) {
        let mut e = Some(env);
        while let Some(x) = e {
            if let Some(slot) = x.vars.borrow_mut().iter_mut().find(|v| v.0 == n) {
                if matches!(&slot.1, Value::Str(s) if !slot.2 && Rc::ptr_eq(s, held)) {
                    slot.1 = Value::Undef;
                }
                return;
            }
            e = x.parent.as_ref();
        }
    }

    /// Stores `v` in a pattern. With `kind` the names are new here, without it they exist.
    fn bind(&mut self, p: &Pat, v: Value, env: &Rc<Env>, kind: Option<DeclKind>) -> R<()> {
        match p {
            Pat::Ident(n) => match kind {
                Some(DeclKind::Var) | None => self.write_var(*n, v, env),
                Some(k) => {
                    env.declare(*n, v, k == DeclKind::Const);
                    Ok(())
                }
            },
            Pat::Expr(e) => match e {
                Expr::Member(o, k, _) => {
                    let o = self.eval(o, env)?;
                    self.set(&o, *k, v)
                }
                Expr::Index(o, k, _) => {
                    let o = self.eval(o, env)?;
                    let k = self.eval(k, env)?;
                    self.set_key(&o, &k, v)
                }
                _ => Ok(()),
            },
            Pat::Array(items, rest) => {
                let mut vals = self.items(&v)?.into_iter();
                for it in items {
                    let mut v = vals.next().unwrap_or(Value::Undef);
                    let Some((p, d)) = it else { continue };
                    if let (Value::Undef, Some(d)) = (&v, d) {
                        v = self.eval(d, env)?;
                    }
                    self.bind(p, v, env, kind)?;
                }
                if let Some(p) = rest {
                    let v = self.array(vals.collect());
                    self.bind(p, v, env, kind)?;
                }
                Ok(())
            }
            Pat::Object(items, rest) => {
                if matches!(v, Value::Undef | Value::Null) {
                    return self.type_error("Cannot destructure an empty value");
                }
                let mut seen = Vec::new();
                for (k, p, d) in items {
                    let k = match k {
                        Key::Name(n) => *n,
                        Key::Computed(e) => {
                            let k = self.eval(e, env)?;
                            self.to_key(&k)?
                        }
                        Key::Spread => continue,
                    };
                    seen.push(k);
                    let mut x = self.get(&v, k)?;
                    if let (Value::Undef, Some(d)) = (&x, d) {
                        x = self.eval(d, env)?;
                    }
                    self.bind(p, x, env, kind)?;
                }
                if let Some(p) = rest {
                    let o = self.plain();
                    for k in self.keys(&v)? {
                        let k = self.atoms.get(&k);
                        if !seen.contains(&k) {
                            let x = self.get(&v, k)?;
                            o.props.borrow_mut().set(k, x);
                        }
                    }
                    self.bind(p, Value::Obj(o), env, kind)?;
                }
                Ok(())
            }
        }
    }

    // ---------- statements ----------

    /// Runs one `<script>`: its variables are shared with the scripts after it.
    pub fn run_script(&mut self, f: &Func) -> R {
        let env = self.genv.clone();
        for n in &f.vars {
            if self.global.props.borrow().get(*n).is_none() {
                self.global.props.borrow_mut().set(*n, Value::Undef);
            }
        }
        self.open_lex(&f.body.scope.lex, &env);
        for fun in &f.body.scope.funcs {
            let v = self.closure(fun, &env);
            self.global.props.borrow_mut().set(fun.name, v);
        }
        for s in &f.body.body {
            if let Comp::Return(v) = self.exec(s, &env)? {
                return Ok(v);
            }
        }
        Ok(Value::Undef)
    }

    fn open_lex(&mut self, lex: &Lex, env: &Rc<Env>) {
        let mut vars = env.vars.borrow_mut();
        for (n, c) in lex {
            match vars.iter_mut().find(|v| v.0 == *n) {
                Some(v) => *v = (*n, Value::Unset, *c),
                None => vars.push((*n, Value::Unset, *c)),
            }
        }
    }

    fn open_scope(&mut self, s: &Scope, env: &Rc<Env>) {
        self.open_lex(&s.lex, env);
        for f in &s.funcs {
            let v = self.closure(f, env);
            env.declare(f.name, v, false);
        }
    }

    pub fn closure(&mut self, f: &Rc<Func>, env: &Rc<Env>) -> Value {
        let mut env = env.clone();
        if f.self_ref {
            env = Env::new(Some(env));
        }
        // from here on the scope can be part of a loop, so the sweep has to know it
        let mut e = Some(&env);
        while let Some(x) = e.filter(|x| !x.tracked.get()) {
            x.tracked.set(true);
            if self.envs.len() == self.envs.capacity() {
                self.envs.retain(|w| w.strong_count() > 0);
                let n = self.envs.len();
                self.envs.reserve(n.max(256));
            }
            self.envs.push(Rc::downgrade(x));
            e = x.parent.as_ref();
        }
        let p = self.proto("Function");
        let this = if f.arrow { self.this.clone() } else { Value::Undef };
        let v = Value::Obj(self.obj(Kind::Closure(f.clone(), env.clone(), this), p));
        if f.self_ref {
            env.declare(f.name, v.clone(), false);
        }
        v
    }

    fn block(&mut self, b: &Block, env: &Rc<Env>) -> R<Comp> {
        if b.scope.lex.is_empty() && b.scope.funcs.is_empty() {
            return self.list(&b.body, env);
        }
        let env = Env::new(Some(env.clone()));
        self.open_scope(&b.scope, &env);
        self.list(&b.body, &env)
    }

    fn list(&mut self, body: &[Stmt], env: &Rc<Env>) -> R<Comp> {
        for s in body {
            match self.exec(s, env)? {
                Comp::Normal => {}
                c => return Ok(c),
            }
        }
        Ok(Comp::Normal)
    }

    fn exec(&mut self, s: &Stmt, env: &Rc<Env>) -> R<Comp> {
        self.tick()?;
        match s {
            Stmt::Expr(e) => {
                self.eval(e, env)?;
            }
            Stmt::Decl(kind, list) => {
                for (p, init) in list {
                    let v = match init {
                        Some(e) => self.eval(e, env)?,
                        None if *kind == DeclKind::Var => continue,
                        None => Value::Undef,
                    };
                    self.init(p, v, env, *kind)?;
                }
            }
            Stmt::Block(b) => return self.block(b, env),
            Stmt::If(c, t, e) => {
                let c = self.eval(c, env)?;
                if self.truthy(&c) {
                    return self.exec(t, env);
                } else if let Some(e) = e {
                    return self.exec(e, env);
                }
            }
            Stmt::Return(e) => {
                let v = match e {
                    Some(e) => self.eval(e, env)?,
                    None => Value::Undef,
                };
                return Ok(Comp::Return(v));
            }
            Stmt::Throw(e) => {
                let v = self.eval(e, env)?;
                return Err(Ab::Throw(v));
            }
            Stmt::Break => return Ok(Comp::Break),
            Stmt::Continue => return Ok(Comp::Continue),
            Stmt::Empty => {}
            s => return self.exec_big(s, env),
        }
        Ok(Comp::Normal)
    }

    /// Like bind for a declaration; let and const slots already exist and are still unset.
    fn init(&mut self, p: &Pat, v: Value, env: &Rc<Env>, kind: DeclKind) -> R<()> {
        self.bind(p, v, env, Some(kind))
    }

    // apart from exec so that a plain call does not pay for the space these need
    #[inline(never)]
    fn exec_big(&mut self, s: &Stmt, env: &Rc<Env>) -> R<Comp> {
        match s {
            Stmt::For { lex, init, test, step, body, closure } => {
                let mut scope = if lex.is_empty() { env.clone() } else { Env::new(Some(env.clone())) };
                self.open_lex(lex, &scope);
                if let Some(i) = init {
                    self.exec(i, &scope)?;
                }
                loop {
                    self.tick()?;
                    if let Some(t) = test {
                        let t = self.eval(t, &scope)?;
                        if !self.truthy(&t) {
                            break;
                        }
                    }
                    match self.exec(body, &scope)? {
                        Comp::Break => break,
                        r @ Comp::Return(_) => return Ok(r),
                        _ => {}
                    }
                    if *closure && !lex.is_empty() {
                        // a function made in this turn keeps this turn's variables
                        let next = Env::new(Some(env.clone()));
                        *next.vars.borrow_mut() = scope.vars.borrow().clone();
                        scope = next;
                    }
                    if let Some(s) = step {
                        self.eval(s, &scope)?;
                    }
                }
            }
            Stmt::ForEach { kind, lex, pat, iter, of, body } => {
                let v = self.eval(iter, env)?;
                let items = if *of { self.items(&v)? } else { self.keys(&v)?.iter().map(|k| Value::Str(Rc::new(k.to_string()))).collect() };
                for x in items {
                    self.tick()?;
                    let scope = if lex.is_empty() { env.clone() } else { Env::new(Some(env.clone())) };
                    self.open_lex(lex, &scope);
                    self.bind(pat, x, &scope, *kind)?;
                    match self.exec(body, &scope)? {
                        Comp::Break => break,
                        r @ Comp::Return(_) => return Ok(r),
                        _ => {}
                    }
                }
            }
            Stmt::While(c, body) => loop {
                let t = self.eval(c, env)?;
                if !self.truthy(&t) {
                    break;
                }
                match self.exec(body, env)? {
                    Comp::Break => break,
                    r @ Comp::Return(_) => return Ok(r),
                    _ => {}
                }
            },
            Stmt::DoWhile(body, c) => loop {
                match self.exec(body, env)? {
                    Comp::Break => break,
                    r @ Comp::Return(_) => return Ok(r),
                    _ => {}
                }
                let t = self.eval(c, env)?;
                if !self.truthy(&t) {
                    break;
                }
            },
            Stmt::Switch(d, cases, scope) => {
                let v = self.eval(d, env)?;
                let env = Env::new(Some(env.clone()));
                self.open_scope(scope, &env);
                let mut start = None;
                for (i, (t, _)) in cases.iter().enumerate() {
                    if let Some(t) = t {
                        let t = self.eval(t, &env)?;
                        if self.strict_eq(&v, &t) {
                            start = Some(i);
                            break;
                        }
                    }
                }
                let Some(start) = start.or_else(|| cases.iter().position(|c| c.0.is_none())) else { return Ok(Comp::Normal) };
                for (_, body) in &cases[start..] {
                    match self.list(body, &env)? {
                        Comp::Normal => {}
                        Comp::Break => break,
                        c => return Ok(c),
                    }
                }
            }
            Stmt::Try(b, c, f) => {
                let mut r = self.block(b, env);
                if let (Err(Ab::Throw(_)), Some((p, lex, body))) = (&r, c) {
                    let Err(Ab::Throw(e)) = r else { return r };
                    let env = Env::new(Some(env.clone()));
                    self.open_lex(lex, &env);
                    r = match p {
                        Some(p) => self.bind(p, e, &env, Some(DeclKind::Let)).and_then(|_| self.block(body, &env)),
                        None => self.block(body, &env),
                    };
                }
                if let (Some(f), false) = (f, matches!(r, Err(Ab::Stop(_)))) {
                    match self.block(f, env)? {
                        Comp::Normal => {}
                        c => return Ok(c),
                    }
                }
                return r;
            }
            _ => {}
        }
        Ok(Comp::Normal)
    }

    // ---------- expressions ----------

    fn eval(&mut self, e: &Expr, env: &Rc<Env>) -> R {
        self.tick()?;
        match e {
            Expr::Num(n) => Ok(Value::Num(*n)),
            Expr::Str(s) => Ok(Value::Str(s.clone())),
            Expr::Ident(n) => self.read_var(*n, env),
            Expr::Bool(b) => Ok(Value::Bool(*b)),
            Expr::Null => Ok(Value::Null),
            Expr::Hole => Ok(Value::Undef),
            Expr::This => Ok(self.this.clone()),
            Expr::Func(f) => Ok(self.closure(f, env)),
            Expr::Binary(op, l, r) => self.eval_binary(*op, l, r, env),
            Expr::Cond(c, t, f) => {
                let c = self.eval(c, env)?;
                let next = if self.truthy(&c) { t } else { f };
                self.eval(next, env)
            }
            Expr::Member(o, k, opt) => {
                let o = self.eval(o, env)?;
                if *opt && matches!(o, Value::Undef | Value::Null) {
                    return Err(Ab::Short);
                }
                self.get(&o, *k)
            }
            Expr::Index(o, k, opt) => {
                let o = self.eval(o, env)?;
                if *opt && matches!(o, Value::Undef | Value::Null) {
                    return Err(Ab::Short);
                }
                let k = self.eval(k, env)?;
                self.get_key(&o, &k)
            }
            Expr::Call(f, args, opt) => self.eval_call(f, args, *opt, env),
            Expr::Assign(op, p, r) => self.eval_assign(*op, p, r, env),
            e => self.eval_big(e, env),
        }
    }

    fn eval_binary(&mut self, op: Op, l: &Expr, r: &Expr, env: &Rc<Env>) -> R {
        let l = self.eval(l, env)?;
        let skip = match op {
            Op::And => !self.truthy(&l),
            Op::Or => self.truthy(&l),
            Op::Nullish => !matches!(l, Value::Undef | Value::Null),
            _ => {
                let r = self.eval(r, env)?;
                return self.binary(op, l, r);
            }
        };
        if skip { Ok(l) } else { self.eval(r, env) }
    }

    fn eval_args(&mut self, args: &[Expr], env: &Rc<Env>) -> R<Vec<Value>> {
        let mut out = Vec::with_capacity(args.len());
        for x in args {
            if let Expr::Spread(x) = x {
                let v = self.eval(x, env)?;
                out.extend(self.items(&v)?);
            } else {
                out.push(self.eval(x, env)?);
            }
        }
        Ok(out)
    }

    fn eval_call(&mut self, f: &Expr, args: &[Expr], opt: bool, env: &Rc<Env>) -> R {
        let (this, found) = match f {
            Expr::Member(o, k, o_opt) => {
                let this = self.eval(o, env)?;
                if *o_opt && matches!(this, Value::Undef | Value::Null) {
                    return Err(Ab::Short);
                }
                let found = self.lookup(&this, *k)?;
                (this, found)
            }
            Expr::Index(o, k, o_opt) => {
                let this = self.eval(o, env)?;
                if *o_opt && matches!(this, Value::Undef | Value::Null) {
                    return Err(Ab::Short);
                }
                let k = self.eval(k, env)?;
                let f = self.get_key(&this, &k)?;
                (this, Found::Val(f))
            }
            f => (Value::Undef, Found::Val(self.eval(f, env)?)),
        };
        if opt && matches!(found, Found::Nothing | Found::Val(Value::Undef | Value::Null)) {
            return Err(Ab::Short);
        }
        match found {
            Found::Builtin(g, n) => {
                let args = self.eval_args(args, env)?;
                self.builtin(g, n, &this, &args)
            }
            Found::Val(v) if self.callable(&v) => {
                let args = self.eval_args(args, env)?;
                self.call(&v, this, args)
            }
            _ => {
                let name = match f {
                    Expr::Member(_, k, _) | Expr::Ident(k) => self.atoms.name(*k).to_string(),
                    _ => "value".into(),
                };
                self.type_error(format!("{name} is not a function"))
            }
        }
    }

    fn eval_assign(&mut self, op: Option<Op>, p: &Pat, r: &Expr, env: &Rc<Env>) -> R {
        let Some(op) = op else {
            // the target's object and key come before the value, as written
            if let Pat::Expr(Expr::Member(o, k, _)) = p {
                let o = self.eval(o, env)?;
                let v = self.eval(r, env)?;
                self.set(&o, *k, v.clone())?;
                return Ok(v);
            }
            if let Pat::Expr(Expr::Index(o, k, _)) = p {
                let o = self.eval(o, env)?;
                let k = self.eval(k, env)?;
                let v = self.eval(r, env)?;
                self.set_key(&o, &k, v.clone())?;
                return Ok(v);
            }
            let v = self.eval(r, env)?;
            self.bind(p, v.clone(), env, None)?;
            return Ok(v);
        };
        let (o, k) = match p {
            Pat::Ident(_) => (Value::Undef, Value::Undef),
            Pat::Expr(Expr::Member(o, k, _)) => {
                let o = self.eval(o, env)?;
                (o, Value::Str(Rc::new(self.atoms.name(*k).to_string())))
            }
            Pat::Expr(Expr::Index(o, k, _)) => {
                let o = self.eval(o, env)?;
                (o, self.eval(k, env)?)
            }
            _ => return Ok(Value::Undef),
        };
        let old = if let Pat::Ident(n) = p { self.read_var(*n, env)? } else { self.get_key(&o, &k)? };
        let v = match op {
            Op::And if !self.truthy(&old) => return Ok(old),
            Op::Or if self.truthy(&old) => return Ok(old),
            Op::Nullish if !matches!(old, Value::Undef | Value::Null) => return Ok(old),
            Op::And | Op::Or | Op::Nullish => self.eval(r, env)?,
            op => {
                let r = self.eval(r, env)?;
                if let (Op::Add, Pat::Ident(n), Value::Str(s)) = (op, p, &old) {
                    let keep = if matches!(r, Value::Obj(_)) { Value::Str(Rc::new(self.to_str(&r)?.to_string())) } else { r };
                    self.take_text(*n, env, s);
                    let v = self.add(old, keep)?;
                    self.write_var(*n, v.clone(), env)?;
                    return Ok(v);
                }
                self.binary(op, old, r)?
            }
        };
        if let Pat::Ident(n) = p {
            self.write_var(*n, v.clone(), env)?;
        } else {
            self.set_key(&o, &k, v.clone())?;
        }
        Ok(v)
    }

    #[inline(never)]
    fn eval_big(&mut self, e: &Expr, env: &Rc<Env>) -> R {
        match e {
            Expr::Array(items) => {
                let v = self.eval_args(items, env)?;
                Ok(self.array(v))
            }
            Expr::Object(props) => {
                let o = self.plain();
                for (k, v) in props {
                    let k = match k {
                        Key::Name(n) => *n,
                        Key::Computed(e) => {
                            let k = self.eval(e, env)?;
                            self.to_key(&k)?
                        }
                        Key::Spread => {
                            let v = self.eval(v, env)?;
                            self.copy_props(&v, &o)?;
                            continue;
                        }
                    };
                    let v = self.eval(v, env)?;
                    o.props.borrow_mut().set(k, v);
                }
                Ok(Value::Obj(o))
            }
            Expr::Tpl(strs, exprs) => {
                let mut out = String::new();
                for (i, s) in strs.iter().enumerate() {
                    out.push_str(s);
                    if let Some(e) = exprs.get(i) {
                        let v = self.eval(e, env)?;
                        out.push_str(&*self.to_str(&v)?);
                    }
                    self.check_string(out.len())?;
                }
                Ok(self.str(out))
            }
            Expr::Regex(s, f) => self.regex(s.clone(), f.clone()),
            Expr::Unary(op, x) => {
                match (op, &**x) {
                    (Un::TypeOf, Expr::Ident(n)) => {
                        // typeof of an unknown name is not an error
                        let v = match self.read_var(*n, env) {
                            Err(Ab::Throw(_)) => Value::Undef,
                            r => r?,
                        };
                        return Ok(self.str(self.type_of(&v)));
                    }
                    (Un::Delete, Expr::Member(..) | Expr::Index(..)) => {
                        let (o, k) = match &**x {
                            Expr::Member(o, k, _) => (self.eval(o, env)?, *k),
                            Expr::Index(o, k, _) => {
                                let o = self.eval(o, env)?;
                                let k = self.eval(k, env)?;
                                (o, self.to_key(&k)?)
                            }
                            _ => return Ok(Value::Bool(true)),
                        };
                        self.delete(&o, k)?;
                        return Ok(Value::Bool(true));
                    }
                    _ => {}
                }
                let v = self.eval(x, env)?;
                Ok(match op {
                    Un::Not => Value::Bool(!self.truthy(&v)),
                    Un::Neg => Value::Num(-self.to_num(&v)?),
                    Un::Plus => Value::Num(self.to_num(&v)?),
                    Un::BitNot => Value::Num(!self.to_i32(&v)? as f64),
                    Un::TypeOf => self.str(self.type_of(&v)),
                    Un::Void => Value::Undef,
                    Un::Delete => Value::Bool(true),
                })
            }
            Expr::Update(prefix, d, t) => {
                let (old, new);
                match &**t {
                    Expr::Ident(n) => {
                        let v = self.read_var(*n, env)?;
                        old = self.to_num(&v)?;
                        new = old + d;
                        self.write_var(*n, Value::Num(new), env)?;
                    }
                    Expr::Member(o, k, _) => {
                        let o = self.eval(o, env)?;
                        let v = self.get(&o, *k)?;
                        old = self.to_num(&v)?;
                        new = old + d;
                        self.set(&o, *k, Value::Num(new))?;
                    }
                    Expr::Index(o, k, _) => {
                        let o = self.eval(o, env)?;
                        let k = self.eval(k, env)?;
                        let v = self.get_key(&o, &k)?;
                        old = self.to_num(&v)?;
                        new = old + d;
                        self.set_key(&o, &k, Value::Num(new))?;
                    }
                    _ => return Ok(Value::Undef),
                }
                Ok(Value::Num(if *prefix { new } else { old }))
            }
            Expr::New(c, args) => {
                let c = self.eval(c, env)?;
                let args = self.eval_args(args, env)?;
                self.construct(&c, args)
            }
            Expr::Chain(x) => match self.eval(x, env) {
                Err(Ab::Short) => Ok(Value::Undef),
                r => r,
            },
            Expr::Seq(v) => {
                let mut last = Value::Undef;
                for x in v {
                    last = self.eval(x, env)?;
                }
                Ok(last)
            }
            _ => Ok(Value::Undef),
        }
    }

    pub fn type_of(&self, v: &Value) -> &'static str {
        match v {
            Value::Undef | Value::Unset => "undefined",
            Value::Null => "object",
            Value::Bool(_) => "boolean",
            Value::Num(_) => "number",
            Value::Str(_) => "string",
            Value::Obj(_) if self.callable(v) => "function",
            Value::Obj(_) => "object",
        }
    }

    fn delete(&mut self, o: &Value, k: Atom) -> R<()> {
        let Value::Obj(o) = o else { return Ok(()) };
        if o.frozen.get() {
            return Ok(());
        }
        if matches!(&*o.kind.borrow(), Kind::Part(..)) {
            return self.web_delete(o, k);
        }
        if let (Kind::Array(v), Some(i)) = (&mut *o.kind.borrow_mut(), index_of(&self.atoms.name(k))) {
            if let Some(x) = v.get_mut(i) {
                *x = Value::Undef;
            }
            return Ok(());
        }
        o.props.borrow_mut().remove(k);
        Ok(())
    }

    pub fn copy_props(&mut self, from: &Value, to: &ObjRef) -> R<()> {
        let to = Value::Obj(to.clone());
        for k in self.keys(from)? {
            let k = self.atoms.get(&k);
            let v = self.get(from, k)?;
            self.set(&to, k, v)?;
        }
        Ok(())
    }

    pub fn regex(&mut self, src: Rc<String>, flags: Rc<String>) -> R {
        match Regex::new(&src, &flags) {
            Ok(r) => {
                let p = self.proto("RegExp");
                Ok(Value::Obj(self.obj(Kind::Regex(Rc::new(r), src, flags), p)))
            }
            Err(e) => self.fail("SyntaxError", format!("Invalid regular expression: {e}")),
        }
    }

    // ---------- sweep ----------

    /// Frees values and elements nothing can reach any more. Only between events, when no
    /// script is half way through.
    pub fn sweep(&mut self) {
        enum T { V(Value), E(Rc<Env>), N(Id) }
        self.epoch += 1;
        let epoch = self.epoch;
        let mut todo = vec![T::V(Value::Obj(self.global.clone())), T::E(self.genv.clone()), T::V(self.this.clone()), T::N(super::dom::DOC), T::N(super::dom::WINDOW)];
        todo.extend(self.protos.values().map(|p| T::V(Value::Obj(p.clone()))));
        todo.extend(self.web.timers.iter().map(|t| T::V(t.func.clone())));
        todo.extend(self.web.timers.iter().flat_map(|t| &t.args).map(|v| T::V(v.clone())));
        todo.extend(self.web.focus.map(T::N));
        if let Some(Scroll::To(n)) = self.web.scroll {
            todo.push(T::N(n));
        }
        while let Some(t) = todo.pop() {
            match t {
                T::V(Value::Obj(o)) => {
                    if o.mark.replace(epoch) == epoch {
                        continue;
                    }
                    todo.extend(o.props.borrow().list.iter().filter(|p| matches!(p.1, Value::Obj(_))).map(|p| T::V(p.1.clone())));
                    todo.extend(o.proto.borrow().iter().map(|p| T::V(Value::Obj(p.clone()))));
                    match &*o.kind.borrow() {
                        Kind::Array(v) | Kind::Set(v) => todo.extend(v.iter().filter(|v| matches!(v, Value::Obj(_))).map(|v| T::V(v.clone()))),
                        Kind::Map(v) => todo.extend(v.iter().flat_map(|(k, v)| [T::V(k.clone()), T::V(v.clone())])),
                        Kind::Closure(_, e, t) => todo.extend([T::E(e.clone()), T::V(t.clone())]),
                        Kind::Bound(f, t, args) => {
                            todo.extend([T::V(f.clone()), T::V(t.clone())]);
                            todo.extend(args.iter().map(|v| T::V(v.clone())));
                        }
                        Kind::Node(n) | Kind::Part(_, n) => todo.push(T::N(*n)),
                        _ => {}
                    }
                }
                T::V(_) => {}
                T::E(e) => {
                    if e.mark.replace(epoch) == epoch {
                        continue;
                    }
                    todo.extend(e.vars.borrow().iter().filter(|v| matches!(v.1, Value::Obj(_))).map(|v| T::V(v.1.clone())));
                    todo.extend(e.parent.iter().map(|p| T::E(p.clone())));
                }
                T::N(n) => {
                    let node = &mut self.dom.nodes[n as usize];
                    if std::mem::replace(&mut node.mark, epoch) == epoch {
                        continue;
                    }
                    todo.extend(node.kids.iter().chain(node.parent.iter()).map(|&k| T::N(k)));
                    todo.extend(node.listeners.iter().map(|l| T::V(l.func.clone())));
                    todo.extend(node.wrapper.iter().map(|w| T::V(Value::Obj(w.clone()))));
                }
            }
        }
        drop(self.dom.sweep(epoch));
        for w in std::mem::take(&mut self.objs) {
            if let Some(o) = w.upgrade() {
                if o.mark.get() == epoch { self.objs.push(w) } else { o.empty() }
            }
        }
        for w in std::mem::take(&mut self.envs) {
            if let Some(e) = w.upgrade() {
                if e.mark.get() == epoch {
                    self.envs.push(w);
                } else {
                    let vars = std::mem::take(&mut *e.vars.borrow_mut());
                    drop(vars);
                }
            }
        }
    }

    #[cfg(test)]
    pub fn live_objects(&self) -> usize {
        self.objs.iter().filter(|w| w.strong_count() > 0).count()
    }
}

impl Drop for Interp {
    /// Breaks every loop, so closing a page gives all its memory back.
    fn drop(&mut self) {
        for w in std::mem::take(&mut self.envs) {
            if let Some(e) = w.upgrade() {
                let vars = std::mem::take(&mut *e.vars.borrow_mut());
                drop(vars);
            }
        }
        for w in std::mem::take(&mut self.objs) {
            if let Some(o) = w.upgrade() {
                o.empty();
            }
        }
        self.global.empty();
    }
}

/// "12" is an index, "012" and "1.5" are names.
pub fn index_of(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    if b.is_empty() || b.len() > 9 || !b.iter().all(u8::is_ascii_digit) || (b[0] == b'0' && b.len() > 1) {
        return None;
    }
    s.parse().ok()
}

pub fn typed_value(range: Option<(f64, f64)>, n: f64) -> f64 {
    let Some((lo, hi)) = range else { return n };
    if !n.is_finite() {
        return 0.0;
    }
    (n.trunc() - lo).rem_euclid(hi - lo + 1.0) + lo
}
