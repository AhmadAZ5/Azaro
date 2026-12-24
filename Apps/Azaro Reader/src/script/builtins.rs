//! The built in objects: Object, Array, String, Math and the rest. Each is a group of names;
//! a call goes to `builtin` with its group and name, so no function objects sit in memory.

use super::interp::{Ab, Found, Interp, Kind, ObjRef, R, Value, typed_value};
use super::parse::{Atom, a};
use super::regex::Regex;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Group {
    Obj, Func, Str, Num, Bool, Arr, Typed, Regex, Set, Map, Date, Event,
    Math, Json, Console,
    ObjStatic, ArrStatic, StrStatic, NumStatic, DateStatic, TypedStatic, None,
    // the page, in web.rs
    Window, Node, ClassList, Style, Computed, Dataset, Storage, Location, History,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Ctor {
    Object, Function, Array, String, Number, Boolean, RegExp, Set, Map, Date, Event, Element,
    Error(&'static str),
    Typed(&'static str, Option<(f64, f64)>),
}

const TYPED: &[(&str, Option<(f64, f64)>)] = &[
    ("Uint8Array", Some((0.0, 255.0))),
    ("Uint8ClampedArray", Some((0.0, 255.0))),
    ("Int8Array", Some((-128.0, 127.0))),
    ("Uint16Array", Some((0.0, 65535.0))),
    ("Int16Array", Some((-32768.0, 32767.0))),
    ("Uint32Array", Some((0.0, 4294967295.0))),
    ("Int32Array", Some((-2147483648.0, 2147483647.0))),
    ("Float32Array", None),
    ("Float64Array", None),
];

impl Group {
    pub fn of(k: &Kind) -> Group {
        match k {
            Kind::Plain | Kind::Error => Group::Obj,
            Kind::Array(_) => Group::Arr,
            Kind::Typed(..) => Group::Typed,
            Kind::Closure(..) | Kind::Native(..) | Kind::Bound(..) => Group::Func,
            Kind::Space(g) | Kind::Part(g, _) => *g,
            Kind::Ctor(c) => match c {
                Ctor::Object => Group::ObjStatic,
                Ctor::Array => Group::ArrStatic,
                Ctor::String => Group::StrStatic,
                Ctor::Number => Group::NumStatic,
                Ctor::Date => Group::DateStatic,
                Ctor::Typed(..) => Group::TypedStatic,
                _ => Group::None,
            },
            Kind::Regex(..) => Group::Regex,
            Kind::Set(_) => Group::Set,
            Kind::Map(_) => Group::Map,
            Kind::Date(_) => Group::Date,
            Kind::Event(..) => Group::Event,
            Kind::Node(_) => Group::Node,
        }
    }

    pub fn names(self) -> &'static [&'static str] {
        match self {
            Group::Obj => &["hasOwnProperty", "toString", "toLocaleString", "valueOf", "isPrototypeOf"],
            Group::Func => &["call", "apply", "bind", "toString"],
            Group::Str => &[
                "charAt", "charCodeAt", "codePointAt", "at", "concat", "endsWith", "includes", "indexOf", "lastIndexOf", "localeCompare",
                "match", "matchAll", "normalize", "padEnd", "padStart", "repeat", "replace", "replaceAll", "search", "slice", "split", "startsWith",
                "substr", "substring", "toLowerCase", "toLocaleLowerCase", "toUpperCase", "toLocaleUpperCase", "toString", "trim", "trimEnd",
                "trimStart", "valueOf",
            ],
            Group::Num => &["toFixed", "toPrecision", "toString", "toLocaleString", "valueOf"],
            Group::Bool => &["toString", "valueOf"],
            Group::Arr => &[
                "at", "concat", "entries", "every", "fill", "filter", "find", "findIndex", "findLast", "findLastIndex", "flat", "flatMap",
                "forEach", "includes", "indexOf", "join", "keys", "lastIndexOf", "map", "pop", "push", "reduce", "reduceRight", "reverse",
                "shift", "slice", "some", "sort", "splice", "toString", "unshift", "values",
            ],
            Group::Typed => &[
                "at", "every", "fill", "filter", "find", "findIndex", "forEach", "includes", "indexOf", "join", "keys", "entries", "map",
                "reduce", "reverse", "set", "slice", "some", "sort", "subarray", "toString", "values",
            ],
            Group::Regex => &["exec", "test", "toString"],
            Group::Set => &["add", "clear", "delete", "entries", "forEach", "has", "keys", "values"],
            Group::Map => &["clear", "delete", "entries", "forEach", "get", "has", "keys", "set", "values"],
            Group::Date => &["getTime", "valueOf", "toISOString", "toJSON", "toString", "getFullYear", "getMonth", "getDate", "getHours", "getMinutes", "getSeconds", "getMilliseconds", "getDay", "toLocaleDateString", "toLocaleTimeString", "toLocaleString"],
            Group::Event => &["preventDefault", "stopPropagation", "stopImmediatePropagation"],
            Group::Math => &[
                "abs", "acos", "acosh", "asin", "asinh", "atan", "atan2", "atanh", "cbrt", "ceil", "clz32", "cos", "cosh", "exp", "expm1",
                "floor", "fround", "hypot", "imul", "log", "log10", "log1p", "log2", "max", "min", "pow", "random", "round", "sign", "sin",
                "sinh", "sqrt", "tan", "tanh", "trunc",
            ],
            Group::Json => &["parse", "stringify"],
            Group::Console => &["log", "warn", "error", "info", "debug", "table", "group", "groupEnd", "time", "timeEnd", "assert"],
            Group::ObjStatic => &["assign", "create", "defineProperty", "entries", "freeze", "fromEntries", "getOwnPropertyNames", "getPrototypeOf", "is", "isFrozen", "keys", "setPrototypeOf", "values"],
            Group::ArrStatic | Group::TypedStatic => &["from", "isArray", "of"],
            Group::StrStatic => &["fromCharCode", "fromCodePoint", "raw"],
            Group::NumStatic => &["isFinite", "isInteger", "isNaN", "isSafeInteger", "parseFloat", "parseInt"],
            Group::DateStatic => &["now"],
            Group::None => &[],
            g => super::web::names(g),
        }
    }
}

/// Text as UTF-16 pieces, which is how JavaScript counts. Plain ASCII keeps its bytes.
enum Units<'a> { Ascii(&'a str), Wide(Vec<u16>) }

impl Units<'_> {
    fn of(s: &str) -> Units<'_> {
        if s.is_ascii() { Units::Ascii(s) } else { Units::Wide(s.encode_utf16().collect()) }
    }
    fn len(&self) -> usize {
        match self {
            Units::Ascii(s) => s.len(),
            Units::Wide(v) => v.len(),
        }
    }
    fn cut(&self, from: usize, to: usize) -> String {
        match self {
            _ if from >= to => String::new(),
            Units::Ascii(s) => s[from..to].to_string(),
            Units::Wide(v) => String::from_utf16_lossy(&v[from..to]),
        }
    }
    fn at(&self, i: usize) -> Option<u16> {
        match self {
            Units::Ascii(s) => s.as_bytes().get(i).map(|&b| b as u16),
            Units::Wide(v) => v.get(i).copied(),
        }
    }
    /// Byte position in `s` of unit `i`.
    fn byte(&self, s: &str, i: usize) -> usize {
        match self {
            Units::Ascii(_) => i.min(s.len()),
            Units::Wide(_) => {
                let mut n = 0;
                s.char_indices().find(|(_, c)| {
                    let hit = n >= i;
                    n += c.len_utf16();
                    hit
                }).map_or(s.len(), |p| p.0)
            }
        }
    }
}

fn units_before(s: &str, byte: usize) -> usize {
    s[..byte].encode_utf16().count()
}

/// A start or end argument: below zero counts from the end.
fn clamp_index(n: f64, len: usize) -> usize {
    let n = if n.is_nan() { 0.0 } else { n.trunc() };
    if n < 0.0 { (len as f64 + n).max(0.0) as usize } else { (n as usize).min(len) }
}

fn arg(args: &[Value], i: usize) -> Value {
    args.get(i).cloned().unwrap_or(Value::Undef)
}

/// toFixed: exact ties go up, where Rust rounds them to even.
pub fn to_fixed(n: f64, digits: usize) -> String {
    if !n.is_finite() || n.abs() >= 1e21 {
        return super::num_str(n);
    }
    let long = format!("{:.*}", digits + 30, n.abs());
    let cut = long.len() - 30;
    let tail = &long[cut..];
    let mut s: String = if tail.starts_with('5') && tail[1..].bytes().all(|b| b == b'0') {
        let mut d: Vec<u8> = long[..cut].bytes().collect();
        let mut i = d.len();
        loop {
            if i == 0 {
                d.insert(0, b'1');
                break;
            }
            i -= 1;
            match d[i] {
                b'.' => {}
                b'9' => d[i] = b'0',
                _ => {
                    d[i] += 1;
                    break;
                }
            }
        }
        String::from_utf8_lossy(&d).trim_end_matches('.').to_string()
    } else {
        format!("{:.*}", digits, n.abs())
    };
    if n < 0.0 {
        s.insert(0, '-');
    }
    s
}

/// 1234567.5 as 1,234,567.5
fn grouped(s: &str) -> String {
    let (sign, s) = s.strip_prefix('-').map_or(("", s), |r| ("-", r));
    let (int, frac) = s.split_once('.').map_or((s, None), |(a, b)| (a, Some(b)));
    let mut out = String::from(sign);
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 && c.is_ascii_digit() {
            out.push(',');
        }
        out.push(c);
    }
    if let Some(f) = frac {
        out.push('.');
        out.push_str(f);
    }
    out
}

/// Year, month from 1, day, weekday from Sunday, and the seconds left in the day. UTC.
fn civil(ms: f64) -> (i64, i64, i64, i64, i64) {
    let secs = (ms / 1000.0).floor() as i64;
    let (days, rest) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m, doy - (153 * mp + 2) / 5 + 1, (days + 4).rem_euclid(7), rest)
}

fn days_from(y: i64, m: i64, d: i64) -> i64 {
    let (y, m) = (y + (m - 1).div_euclid(12), (m - 1).rem_euclid(12) + 1);
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}

pub fn date_text(ms: f64) -> String {
    if !ms.is_finite() {
        return "Invalid Date".into();
    }
    let (y, m, d, _, s) = civil(ms);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", s / 3600, s / 60 % 60, s % 60, ms.rem_euclid(1000.0) as i64)
}

fn parse_date(s: &str) -> f64 {
    let n: Vec<i64> = s.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).filter_map(|p| p.parse().ok()).collect();
    if n.len() < 3 || n[0] < 1000 || n.iter().any(|&x| x > 9999) {
        return f64::NAN;
    }
    let g = |i: usize| n.get(i).copied().unwrap_or(0);
    ((days_from(n[0], n[1], n[2]) * 86400 + g(3) * 3600 + g(4) * 60 + g(5)) * 1000 + g(6)) as f64
}

pub fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_millis() as f64)
}

impl Interp {
    pub fn setup_globals(&mut self) {
        // the base prototype comes first, everything else hangs on it
        for (name, g) in [
            ("Object", Group::Obj), ("Function", Group::Func), ("Array", Group::Arr), ("String", Group::Str), ("Number", Group::Num),
            ("Boolean", Group::Bool), ("RegExp", Group::Regex), ("Set", Group::Set), ("Map", Group::Map), ("Date", Group::Date),
            ("Event", Group::Event), ("Element", Group::Node), ("Typed", Group::Typed), ("Error", Group::Obj),
        ] {
            let base = if name == "Object" { None } else { self.proto("Object") };
            let o = self.obj(Kind::Space(g), base);
            self.protos.insert(name, o);
        }
        for name in ["TypeError", "RangeError", "SyntaxError", "ReferenceError", "URIError", "QuotaExceededError"] {
            let base = self.proto("Error");
            let o = self.obj(Kind::Space(Group::Obj), base);
            self.protos.insert(name, o);
        }
        let mut ctors = vec![
            ("Object", "Object", Ctor::Object), ("Function", "Function", Ctor::Function), ("Array", "Array", Ctor::Array),
            ("String", "String", Ctor::String), ("Number", "Number", Ctor::Number), ("Boolean", "Boolean", Ctor::Boolean),
            ("RegExp", "RegExp", Ctor::RegExp), ("Set", "Set", Ctor::Set), ("WeakSet", "Set", Ctor::Set), ("Map", "Map", Ctor::Map),
            ("WeakMap", "Map", Ctor::Map), ("Date", "Date", Ctor::Date), ("Event", "Event", Ctor::Event),
            ("CustomEvent", "Event", Ctor::Event), ("MouseEvent", "Event", Ctor::Event), ("KeyboardEvent", "Event", Ctor::Event),
            ("Element", "Element", Ctor::Element), ("HTMLElement", "Element", Ctor::Element), ("Node", "Element", Ctor::Element),
        ];
        ctors.extend(["Error", "TypeError", "RangeError", "SyntaxError", "ReferenceError", "URIError", "QuotaExceededError"].map(|e| (e, e, Ctor::Error(e))));
        ctors.extend(TYPED.iter().map(|&(n, r)| (n, "Typed", Ctor::Typed(n, r))));
        let g = self.global.clone();
        let fp = self.proto("Function");
        for (name, proto, c) in ctors {
            let o = self.obj(Kind::Ctor(c), fp.clone());
            let p = self.proto(proto).map_or(Value::Undef, Value::Obj);
            o.props.borrow_mut().set(a::PROTOTYPE, p.clone());
            o.props.borrow_mut().set(a::NAME, self.str(name));
            if let Value::Obj(p) = p {
                if p.props.borrow().get(a::CONSTRUCTOR).is_none() {
                    p.props.borrow_mut().set(a::CONSTRUCTOR, Value::Obj(o.clone()));
                }
                if let Ctor::Error(_) = c {
                    p.props.borrow_mut().set(a::NAME, self.str(name));
                    p.props.borrow_mut().set(a::MESSAGE, self.str(""));
                }
            }
            if c == Ctor::Number {
                for (n, v) in [("MAX_SAFE_INTEGER", 9007199254740991.0), ("MIN_SAFE_INTEGER", -9007199254740991.0), ("EPSILON", f64::EPSILON), ("MAX_VALUE", f64::MAX), ("MIN_VALUE", 5e-324), ("POSITIVE_INFINITY", f64::INFINITY), ("NEGATIVE_INFINITY", f64::NEG_INFINITY), ("NaN", f64::NAN)] {
                    self.put(&o, n, Value::Num(v));
                }
            }
            self.put(&g, name, Value::Obj(o));
        }
        for (name, grp) in [("Math", Group::Math), ("JSON", Group::Json), ("console", Group::Console)] {
            let p = self.proto("Object");
            let o = self.obj(Kind::Space(grp), p);
            if grp == Group::Math {
                use std::f64::consts::*;
                for (n, v) in [("PI", PI), ("E", E), ("LN2", LN_2), ("LN10", LN_10), ("LOG2E", LOG2_E), ("LOG10E", LOG10_E), ("SQRT2", SQRT_2), ("SQRT1_2", FRAC_1_SQRT_2)] {
                    self.put(&o, n, Value::Num(v));
                }
            }
            self.put(&g, name, Value::Obj(o));
        }
        self.put(&g, "NaN", Value::Num(f64::NAN));
        self.put(&g, "Infinity", Value::Num(f64::INFINITY));
        self.setup_web();
    }

    pub fn put(&mut self, o: &ObjRef, name: &str, v: Value) {
        let k = self.atoms.get(name);
        o.props.borrow_mut().set(k, v);
    }

    pub fn construct_builtin(&mut self, c: Ctor, args: &[Value], new: bool) -> R {
        let first = arg(args, 0);
        Ok(match c {
            Ctor::Object => if matches!(first, Value::Obj(_)) { first } else { Value::Obj(self.plain()) },
            Ctor::Function => return self.type_error("making functions from text is not supported"),
            Ctor::Array => match (&first, args.len()) {
                (Value::Num(n), 1) => {
                    if *n < 0.0 || n.fract() != 0.0 || *n > 4294967295.0 {
                        return self.fail("RangeError", "Invalid array length");
                    }
                    self.check((*n as usize).saturating_mul(24))?;
                    self.array(vec![Value::Undef; *n as usize])
                }
                _ => self.array(args.to_vec()),
            },
            Ctor::String => if args.is_empty() { self.str("") } else { Value::Str(self.to_str(&first)?) },
            Ctor::Number => Value::Num(if args.is_empty() { 0.0 } else { self.to_num(&first)? }),
            Ctor::Boolean => Value::Bool(self.truthy(&first)),
            Ctor::RegExp => {
                let parts = match &first {
                    Value::Obj(o) => match &*o.kind.borrow() {
                        Kind::Regex(_, s, f) => Some((s.clone(), f.clone())),
                        _ => None,
                    },
                    _ => None,
                };
                let (s, f) = match parts {
                    Some(p) => p,
                    None => (self.to_str(&first)?, Rc::new(String::new())),
                };
                let f = if args.len() > 1 { self.to_str(&args[1])? } else { f };
                return self.regex(s, f);
            }
            Ctor::Set => {
                let p = self.proto("Set");
                let o = Value::Obj(self.obj(Kind::Set(vec![]), p));
                if !matches!(first, Value::Undef | Value::Null) {
                    for v in self.items(&first)? {
                        self.collection(Group::Set, "add", &o, &[v])?;
                    }
                }
                o
            }
            Ctor::Map => {
                let p = self.proto("Map");
                let o = Value::Obj(self.obj(Kind::Map(vec![]), p));
                if !matches!(first, Value::Undef | Value::Null) {
                    for v in self.items(&first)? {
                        let kv = self.items(&v)?;
                        self.collection(Group::Map, "set", &o, &[arg(&kv, 0), arg(&kv, 1)])?;
                    }
                }
                o
            }
            Ctor::Date => {
                let t = match (&first, args.len()) {
                    (_, 0) => now_ms(),
                    (Value::Str(s), 1) => parse_date(s),
                    (v, 1) => self.to_num(v)?,
                    _ => {
                        let mut n = [0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
                        for (i, v) in args.iter().take(7).enumerate() {
                            n[i] = self.to_num(v)?;
                        }
                        if n.iter().any(|x| x.abs() > 1e9 || x.is_nan()) {
                            f64::NAN
                        } else {
                            days_from(n[0] as i64, n[1] as i64 + 1, 1) as f64 * 864e5 + (n[2] - 1.0) * 864e5 + n[3] * 36e5 + n[4] * 6e4 + n[5] * 1e3 + n[6]
                        }
                    }
                };
                if !new {
                    return Ok(self.str(date_text(now_ms())));
                }
                let p = self.proto("Date");
                Value::Obj(self.obj(Kind::Date(t), p))
            }
            Ctor::Error(kind) => {
                let m = if matches!(first, Value::Undef) { Rc::new(String::new()) } else { self.to_str(&first)? };
                self.error_value(kind, &m)
            }
            Ctor::Event => {
                let t = self.to_str(&first)?;
                let opts = arg(args, 1);
                let bubbles = if let Value::Obj(_) = opts { self.get(&opts, a::BUBBLES)? } else { Value::Undef };
                let bubbles = self.truthy(&bubbles);
                let e = self.event(&t, bubbles);
                if let (Value::Obj(o), Value::Obj(_)) = (&e, &opts) {
                    self.copy_props(&opts, o)?;
                }
                e
            }
            Ctor::Element => return self.type_error("Illegal constructor"),
            Ctor::Typed(_, range) => {
                let v = match &first {
                    Value::Obj(_) => {
                        let items = self.items(&first)?;
                        let mut out = Vec::with_capacity(items.len());
                        for x in &items {
                            out.push(typed_value(range, self.to_num(x)?));
                        }
                        out
                    }
                    _ => {
                        let n = if args.is_empty() { 0.0 } else { self.to_num(&first)? };
                        if !(0.0..=4294967295.0).contains(&n) {
                            return self.fail("RangeError", "Invalid typed array length");
                        }
                        self.check((n as usize).saturating_mul(8))?;
                        vec![0.0; n as usize]
                    }
                };
                self.typed(range, v)
            }
        })
    }

    fn typed(&mut self, range: Option<(f64, f64)>, v: Vec<f64>) -> Value {
        let p = self.proto("Typed");
        Value::Obj(self.obj(Kind::Typed(range, v), p))
    }

    pub fn builtin(&mut self, g: Group, n: &'static str, this: &Value, args: &[Value]) -> R {
        self.tick()?;
        match g {
            Group::Arr => self.array_fn(n, this, args),
            Group::Typed => self.typed_fn(n, this, args),
            Group::Str => {
                if matches!(this, Value::Undef | Value::Null) {
                    return self.type_error(format!("{n} called on nothing"));
                }
                let s = self.to_str(this)?;
                self.string_fn(n, &s, args)
            }
            Group::Num => self.number_fn(n, this, args),
            Group::Bool => Ok(if n == "valueOf" { this.clone() } else { Value::Str(self.to_str(this)?) }),
            Group::Math => self.math_fn(n, args),
            Group::Obj => Ok(match n {
                "hasOwnProperty" => {
                    let k = self.to_str(&arg(args, 0))?;
                    Value::Bool(self.keys(this)?.iter().any(|x| **x == **k))
                }
                "isPrototypeOf" => Value::Bool(false),
                "valueOf" => this.clone(),
                _ => {
                    let what = match this {
                        Value::Undef | Value::Unset => "Undefined",
                        Value::Null => "Null",
                        Value::Bool(_) => "Boolean",
                        Value::Num(_) => "Number",
                        Value::Str(_) => "String",
                        Value::Obj(o) => match &*o.kind.borrow() {
                            Kind::Array(_) => "Array",
                            Kind::Closure(..) | Kind::Native(..) | Kind::Ctor(_) | Kind::Bound(..) => "Function",
                            Kind::Error => return Ok(Value::Str(self.to_str(this)?)),
                            Kind::Regex(..) => "RegExp",
                            Kind::Date(_) => "Date",
                            Kind::Set(_) => "Set",
                            Kind::Map(_) => "Map",
                            _ => "Object",
                        },
                    };
                    self.str(format!("[object {what}]"))
                }
            }),
            Group::Func => match n {
                "call" => self.call(this, arg(args, 0), args.get(1..).unwrap_or(&[]).to_vec()),
                "apply" => {
                    let list = match arg(args, 1) {
                        Value::Undef | Value::Null => vec![],
                        v => self.items(&v)?,
                    };
                    self.call(this, arg(args, 0), list)
                }
                "bind" => {
                    let p = self.proto("Function");
                    Ok(Value::Obj(self.obj(Kind::Bound(this.clone(), arg(args, 0), args.get(1..).unwrap_or(&[]).to_vec()), p)))
                }
                _ => Ok(Value::Str(self.to_str(this)?)),
            },
            Group::Regex => match n {
                "toString" => Ok(Value::Str(self.to_str(this)?)),
                _ => {
                    let s = self.to_str(&arg(args, 0))?;
                    let m = self.regex_exec(this, &s)?;
                    Ok(if n == "test" { Value::Bool(!matches!(m, Value::Null)) } else { m })
                }
            },
            Group::Set | Group::Map => self.collection(g, n, this, args),
            Group::Event => {
                if let Value::Obj(o) = this {
                    if let Kind::Event(prevented, stopped, at_once) = &mut *o.kind.borrow_mut() {
                        match n {
                            "preventDefault" => *prevented = true,
                            "stopPropagation" => *stopped = true,
                            _ => (*stopped, *at_once) = (true, true),
                        }
                    }
                }
                Ok(Value::Undef)
            }
            Group::Date => self.date_fn(n, this),
            Group::DateStatic => Ok(Value::Num(now_ms())),
            Group::Json if n == "parse" => {
                let s = self.to_str(&arg(args, 0))?;
                self.check(s.len() * 2)?;
                let mut p = Json { s: &s, i: 0 };
                let v = p.value(self, 0)?;
                p.space();
                if p.i < s.len() {
                    return self.fail("SyntaxError", format!("Unexpected text in JSON at position {}", p.i));
                }
                Ok(v)
            }
            Group::Json => {
                let indent = match arg(args, 2) {
                    Value::Num(n) => " ".repeat(n.clamp(0.0, 10.0) as usize),
                    Value::Str(s) => s.chars().take(10).collect(),
                    _ => String::new(),
                };
                let mut out = String::new();
                let some = self.json_out(&arg(args, 0), &arg(args, 1), "", &indent, 0, &mut out)?;
                Ok(if some { self.str(out) } else { Value::Undef })
            }
            Group::Console => Ok(Value::Undef),
            Group::ObjStatic => self.object_static(n, args),
            Group::ArrStatic | Group::TypedStatic => {
                let first = arg(args, 0);
                if n == "isArray" {
                    return Ok(Value::Bool(matches!(&first, Value::Obj(o) if matches!(&*o.kind.borrow(), Kind::Array(_)))));
                }
                let mut v = if n == "of" { args.to_vec() } else { self.array_like(&first)? };
                let f = arg(args, 1);
                if n == "from" && self.callable(&f) {
                    for (i, x) in v.iter_mut().enumerate() {
                        *x = self.call(&f, Value::Undef, vec![x.clone(), Value::Num(i as f64)])?;
                    }
                }
                let arr = self.array(v);
                if g == Group::TypedStatic { self.construct(this, vec![arr]) } else { Ok(arr) }
            }
            Group::StrStatic => {
                let mut units = Vec::new();
                let mut out = String::new();
                for v in args {
                    if n == "fromCharCode" {
                        units.push(self.to_u32(v)? as u16);
                    } else {
                        let c = self.to_num(v)?;
                        match char::from_u32(c as u32).filter(|_| c >= 0.0 && c.fract() == 0.0) {
                            Some(c) => out.push(c),
                            None => return self.fail("RangeError", "Invalid code point"),
                        }
                    }
                }
                Ok(self.str(out + &String::from_utf16_lossy(&units)))
            }
            Group::NumStatic => {
                let v = arg(args, 0);
                let num = if let Value::Num(n) = v { n } else { f64::NAN };
                Ok(match n {
                    "isFinite" => Value::Bool(num.is_finite()),
                    "isInteger" => Value::Bool(num.is_finite() && num.fract() == 0.0),
                    "isSafeInteger" => Value::Bool(num.fract() == 0.0 && num.abs() <= 9007199254740991.0),
                    "isNaN" => Value::Bool(matches!(v, Value::Num(n) if n.is_nan())),
                    n => return self.parse_number(n, args),
                })
            }
            Group::None => Ok(Value::Undef),
            g => self.web_call(g, n, this, args),
        }
    }

    pub fn parse_number(&mut self, n: &str, args: &[Value]) -> R {
        let s = self.to_str(&arg(args, 0))?;
        let s = s.trim_start();
        if n == "parseFloat" {
            let mut end = 0;
            let (mut dot, mut exp, mut digit) = (false, false, false);
            let b = s.as_bytes();
            for (i, &c) in b.iter().enumerate() {
                let sign = i == 0 || matches!(b[i - 1], b'e' | b'E');
                match c {
                    b'0'..=b'9' => {
                        digit = true;
                        end = i + 1;
                    }
                    b'+' | b'-' if sign => {}
                    b'.' if !dot && !exp => dot = true,
                    b'e' | b'E' if !exp && digit => exp = true,
                    _ => break,
                }
            }
            if !digit {
                let t = s.trim_start_matches(['+', '-']);
                return Ok(Value::Num(if t.starts_with("Infinity") { if s.starts_with('-') { f64::NEG_INFINITY } else { f64::INFINITY } } else { f64::NAN }));
            }
            return Ok(Value::Num(s[..end].parse().unwrap_or(f64::NAN)));
        }
        let mut radix = self.to_u32(&arg(args, 1))?;
        let (neg, s) = match s.strip_prefix('-') {
            Some(r) => (true, r),
            None => (false, s.strip_prefix('+').unwrap_or(s)),
        };
        let mut s = s;
        if radix == 0 || radix == 16 {
            if let Some(r) = s.strip_prefix("0x").or(s.strip_prefix("0X")) {
                (s, radix) = (r, 16);
            }
        }
        let radix = if radix == 0 { 10 } else { radix };
        if !(2..=36).contains(&radix) || !s.starts_with(|c: char| c.is_digit(radix)) {
            return Ok(Value::Num(f64::NAN));
        }
        let end = s.find(|c: char| !c.is_digit(radix)).unwrap_or(s.len());
        let v = if radix == 10 {
            s[..end].parse().unwrap_or(f64::NAN)
        } else {
            s[..end].chars().fold(0.0, |n, c| n * radix as f64 + c.to_digit(radix).unwrap_or(0) as f64)
        };
        Ok(Value::Num(if neg { -v } else { v }))
    }

    /// An iterable, or anything with a length such as `{ length: 5 }`.
    fn array_like(&mut self, v: &Value) -> R<Vec<Value>> {
        match v {
            Value::Undef | Value::Null => return self.type_error("Array.from needs a value"),
            Value::Obj(o) if matches!(&*o.kind.borrow(), Kind::Plain | Kind::Part(..)) => {}
            Value::Obj(_) | Value::Str(_) => return self.items(v),
            _ => return Ok(vec![]),
        }
        let n = self.get(v, a::LENGTH)?;
        let n = self.to_num(&n)?.max(0.0) as usize;
        self.check(n.saturating_mul(24))?;
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            self.charge(1)?;
            out.push(self.get_key(v, &Value::Num(i as f64))?);
        }
        Ok(out)
    }

    fn object_static(&mut self, n: &str, args: &[Value]) -> R {
        let o = arg(args, 0);
        if matches!(o, Value::Undef | Value::Null) && !matches!(n, "create" | "is") {
            return self.type_error(format!("Object.{n} needs an object"));
        }
        Ok(match n {
            "keys" | "getOwnPropertyNames" => {
                let k = self.keys(&o)?;
                self.check(k.len() * 64)?;
                let v = k.iter().map(|k| self.str(&**k)).collect();
                self.array(v)
            }
            "values" | "entries" => {
                let mut out = Vec::new();
                for k in self.keys(&o)? {
                    self.charge(1)?;
                    let at = self.atoms.get(&k);
                    let v = self.get(&o, at)?;
                    out.push(if n == "values" { v } else {
                        let k = self.str(&*k);
                        self.array(vec![k, v])
                    });
                }
                self.array(out)
            }
            "assign" => {
                if let Value::Obj(to) = &o {
                    for src in &args[1..] {
                        self.copy_props(src, to)?;
                    }
                }
                o
            }
            "create" => {
                let p = if let Value::Obj(p) = o { Some(p) } else { None };
                Value::Obj(self.obj(Kind::Plain, p))
            }
            "defineProperty" => {
                let k = self.to_key(&arg(args, 1))?;
                let v = self.get(&arg(args, 2), a::VALUE)?;
                self.set(&o, k, v)?;
                o
            }
            "freeze" => {
                if let Value::Obj(o) = &o {
                    o.frozen.set(true);
                }
                o
            }
            "isFrozen" => Value::Bool(!matches!(&o, Value::Obj(o) if !o.frozen.get())),
            "fromEntries" => {
                let out = self.plain();
                for kv in self.items(&o)? {
                    let kv = self.items(&kv)?;
                    let k = self.to_key(&arg(&kv, 0))?;
                    out.props.borrow_mut().set(k, arg(&kv, 1));
                }
                Value::Obj(out)
            }
            "getPrototypeOf" => match &o {
                Value::Obj(o) => o.proto.borrow().clone().map_or(Value::Null, Value::Obj),
                _ => Value::Null,
            },
            "setPrototypeOf" => {
                if let (Value::Obj(o), p) = (&o, arg(args, 1)) {
                    *o.proto.borrow_mut() = if let Value::Obj(p) = p { Some(p) } else { None };
                }
                o
            }
            _ => {
                let b = arg(args, 1);
                Value::Bool(match (&o, &b) {
                    (Value::Num(x), Value::Num(y)) => x.to_bits() == y.to_bits() || (x.is_nan() && y.is_nan()),
                    _ => self.same(&o, &b),
                })
            }
        })
    }

    // ---------- arrays ----------

    fn each(&mut self, f: &Value, this: &Value, x: Value, i: usize, arr: &Value) -> R {
        self.call(f, this.clone(), vec![x, Value::Num(i as f64), arr.clone()])
    }

    fn index_arg(&mut self, args: &[Value], i: usize, len: usize, default: usize) -> R<usize> {
        Ok(match args.get(i) {
            None | Some(Value::Undef) => default,
            Some(v) => clamp_index(self.to_num(v)?, len),
        })
    }

    fn array_fn(&mut self, n: &'static str, this: &Value, args: &[Value]) -> R {
        // the ones that change the array work on it directly
        if let Value::Obj(o) = this {
            if matches!(&*o.kind.borrow(), Kind::Array(_)) {
                if let Some(r) = self.array_change(n, o, this, args)? {
                    return Ok(r);
                }
            }
        }
        let first = arg(args, 0);
        let needs_fn = matches!(n, "every" | "filter" | "find" | "findIndex" | "findLast" | "findLastIndex" | "flatMap" | "forEach" | "map" | "reduce" | "reduceRight" | "some");
        if needs_fn && !self.callable(&first) {
            return self.type_error(format!("{n} needs a function"));
        }
        let v = self.array_like(this)?;
        let t = arg(args, 1);
        Ok(match n {
            "forEach" | "map" | "filter" | "some" | "every" | "find" | "findIndex" | "flatMap" | "findLast" | "findLastIndex" => {
                let mut out = Vec::new();
                let last = n.starts_with("findLast");
                let len = v.len();
                for k in 0..len {
                    let i = if last { len - 1 - k } else { k };
                    let x = &v[i];
                    let r = self.each(&first, &t, x.clone(), i, this)?;
                    match n {
                        "forEach" => {}
                        "map" => out.push(r),
                        "flatMap" => match &r {
                            Value::Obj(o) if matches!(&*o.kind.borrow(), Kind::Array(_)) => out.extend(self.items(&r)?),
                            _ => out.push(r),
                        },
                        "filter" => {
                            if self.truthy(&r) {
                                out.push(x.clone());
                            }
                        }
                        "every" => {
                            if !self.truthy(&r) {
                                return Ok(Value::Bool(false));
                            }
                        }
                        _ => {
                            if self.truthy(&r) {
                                return Ok(match n {
                                    "some" => Value::Bool(true),
                                    "find" | "findLast" => x.clone(),
                                    _ => Value::Num(i as f64),
                                });
                            }
                        }
                    }
                }
                match n {
                    "forEach" | "find" | "findLast" => Value::Undef,
                    "some" => Value::Bool(false),
                    "every" => Value::Bool(true),
                    "findIndex" | "findLastIndex" => Value::Num(-1.0),
                    _ => self.array(out),
                }
            }
            "reduce" | "reduceRight" => {
                let mut list: Vec<(usize, Value)> = v.into_iter().enumerate().collect();
                if n == "reduceRight" {
                    list.reverse();
                }
                let mut it = list.into_iter();
                let mut acc = if args.len() > 1 { t } else {
                    match it.next() {
                        Some(x) => x.1,
                        None => return self.type_error("Reduce of empty array with no initial value"),
                    }
                };
                for (i, x) in it {
                    acc = self.call(&first, Value::Undef, vec![acc, x, Value::Num(i as f64), this.clone()])?;
                }
                acc
            }
            "at" => {
                let i = self.to_num(&first)?.trunc();
                let i = if i < 0.0 { i + v.len() as f64 } else { i };
                if i < 0.0 { Value::Undef } else { v.get(i as usize).cloned().unwrap_or(Value::Undef) }
            }
            "concat" => {
                let mut out = v;
                for x in args {
                    match x {
                        Value::Obj(o) if matches!(&*o.kind.borrow(), Kind::Array(_)) => {
                            let more = self.items(x)?;
                            self.check((out.len() + more.len()) * 16)?;
                            out.extend(more);
                        }
                        x => out.push(x.clone()),
                    }
                }
                self.array(out)
            }
            "flat" => {
                let d = if args.is_empty() { 1.0 } else { self.to_num(&first)? };
                let mut out = Vec::new();
                self.flatten(v, d, &mut out)?;
                self.array(out)
            }
            "includes" => {
                self.charge(v.len() / 4)?;
                Value::Bool(v.iter().any(|x| self.same(x, &first)))
            }
            "indexOf" => {
                self.charge(v.len() / 4)?;
                let from = self.index_arg(args, 1, v.len(), 0)?;
                Value::Num(v[from..].iter().position(|x| self.strict_eq(x, &first)).map_or(-1.0, |i| (i + from) as f64))
            }
            "lastIndexOf" => {
                self.charge(v.len() / 4)?;
                Value::Num(v.iter().rposition(|x| self.strict_eq(x, &first)).map_or(-1.0, |i| i as f64))
            }
            "join" => {
                let sep = if matches!(first, Value::Undef) { Rc::new(",".to_string()) } else { self.to_str(&first)? };
                let list = self.array(v);
                Value::Str(self.join(&list, &sep)?)
            }
            "toString" => Value::Str(self.join(this, ",")?),
            "slice" => {
                let from = self.index_arg(args, 0, v.len(), 0)?;
                let to = self.index_arg(args, 1, v.len(), v.len())?;
                let part = if from < to { v[from..to].to_vec() } else { vec![] };
                self.array(part)
            }
            "keys" => self.array((0..v.len()).map(|i| Value::Num(i as f64)).collect()),
            "values" => self.array(v),
            "entries" => {
                self.check(v.len() * 200)?;
                let e = v.into_iter().enumerate().map(|(i, x)| self.array(vec![Value::Num(i as f64), x])).collect();
                self.array(e)
            }
            _ => return self.type_error(format!("{n} works only on arrays")),
        })
    }

    fn flatten(&mut self, v: Vec<Value>, depth: f64, out: &mut Vec<Value>) -> R<()> {
        self.tick()?;
        for x in v {
            let nested = depth >= 1.0 && matches!(&x, Value::Obj(o) if matches!(&*o.kind.borrow(), Kind::Array(_)));
            if nested {
                let inner = self.items(&x)?;
                self.flatten(inner, depth - 1.0, out)?;
            } else {
                self.charge(1)?;
                out.push(x);
            }
        }
        Ok(())
    }

    fn array_change(&mut self, n: &str, o: &ObjRef, this: &Value, args: &[Value]) -> R<Option<Value>> {
        let len = if let Kind::Array(v) = &*o.kind.borrow() { v.len() } else { 0 };
        if matches!(n, "push" | "pop" | "shift" | "unshift" | "splice" | "reverse" | "sort" | "fill") && o.frozen.get() {
            return self.type_error("Cannot change a frozen array");
        }
        // shifting moves the rest of the list
        if matches!(n, "shift" | "unshift" | "splice" | "reverse" | "fill") {
            self.charge(len / 16)?;
        }
        if matches!(n, "push" | "unshift" | "splice") {
            self.check((args.len() + if args.len() + len > 1024 { len / 2 } else { 0 }) * 24)?;
        }
        let (mut from, mut to) = (0, len);
        if matches!(n, "splice" | "fill") {
            from = self.index_arg(args, if n == "fill" { 1 } else { 0 }, len, 0)?;
            to = if n == "fill" {
                self.index_arg(args, 2, len, len)?
            } else if args.len() < 2 {
                if args.is_empty() { from } else { len }
            } else {
                from + (self.to_num(&args[1])?.max(0.0) as usize).min(len - from)
            };
        }
        if n == "sort" {
            let f = arg(args, 0);
            let v = self.items(this)?;
            let v = self.sorted(v, &f)?;
            if let Kind::Array(a) = &mut *o.kind.borrow_mut() {
                *a = v;
            }
            return Ok(Some(this.clone()));
        }
        // old values leave the borrow before they are dropped
        let mut removed = Vec::new();
        let r = {
            let mut k = o.kind.borrow_mut();
            let Kind::Array(v) = &mut *k else { return Ok(None) };
            match n {
                "push" => {
                    v.extend_from_slice(args);
                    Value::Num(v.len() as f64)
                }
                "pop" => v.pop().unwrap_or(Value::Undef),
                "shift" => if v.is_empty() { Value::Undef } else { v.remove(0) },
                "unshift" => {
                    v.splice(0..0, args.iter().cloned());
                    Value::Num(v.len() as f64)
                }
                "reverse" => {
                    v.reverse();
                    this.clone()
                }
                "fill" => {
                    for i in from..to.max(from) {
                        removed.push(std::mem::replace(&mut v[i], arg(args, 0)));
                    }
                    this.clone()
                }
                "splice" => {
                    removed = v.splice(from..to, args.iter().skip(2).cloned()).collect();
                    Value::Unset
                }
                _ => return Ok(None),
            }
        };
        Ok(Some(if matches!(r, Value::Unset) { self.array(removed) } else { r }))
    }

    /// Merge sort, so equal items keep their order and a strange comparison cannot break it.
    fn sorted(&mut self, v: Vec<Value>, f: &Value) -> R<Vec<Value>> {
        let custom = self.callable(f);
        let mut keys: Vec<(Rc<String>, Value)> = Vec::with_capacity(v.len());
        for x in v {
            let k = if custom { Rc::new(String::new()) } else { self.to_str(&x)? };
            keys.push((k, x));
        }
        let mut width = 1;
        while width < keys.len() {
            let mut out = Vec::with_capacity(keys.len());
            let mut rest = keys.into_iter().peekable();
            while rest.peek().is_some() {
                let mut l = rest.by_ref().take(width).collect::<Vec<_>>().into_iter().peekable();
                let mut r = rest.by_ref().take(width).collect::<Vec<_>>().into_iter().peekable();
                while let (Some(x), Some(y)) = (l.peek(), r.peek()) {
                    self.charge(1)?;
                    let undef = (matches!(x.1, Value::Undef), matches!(y.1, Value::Undef));
                    let right = match undef {
                        (true, u) => !u,
                        (_, true) => false,
                        _ if custom => {
                            let c = self.call(f, Value::Undef, vec![x.1.clone(), y.1.clone()])?;
                            self.to_num(&c)? > 0.0
                        }
                        _ => x.0 > y.0,
                    };
                    out.extend(if right { r.next() } else { l.next() });
                }
                out.extend(l);
                out.extend(r);
            }
            keys = out;
            width *= 2;
        }
        Ok(keys.into_iter().map(|k| k.1).collect())
    }

    fn typed_fn(&mut self, n: &'static str, this: &Value, args: &[Value]) -> R {
        let Value::Obj(o) = this else { return self.type_error("not a typed array") };
        let (range, len) = match &*o.kind.borrow() {
            Kind::Typed(r, v) => (*r, v.len()),
            _ => return Err(Ab::Throw(Value::Str(Rc::new("not a typed array".into())))),
        };
        match n {
            "fill" => {
                let x = typed_value(range, self.to_num(&arg(args, 0))?);
                let from = self.index_arg(args, 1, len, 0)?;
                let to = self.index_arg(args, 2, len, len)?;
                self.charge(len / 64)?;
                if let Kind::Typed(_, v) = &mut *o.kind.borrow_mut() {
                    v.get_mut(from..to).into_iter().flatten().for_each(|y| *y = x);
                }
                Ok(this.clone())
            }
            "set" => {
                let src = self.items(&arg(args, 0))?;
                let at = self.to_u32(&arg(args, 1))? as usize;
                if at + src.len() > len {
                    return self.fail("RangeError", "offset is out of bounds");
                }
                for (i, x) in src.iter().enumerate() {
                    self.set_key(this, &Value::Num((at + i) as f64), x.clone())?;
                }
                Ok(Value::Undef)
            }
            _ => {
                let list = self.items(this)?;
                let arr = self.array(list);
                let name = if n == "subarray" { "slice" } else { n };
                let f = arg(args, 0);
                if n == "sort" && !self.callable(&f) {
                    if let Kind::Typed(_, v) = &mut *o.kind.borrow_mut() {
                        v.sort_by(f64::total_cmp);
                    }
                    return Ok(this.clone());
                }
                let r = self.array_fn(name, &arr, args)?;
                if matches!(n, "map" | "filter" | "slice" | "subarray" | "reverse" | "sort") {
                    let items = self.items(&r)?;
                    let mut v = Vec::with_capacity(items.len());
                    for x in &items {
                        v.push(typed_value(range, self.to_num(x)?));
                    }
                    if matches!(n, "reverse" | "sort") {
                        *o.kind.borrow_mut() = Kind::Typed(range, v);
                        return Ok(this.clone());
                    }
                    return Ok(self.typed(range, v));
                }
                Ok(r)
            }
        }
    }

    fn collection(&mut self, g: Group, n: &'static str, this: &Value, args: &[Value]) -> R {
        let Value::Obj(o) = this else { return self.type_error(format!("{n} needs a Set or Map")) };
        let k = arg(args, 0);
        let pos = match &*o.kind.borrow() {
            Kind::Set(v) => (v.iter().position(|x| self.same(x, &k)), v.len()),
            Kind::Map(v) => (v.iter().position(|x| self.same(&x.0, &k)), v.len()),
            _ => (None, usize::MAX),
        };
        let (pos, len) = pos;
        if len == usize::MAX {
            return self.type_error(format!("{n} needs a Set or Map"));
        }
        self.charge(len / 8)?;
        match n {
            "has" => return Ok(Value::Bool(pos.is_some())),
            "forEach" => {
                for x in self.items(this)? {
                    let (v, key) = if g == Group::Map {
                        let kv = self.items(&x)?;
                        (arg(&kv, 1), arg(&kv, 0))
                    } else {
                        (x.clone(), x)
                    };
                    self.call(&k, arg(args, 1), vec![v, key, this.clone()])?;
                }
                return Ok(Value::Undef);
            }
            "entries" if g == Group::Set => {
                let e = self.items(this)?.into_iter().map(|x| self.array(vec![x.clone(), x])).collect();
                return Ok(self.array(e));
            }
            "entries" => {
                let e = self.items(this)?;
                return Ok(self.array(e));
            }
            "add" | "set" => self.check(if len > 512 { len * 32 } else { 64 })?,
            _ => {}
        }
        let mut old = Value::Undef;
        let mut gone = (Vec::new(), Vec::new());
        let r = {
            let mut kind = o.kind.borrow_mut();
            match (&mut *kind, n) {
                (Kind::Set(v), "add") => {
                    if pos.is_none() {
                        v.push(k);
                    }
                    this.clone()
                }
                (Kind::Map(v), "set") => {
                    match pos {
                        Some(i) => old = std::mem::replace(&mut v[i].1, arg(args, 1)),
                        None => v.push((k, arg(args, 1))),
                    }
                    this.clone()
                }
                (Kind::Map(v), "get") => pos.map_or(Value::Undef, |i| v[i].1.clone()),
                (Kind::Set(v), "delete") => {
                    if let Some(i) = pos {
                        old = v.remove(i);
                    }
                    Value::Bool(pos.is_some())
                }
                (Kind::Map(v), "delete") => {
                    if let Some(i) = pos {
                        old = v.remove(i).1;
                    }
                    Value::Bool(pos.is_some())
                }
                (Kind::Set(v), "clear") => {
                    gone.0 = std::mem::take(v);
                    Value::Undef
                }
                (Kind::Map(v), "clear") => {
                    gone.1 = std::mem::take(v);
                    Value::Undef
                }
                (Kind::Set(v), _) => {
                    let v = v.clone();
                    drop(kind);
                    return Ok(self.array(v));
                }
                (Kind::Map(v), _) => {
                    let v = v.iter().map(|x| if n == "keys" { x.0.clone() } else { x.1.clone() }).collect();
                    drop(kind);
                    return Ok(self.array(v));
                }
                _ => Value::Undef,
            }
        };
        drop((old, gone));
        Ok(r)
    }

    // ---------- text ----------

    fn regex_of(&self, v: &Value) -> Option<Rc<Regex>> {
        match v {
            Value::Obj(o) => match &*o.kind.borrow() {
                Kind::Regex(r, ..) => Some(r.clone()),
                _ => None,
            },
            _ => None,
        }
    }

    fn run_regex(&mut self, r: &Regex, text: &[char], from: usize) -> R<Option<Vec<usize>>> {
        self.charge(text.len() / 16 + 4)?;
        match r.exec(text, from) {
            Ok(m) => Ok(m),
            Err(()) => Err(Ab::Stop("a search pattern took too long".into())),
        }
    }

    /// The array `exec` and `match` give for one hit.
    fn match_value(&mut self, r: &Regex, text: &[char], m: &[usize]) -> Value {
        let mut v = Vec::new();
        for g in m.chunks(2) {
            v.push(if g[0] == usize::MAX || g[1] == usize::MAX { Value::Undef } else { self.str(text[g[0]..g[1]].iter().collect::<String>()) });
        }
        let names: Vec<_> = r.names.iter().map(|(n, i)| (n.clone(), v.get(*i).cloned().unwrap_or(Value::Undef))).collect();
        let arr = self.array(v);
        if let Value::Obj(o) = &arr {
            let at = text[..m[0]].iter().map(|c| c.len_utf16()).sum::<usize>();
            o.props.borrow_mut().set(a::INDEX, Value::Num(at as f64));
            o.props.borrow_mut().set(a::INPUT, self.str(text.iter().collect::<String>()));
            if !names.is_empty() {
                let g = self.plain();
                for (n, v) in names {
                    self.put(&g, &n, v);
                }
                self.put(o, "groups", Value::Obj(g));
            }
        }
        arr
    }

    fn regex_exec(&mut self, re: &Value, s: &str) -> R {
        let Some(r) = self.regex_of(re) else { return self.type_error("not a regular expression") };
        self.check(s.len() * 4)?;
        let text: Vec<char> = s.chars().collect();
        let keeps = r.global || r.sticky;
        let last = if keeps { self.get(re, a::LAST_INDEX)? } else { Value::Num(0.0) };
        let mut units = self.to_num(&last)?.max(0.0) as usize;
        let mut from = 0;
        while from < text.len() && units > 0 {
            units = units.saturating_sub(text[from].len_utf16());
            from += 1;
        }
        let m = if units > 0 { None } else { self.run_regex(&r, &text, from)? };
        if keeps {
            let at = m.as_ref().map_or(0, |m| text[..m[1]].iter().map(|c| c.len_utf16()).sum::<usize>());
            self.set(re, a::LAST_INDEX, Value::Num(at as f64))?;
        }
        Ok(match m {
            Some(m) => self.match_value(&r, &text, &m),
            None => Value::Null,
        })
    }

    /// Every hit of `r`, or only the first when it has no g flag.
    fn all_hits(&mut self, r: &Regex, text: &[char], all: bool) -> R<Vec<Vec<usize>>> {
        let mut out = Vec::new();
        let mut from = 0;
        while from <= text.len() {
            let Some(m) = self.run_regex(r, text, from)? else { break };
            from = if m[1] == m[0] { m[1] + 1 } else { m[1] };
            self.check(m.len() * 8)?;
            out.push(m);
            if !all {
                break;
            }
        }
        Ok(out)
    }

    fn replace(&mut self, s: &str, args: &[Value], all: bool) -> R {
        let (pat, with) = (arg(args, 0), arg(args, 1));
        self.check(s.len() * 4)?;
        let text: Vec<char> = s.chars().collect();
        let re = self.regex_of(&pat);
        let hits = match &re {
            Some(r) => self.all_hits(r, &text, r.global)?,
            None => {
                let p: Vec<char> = self.to_str(&pat)?.chars().collect();
                let mut out = Vec::new();
                let mut i = 0;
                self.charge(text.len() / 4)?;
                while i + p.len() <= text.len() {
                    if text[i..].starts_with(&p) {
                        out.push(vec![i, i + p.len()]);
                        if !all {
                            break;
                        }
                        i += p.len().max(1);
                    } else {
                        i += 1;
                    }
                }
                out
            }
        };
        let call = self.callable(&with);
        let with_text = if call { Rc::new(String::new()) } else { self.to_str(&with)? };
        let mut out = String::with_capacity(s.len());
        let mut done = 0;
        for m in hits {
            out.extend(&text[done..m[0]]);
            done = m[1];
            let group = |i: usize| -> Option<String> {
                let (a, b) = (*m.get(i * 2)?, *m.get(i * 2 + 1)?);
                Some(if a == usize::MAX || b == usize::MAX { String::new() } else { text[a..b].iter().collect() })
            };
            if call {
                let mut args: Vec<Value> = (0..m.len() / 2)
                    .map(|i| if m[i * 2] == usize::MAX || m[i * 2 + 1] == usize::MAX { Value::Undef } else { self.str(group(i).unwrap_or_default()) })
                    .collect();
                args.push(Value::Num(text[..m[0]].iter().map(|c| c.len_utf16()).sum::<usize>() as f64));
                args.push(self.str(s));
                let r = self.call(&with, Value::Undef, args)?;
                out.push_str(&*self.to_str(&r)?);
            } else {
                let mut t = with_text.chars().peekable();
                while let Some(c) = t.next() {
                    if c != '$' {
                        out.push(c);
                        continue;
                    }
                    match t.peek().copied() {
                        Some('$') => {
                            t.next();
                            out.push('$');
                        }
                        Some('&') => {
                            t.next();
                            out.push_str(&group(0).unwrap_or_default());
                        }
                        Some(d @ '1'..='9') if (d as usize - '0' as usize) * 2 < m.len() => {
                            t.next();
                            out.push_str(&group(d as usize - '0' as usize).unwrap_or_default());
                        }
                        Some('<') if re.as_ref().is_some_and(|r| !r.names.is_empty()) => {
                            t.next();
                            let name: String = t.by_ref().take_while(|&c| c != '>').collect();
                            if let Some((_, i)) = re.as_ref().and_then(|r| r.names.iter().find(|n| *n.0 == *name)) {
                                out.push_str(&group(*i).unwrap_or_default());
                            }
                        }
                        _ => out.push('$'),
                    }
                }
            }
            self.check_string(out.len())?;
        }
        out.extend(&text[done..]);
        self.check_string(out.len())?;
        Ok(self.str(out))
    }

    fn string_fn(&mut self, n: &'static str, s: &Rc<String>, args: &[Value]) -> R {
        self.charge(s.len() / 64)?;
        if s.len() > 4096 {
            self.check(s.len() * 4)?;
        }
        let first = arg(args, 0);
        let u = Units::of(s);
        let len = u.len();
        Ok(match n {
            "toString" | "valueOf" | "normalize" => Value::Str(s.clone()),
            "charAt" | "at" | "charCodeAt" | "codePointAt" => {
                let i = self.to_num(&first)?;
                let i = if i.is_nan() { 0.0 } else { i.trunc() };
                let i = if n == "at" && i < 0.0 { i + len as f64 } else { i };
                let c = if i < 0.0 { None } else { u.at(i as usize) };
                match (n, c) {
                    ("charCodeAt", c) => Value::Num(c.map_or(f64::NAN, |c| c as f64)),
                    ("codePointAt", Some(c)) => {
                        let pair = [c, u.at(i as usize + 1).unwrap_or(0)];
                        Value::Num(char::decode_utf16(pair).next().and_then(Result::ok).map_or(c as f64, |c| c as u32 as f64))
                    }
                    ("charAt", None) => self.str(""),
                    (_, None) => Value::Undef,
                    _ => self.str(u.cut(i as usize, i as usize + 1)),
                }
            }
            "slice" => {
                let from = self.index_arg(args, 0, len, 0)?;
                let to = self.index_arg(args, 1, len, len)?;
                self.str(u.cut(from, to))
            }
            "substring" | "substr" => {
                let clamp = |n: f64| if n.is_nan() { 0 } else { n.clamp(0.0, len as f64) as usize };
                if n == "substr" {
                    let from = self.index_arg(args, 0, len, 0)?;
                    let k = if args.len() > 1 { clamp(self.to_num(&args[1])?) } else { len };
                    return Ok(self.str(u.cut(from, (from + k).min(len))));
                }
                let x = clamp(self.to_num(&first)?);
                let y = if matches!(arg(args, 1), Value::Undef) { len } else { clamp(self.to_num(&args[1])?) };
                self.str(u.cut(x.min(y), x.max(y)))
            }
            "indexOf" | "includes" | "startsWith" => {
                let t = self.to_str(&first)?;
                let from = self.index_arg(args, 1, len, 0)?;
                let b = u.byte(s, from);
                match n {
                    "startsWith" => Value::Bool(s[b..].starts_with(&**t)),
                    _ => {
                        let p = s[b..].find(&**t);
                        if n == "includes" { Value::Bool(p.is_some()) } else { Value::Num(p.map_or(-1.0, |p| units_before(s, b + p) as f64)) }
                    }
                }
            }
            "endsWith" => {
                let t = self.to_str(&first)?;
                let to = self.index_arg(args, 1, len, len)?;
                Value::Bool(s[..u.byte(s, to)].ends_with(&**t))
            }
            "lastIndexOf" => {
                let t = self.to_str(&first)?;
                Value::Num(s.rfind(&**t).map_or(-1.0, |p| units_before(s, p) as f64))
            }
            "localeCompare" => {
                let t = self.to_str(&first)?;
                let key = |s: &str| (s.to_lowercase(), std::cmp::Reverse(s.to_string()));
                Value::Num(key(s).cmp(&key(&t)) as i32 as f64)
            }
            "toLowerCase" | "toLocaleLowerCase" => self.str(s.to_lowercase()),
            "toUpperCase" | "toLocaleUpperCase" => self.str(s.to_uppercase()),
            "trim" => self.str(s.trim()),
            "trimStart" => self.str(s.trim_start()),
            "trimEnd" => self.str(s.trim_end()),
            "concat" => {
                let mut out = s.to_string();
                for x in args {
                    out.push_str(&*self.to_str(x)?);
                    self.check_string(out.len())?;
                }
                self.str(out)
            }
            "repeat" => {
                let k = self.to_num(&first)?;
                if k < 0.0 || k.is_infinite() {
                    return self.fail("RangeError", "Invalid count value");
                }
                let k = if k.is_nan() { 0 } else { k as usize };
                self.check_string(s.len().saturating_mul(k))?;
                self.str(s.repeat(if s.is_empty() { 0 } else { k }))
            }
            "padStart" | "padEnd" => {
                let want = self.to_num(&first)?;
                let want = if want.is_nan() { 0 } else { want.max(0.0) as usize };
                let pad = if matches!(arg(args, 1), Value::Undef) { Rc::new(" ".to_string()) } else { self.to_str(&args[1])? };
                if want <= len || pad.is_empty() {
                    return Ok(Value::Str(s.clone()));
                }
                self.check_string(want.saturating_mul(4))?;
                let pu: Vec<u16> = pad.encode_utf16().cycle().take(want - len).collect();
                let fill = String::from_utf16_lossy(&pu);
                self.str(if n == "padStart" { fill + s } else { s.to_string() + &fill })
            }
            "replace" | "replaceAll" => return self.replace(s, args, n == "replaceAll"),
            "split" => {
                let limit = if matches!(arg(args, 1), Value::Undef) { usize::MAX } else { self.to_u32(&args[1])? as usize };
                let mut out: Vec<Value> = Vec::new();
                if matches!(first, Value::Undef) {
                    out.push(Value::Str(s.clone()));
                } else if let Some(r) = self.regex_of(&first) {
                    let text: Vec<char> = s.chars().collect();
                    let mut done = 0;
                    for m in self.all_hits(&r, &text, true)? {
                        if m[1] == m[0] && (m[0] == done || m[0] >= text.len()) {
                            continue;
                        }
                        out.push(self.str(text[done..m[0]].iter().collect::<String>()));
                        for g in m[2..].chunks(2) {
                            out.push(if g[0] == usize::MAX { Value::Undef } else { self.str(text[g[0]..g[1]].iter().collect::<String>()) });
                        }
                        done = m[1];
                    }
                    out.push(self.str(text[done..].iter().collect::<String>()));
                } else {
                    let sep = self.to_str(&first)?;
                    if sep.is_empty() {
                        self.check(len * 64)?;
                        out.extend((0..len).map(|i| Value::Str(Rc::new(u.cut(i, i + 1)))));
                    } else {
                        self.check(s.matches(&**sep).count() * 64)?;
                        out.extend(s.split(&**sep).map(|p| Value::Str(Rc::new(p.to_string()))));
                    }
                }
                out.truncate(limit);
                self.array(out)
            }
            _ => {
                // match, matchAll, search
                let re = match self.regex_of(&first) {
                    Some(_) => first,
                    None => {
                        let src = if matches!(first, Value::Undef) { Rc::new(String::new()) } else { self.to_str(&first)? };
                        self.regex(src, Rc::new(String::new()))?
                    }
                };
                let Some(r) = self.regex_of(&re) else { return Ok(Value::Null) };
                let text: Vec<char> = s.chars().collect();
                let hits = self.all_hits(&r, &text, n == "matchAll" || (n == "match" && r.global))?;
                match n {
                    "search" => Value::Num(hits.first().map_or(-1.0, |m| text[..m[0]].iter().map(|c| c.len_utf16()).sum::<usize>() as f64)),
                    "matchAll" => {
                        let v = hits.iter().map(|m| self.match_value(&r, &text, m)).collect();
                        self.array(v)
                    }
                    _ if hits.is_empty() => Value::Null,
                    _ if r.global => {
                        let v = hits.iter().map(|m| self.str(text[m[0]..m[1]].iter().collect::<String>())).collect();
                        self.array(v)
                    }
                    _ => self.match_value(&r, &text, &hits[0]),
                }
            }
        })
    }

    // ---------- numbers and dates ----------

    fn number_fn(&mut self, n: &str, this: &Value, args: &[Value]) -> R {
        let Value::Num(x) = *this else { return self.type_error("not a number") };
        let d = self.to_num(&arg(args, 0)).unwrap_or(f64::NAN);
        let digits = if d.is_nan() { 0.0 } else { d.trunc() };
        Ok(match n {
            "valueOf" => Value::Num(x),
            "toFixed" => {
                if !(0.0..=100.0).contains(&digits) {
                    return self.fail("RangeError", "toFixed() digits argument must be between 0 and 100");
                }
                self.str(to_fixed(x, digits as usize))
            }
            "toPrecision" => {
                if d.is_nan() || !x.is_finite() {
                    return Ok(self.str(super::num_str(x)));
                }
                if !(1.0..=100.0).contains(&digits) {
                    return self.fail("RangeError", "toPrecision() argument must be between 1 and 100");
                }
                let p = digits as usize;
                let s = format!("{:.*e}", p - 1, x);
                let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
                let e: i32 = e.parse().unwrap_or(0);
                self.str(if e < -6 || e >= p as i32 { format!("{m}e{}{}", if e < 0 { '-' } else { '+' }, e.abs()) } else { to_fixed(x, (p as i32 - 1 - e) as usize) })
            }
            "toLocaleString" => {
                let o = arg(args, 1);
                let (mut lo, mut hi) = (0.0, 3.0f64);
                if let Value::Obj(_) = o {
                    let v = self.get_named(&o, "minimumFractionDigits")?;
                    if !matches!(v, Value::Undef) {
                        lo = self.to_num(&v)?.clamp(0.0, 20.0);
                        hi = hi.max(lo);
                    }
                    let v = self.get_named(&o, "maximumFractionDigits")?;
                    if !matches!(v, Value::Undef) {
                        hi = self.to_num(&v)?.clamp(lo, 20.0);
                    }
                }
                let mut s = to_fixed(x, hi as usize);
                if let Some(p) = s.find('.') {
                    let keep = (p + 1 + lo as usize).max(s.trim_end_matches('0').len());
                    s.truncate(keep);
                    if s.ends_with('.') {
                        s.pop();
                    }
                }
                self.str(if x.is_finite() { grouped(&s) } else { s })
            }
            _ => {
                let radix = if d.is_nan() { 10.0 } else { digits };
                if !(2.0..=36.0).contains(&radix) {
                    return self.fail("RangeError", "toString() radix must be between 2 and 36");
                }
                if radix == 10.0 || !x.is_finite() {
                    return Ok(self.str(super::num_str(x)));
                }
                let dig = |d: f64| char::from_digit(d as u32, 36).unwrap_or('0');
                let (mut i, mut f) = (x.abs().trunc(), x.abs().fract());
                let mut out = Vec::new();
                while i >= 1.0 {
                    out.push(dig(i % radix));
                    i = (i / radix).trunc();
                }
                if out.is_empty() {
                    out.push('0');
                }
                if x < 0.0 {
                    out.push('-');
                }
                out.reverse();
                if f > 0.0 {
                    out.push('.');
                    for _ in 0..52 {
                        f *= radix;
                        out.push(dig(f.trunc()));
                        f = f.fract();
                        if f == 0.0 {
                            break;
                        }
                    }
                }
                self.str(out.into_iter().collect::<String>())
            }
        })
    }

    fn math_fn(&mut self, n: &str, args: &[Value]) -> R {
        let x = if args.is_empty() { f64::NAN } else { self.to_num(&args[0])? };
        Ok(Value::Num(match n {
            "abs" => x.abs(),
            "floor" => x.floor(),
            "ceil" => x.ceil(),
            "round" => if x.abs() < 4503599627370496.0 { (x + 0.5).floor() } else { x },
            "trunc" => x.trunc(),
            "sign" => if x == 0.0 || x.is_nan() { x } else { x.signum() },
            "sqrt" => x.sqrt(),
            "cbrt" => x.cbrt(),
            "sin" => x.sin(),
            "cos" => x.cos(),
            "tan" => x.tan(),
            "asin" => x.asin(),
            "acos" => x.acos(),
            "atan" => x.atan(),
            "sinh" => x.sinh(),
            "cosh" => x.cosh(),
            "tanh" => x.tanh(),
            "asinh" => x.asinh(),
            "acosh" => x.acosh(),
            "atanh" => x.atanh(),
            "exp" => x.exp(),
            "expm1" => x.exp_m1(),
            "log" => x.ln(),
            "log2" => x.log2(),
            "log10" => x.log10(),
            "log1p" => x.ln_1p(),
            "fround" => x as f32 as f64,
            "clz32" => self.to_u32(&arg(args, 0))?.leading_zeros() as f64,
            "imul" => self.to_i32(&arg(args, 0))?.wrapping_mul(self.to_i32(&arg(args, 1))?) as f64,
            "atan2" => x.atan2(self.to_num(&arg(args, 1))?),
            "pow" => super::pow(x, self.to_num(&arg(args, 1))?),
            "random" => {
                // xorshift: good enough for pages, not for secrets
                self.seed ^= self.seed << 13;
                self.seed ^= self.seed >> 7;
                self.seed ^= self.seed << 17;
                (self.seed >> 11) as f64 / (1u64 << 53) as f64
            }
            _ => {
                self.charge(args.len())?;
                let mut acc = match n {
                    "max" => f64::NEG_INFINITY,
                    "min" => f64::INFINITY,
                    _ => 0.0,
                };
                for v in args {
                    let v = self.to_num(v)?;
                    acc = match n {
                        _ if v.is_nan() || acc.is_nan() => f64::NAN,
                        "max" => acc.max(v),
                        "min" => acc.min(v),
                        _ => acc.hypot(v),
                    };
                }
                acc
            }
        }))
    }

    fn date_fn(&mut self, n: &str, this: &Value) -> R {
        let t = match this {
            Value::Obj(o) => match &*o.kind.borrow() {
                Kind::Date(t) => Some(*t),
                _ => None,
            },
            _ => None,
        };
        let Some(t) = t else { return self.type_error("not a date") };
        let (y, m, d, w, s) = if t.is_finite() { civil(t) } else { (0, 0, 0, 0, 0) };
        let num = |v: i64| Value::Num(if t.is_finite() { v as f64 } else { f64::NAN });
        Ok(match n {
            "getTime" | "valueOf" => Value::Num(t),
            "getFullYear" => num(y),
            "getMonth" => num(m - 1),
            "getDate" => num(d),
            "getDay" => num(w),
            "getHours" => num(s / 3600),
            "getMinutes" => num(s / 60 % 60),
            "getSeconds" => num(s % 60),
            "getMilliseconds" => num(t.rem_euclid(1000.0) as i64),
            "toLocaleDateString" => self.str(date_text(t).split('T').next().unwrap_or("")),
            "toLocaleTimeString" => self.str(date_text(t).split('T').nth(1).map_or(String::new(), |s| s.chars().take(8).collect())),
            "toLocaleString" => self.str(date_text(t).replace('T', " ").chars().take(19).collect::<String>()),
            _ => self.str(date_text(t)),
        })
    }

    // ---------- JSON ----------

    /// False when the value has no JSON form, such as a function.
    fn json_out(&mut self, v: &Value, rep: &Value, key: &str, indent: &str, depth: usize, out: &mut String) -> R<bool> {
        self.tick()?;
        if depth > 200 {
            return self.type_error("Converting circular structure to JSON");
        }
        let mut v = v.clone();
        if let Value::Obj(_) = v {
            match self.lookup(&v, a::TO_JSON)? {
                Found::Val(f) if self.callable(&f) => v = self.call(&f, v, vec![])?,
                Found::Builtin(g, n) => v = self.builtin(g, n, &v, &[])?,
                _ => {}
            }
        }
        if self.callable(rep) {
            let k = self.str(key);
            v = self.call(rep, Value::Undef, vec![k, v])?;
        }
        match &v {
            Value::Null => out.push_str("null"),
            Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Value::Num(n) => out.push_str(&if n.is_finite() { super::num_str(*n) } else { "null".into() }),
            Value::Str(s) => json_str(s, out),
            Value::Undef | Value::Unset => return Ok(false),
            Value::Obj(_) if self.callable(&v) => return Ok(false),
            Value::Obj(o) => {
                let list = match &*o.kind.borrow() {
                    Kind::Array(v) => Some(v.clone()),
                    _ => None,
                };
                let nl = |out: &mut String, d: usize| {
                    if !indent.is_empty() {
                        out.push('\n');
                        (0..d).for_each(|_| out.push_str(indent));
                    }
                };
                let arr = list.is_some();
                out.push(if arr { '[' } else { '{' });
                let mut some = false;
                if let Some(list) = list {
                    for (i, x) in list.iter().enumerate() {
                        if i > 0 {
                            out.push(',');
                        }
                        some = true;
                        nl(out, depth + 1);
                        if !self.json_out(x, rep, &i.to_string(), indent, depth + 1, out)? {
                            out.push_str("null");
                        }
                        self.check_string(out.len())?;
                    }
                } else {
                    let only: Option<Vec<Value>> = if matches!(rep, Value::Obj(_)) && !self.callable(rep) { Some(self.items(rep)?) } else { None };
                    for k in self.keys(&v)? {
                        if let Some(o) = &only {
                            if !o.iter().any(|x| matches!(x, Value::Str(s) if **s == *k)) {
                                continue;
                            }
                        }
                        let at = self.atoms.get(&k);
                        let x = self.get(&v, at)?;
                        let mark = out.len();
                        if some {
                            out.push(',');
                        }
                        nl(out, depth + 1);
                        json_str(&k, out);
                        out.push_str(if indent.is_empty() { ":" } else { ": " });
                        if self.json_out(&x, rep, &k, indent, depth + 1, out)? {
                            some = true;
                        } else {
                            out.truncate(mark);
                        }
                        self.check_string(out.len())?;
                    }
                }
                if some {
                    nl(out, depth);
                }
                out.push(if arr { ']' } else { '}' });
            }
        }
        Ok(true)
    }
}

fn json_str(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 32 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

struct Json<'a> { s: &'a str, i: usize }

impl Json<'_> {
    fn space(&mut self) {
        while self.s.as_bytes().get(self.i).is_some_and(|b| b" \t\r\n".contains(b)) {
            self.i += 1;
        }
    }
    fn bad<T>(&self, it: &mut Interp) -> R<T> {
        it.fail("SyntaxError", if self.i >= self.s.len() { "Unexpected end of JSON input".into() } else { format!("Unexpected text in JSON at position {}", self.i) })
    }
    fn eat(&mut self, c: u8) -> bool {
        self.space();
        let hit = self.s.as_bytes().get(self.i) == Some(&c);
        self.i += hit as usize;
        hit
    }

    fn string(&mut self, it: &mut Interp) -> R<String> {
        let mut out = String::new();
        loop {
            let rest = &self.s[self.i..];
            let Some(p) = rest.find(['"', '\\', '\n']) else { return self.bad(it) };
            out.push_str(&rest[..p]);
            self.i += p + 1;
            match rest.as_bytes()[p] {
                b'"' => return Ok(out),
                b'\\' => {
                    let Some(&c) = self.s.as_bytes().get(self.i) else { return self.bad(it) };
                    self.i += 1;
                    match c {
                        b'n' => out.push('\n'),
                        b't' => out.push('\t'),
                        b'r' => out.push('\r'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'"' | b'\\' | b'/' => out.push(c as char),
                        b'u' => {
                            let mut units = Vec::new();
                            loop {
                                let Some(u) = self.s.get(self.i..self.i + 4).and_then(|h| u16::from_str_radix(h, 16).ok()) else { return self.bad(it) };
                                self.i += 4;
                                units.push(u);
                                if (0xd800..0xdc00).contains(&u) && self.s[self.i..].starts_with("\\u") && units.len() < 2 {
                                    self.i += 2;
                                } else {
                                    break;
                                }
                            }
                            out.push_str(&String::from_utf16_lossy(&units));
                        }
                        _ => return self.bad(it),
                    }
                }
                _ => return self.bad(it),
            }
        }
    }

    fn value(&mut self, it: &mut Interp, depth: usize) -> R {
        it.tick()?;
        if depth > 200 {
            return it.fail("SyntaxError", "JSON is nested too deeply");
        }
        self.space();
        let rest = &self.s[self.i..];
        for (w, v) in [("true", Value::Bool(true)), ("false", Value::Bool(false)), ("null", Value::Null)] {
            if rest.starts_with(w) {
                self.i += w.len();
                return Ok(v);
            }
        }
        match rest.bytes().next() {
            Some(b'"') => {
                self.i += 1;
                let s = self.string(it)?;
                Ok(it.str(s))
            }
            Some(b'[') => {
                self.i += 1;
                let mut v = Vec::new();
                if !self.eat(b']') {
                    loop {
                        v.push(self.value(it, depth + 1)?);
                        if self.eat(b']') {
                            break;
                        }
                        if !self.eat(b',') {
                            return self.bad(it);
                        }
                    }
                }
                Ok(it.array(v))
            }
            Some(b'{') => {
                self.i += 1;
                let o = it.plain();
                if !self.eat(b'}') {
                    loop {
                        if !self.eat(b'"') {
                            return self.bad(it);
                        }
                        let k = self.string(it)?;
                        let k: Atom = it.atoms.get(&k);
                        if !self.eat(b':') {
                            return self.bad(it);
                        }
                        let v = self.value(it, depth + 1)?;
                        o.props.borrow_mut().set(k, v);
                        if self.eat(b'}') {
                            break;
                        }
                        if !self.eat(b',') {
                            return self.bad(it);
                        }
                    }
                }
                Ok(Value::Obj(o))
            }
            Some(b'-' | b'0'..=b'9') => {
                let end = rest.find(|c: char| !matches!(c, '0'..='9' | '+' | '-' | '.' | 'e' | 'E')).unwrap_or(rest.len());
                match rest[..end].parse::<f64>() {
                    Ok(n) => {
                        self.i += end;
                        Ok(Value::Num(n))
                    }
                    Err(_) => self.bad(it),
                }
            }
            _ => self.bad(it),
        }
    }
}

