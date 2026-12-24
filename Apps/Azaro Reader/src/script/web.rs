//! What scripts see of the page: document, elements, events, timers, storage, location.
//! Everything here works on the page's own tree or on lists the Reader reads afterwards.
//! There is no fetch, no file access and no way to open a window or a program.

use super::builtins::Group;
use super::dom::{DOC, Id, Listener, WINDOW, parse_selectors};
#[cfg(test)]
use super::interp::Found;
use super::interp::{Ab, Interp, Kind, ObjRef, R, Value, index_of};
use super::parse::{Atom, Expr, Stmt, a, parse};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// A page may keep this much, the same order as browsers allow.
pub const STORAGE_MAX: usize = 1 << 20;
const TIMERS_MAX: usize = 1000;
/// Timers faster than this only burn battery: the page is drawn at most this often.
const FRAME: Duration = Duration::from_millis(33);

pub struct Timer {
    pub id: u32,
    pub func: Value,
    pub args: Vec<Value>,
    pub due: Instant,
    pub every: Option<Duration>,
    /// requestAnimationFrame passes the time
    pub frame: bool,
}

pub enum Scroll { To(Id), Top(f32) }

/// The page's state outside the tree, and what it asked the Reader to do.
#[derive(Default)]
pub struct Web {
    pub storage: Vec<(String, String)>,
    pub storage_changed: bool,
    /// with the #, or empty
    pub hash: String,
    /// a hashchange event is owed
    pub hash_changed: bool,
    pub timers: Vec<Timer>,
    pub next_timer: u32,
    pub scroll: Option<Scroll>,
    pub focus: Option<Id>,
    /// messages for the status bar: alert() and errors in event handlers
    pub notices: Vec<String>,
    /// where elements were drawn last, in CSS pixels: x, y, width, height
    pub rects: HashMap<Id, [f32; 4]>,
    pub title: String,
}

pub fn names(g: Group) -> &'static [&'static str] {
    match g {
        Group::Window => &[
            "parseInt", "parseFloat", "isNaN", "isFinite", "setTimeout", "setInterval", "clearTimeout", "clearInterval", "requestAnimationFrame",
            "cancelAnimationFrame", "queueMicrotask", "addEventListener", "removeEventListener", "dispatchEvent", "scrollTo", "scrollBy", "scroll",
            "matchMedia", "getComputedStyle", "alert", "confirm", "prompt", "encodeURIComponent", "encodeURI", "decodeURIComponent", "decodeURI",
            "focus", "blur", "print", "noop",
        ],
        Group::Node => &[
            "createElement", "createElementNS", "createTextNode", "createDocumentFragment", "createComment", "getElementById",
            "getElementsByClassName", "getElementsByTagName", "querySelector", "querySelectorAll", "append", "prepend", "appendChild", "insertBefore",
            "insertAdjacentHTML", "insertAdjacentElement", "before", "after", "remove", "removeChild", "replaceChild", "replaceChildren",
            "replaceWith", "cloneNode", "getAttribute", "getAttributeNS", "setAttribute", "setAttributeNS", "hasAttribute", "removeAttribute",
            "toggleAttribute", "getAttributeNames", "hasChildNodes", "addEventListener", "removeEventListener", "dispatchEvent", "closest",
            "matches", "contains", "click", "focus", "blur", "select", "scrollIntoView", "scrollTo", "getBoundingClientRect", "normalize",
        ],
        Group::ClassList => &["add", "remove", "toggle", "contains", "replace", "item", "forEach", "toString"],
        Group::Style | Group::Computed => &["setProperty", "getPropertyValue", "removeProperty"],
        Group::Storage => &["getItem", "setItem", "removeItem", "clear", "key"],
        Group::Location => &["toString", "reload", "assign", "replace"],
        Group::History => &["pushState", "replaceState", "back", "forward", "go"],
        _ => &[],
    }
}

fn arg(args: &[Value], i: usize) -> Value {
    args.get(i).cloned().unwrap_or(Value::Undef)
}

/// backgroundColor to background-color, and dataset names the same way.
fn kebab(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_uppercase() {
            out.push('-');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

fn camel(s: &str) -> String {
    let mut out = String::new();
    let mut up = false;
    for c in s.chars() {
        match c {
            '-' => up = true,
            c if up => {
                out.push(c.to_ascii_uppercase());
                up = false;
            }
            c => out.push(c),
        }
    }
    out
}

fn style_list(s: &str) -> Vec<(String, String)> {
    super::dom::split_top(s, b';').filter_map(|d| d.split_once(':')).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).filter(|d| !d.0.is_empty()).collect()
}

/// Attributes that are on or off, with their property name.
const FLAGS: &[(&str, &str)] = &[
    ("disabled", "disabled"), ("hidden", "hidden"), ("open", "open"), ("required", "required"), ("readOnly", "readonly"), ("multiple", "multiple"),
    ("defaultChecked", "checked"), ("autofocus", "autofocus"),
];
/// Properties that just mirror an attribute.
const MIRROR: &[(&str, &str)] = &[
    ("id", "id"), ("className", "class"), ("href", "href"), ("src", "src"), ("type", "type"), ("name", "name"), ("placeholder", "placeholder"),
    ("title", "title"), ("alt", "alt"), ("min", "min"), ("max", "max"), ("step", "step"), ("htmlFor", "for"), ("rel", "rel"), ("target", "target"),
    ("lang", "lang"), ("dir", "dir"), ("role", "role"), ("colSpan", "colspan"), ("rowSpan", "rowspan"), ("defaultValue", "value"), ("rows", "rows"),
    ("cols", "cols"), ("inputMode", "inputmode"), ("ariaLabel", "aria-label"), ("tabIndex", "tabindex"),
];

impl Interp {
    pub fn setup_web(&mut self) {
        let g = self.global.clone();
        for n in ["window", "self", "globalThis"] {
            self.put(&g, n, Value::Obj(g.clone()));
        }
        self.this = Value::Obj(g.clone());
        let doc = self.node(DOC);
        self.put(&g, "document", doc.clone());
        for (n, grp) in [("localStorage", Group::Storage), ("sessionStorage", Group::Storage), ("location", Group::Location), ("history", Group::History)] {
            let p = self.proto("Object");
            let o = self.obj(Kind::Part(grp, DOC), p);
            self.put(&g, n, Value::Obj(o.clone()));
            if n == "location" {
                if let Value::Obj(d) = &doc {
                    self.put(d, n, Value::Obj(o));
                }
            }
        }
        let nav = self.plain();
        for (k, v) in [("userAgent", "Azaro Reader"), ("language", "en"), ("platform", "")] {
            let v = self.str(v);
            self.put(&nav, k, v);
        }
        self.put(&nav, "onLine", Value::Bool(false));
        self.put(&g, "navigator", Value::Obj(nav));
        // the same clock requestAnimationFrame hands out
        let perf = self.plain();
        let now = self.native(Group::DateStatic, "now");
        self.put(&perf, "now", now);
        self.put(&g, "performance", Value::Obj(perf));
        for (k, v) in [("innerWidth", super::dom::VIEW_W as f64), ("innerHeight", 1122.0), ("devicePixelRatio", 1.0), ("scrollX", 0.0), ("scrollY", 0.0), ("pageYOffset", 0.0)] {
            self.put(&g, k, Value::Num(v));
        }
    }

    /// The one object a script sees for an element, so `a === b` works.
    pub fn node(&mut self, id: Id) -> Value {
        if let Some(w) = &self.dom.n(id).wrapper {
            return Value::Obj(w.clone());
        }
        let p = self.proto("Element");
        let o = self.obj(Kind::Node(id), p);
        self.dom.nodes[id as usize].wrapper = Some(o.clone());
        Value::Obj(o)
    }
    fn maybe(&mut self, id: Option<Id>) -> Value {
        id.map_or(Value::Null, |n| self.node(n))
    }
    fn nodes(&mut self, ids: Vec<Id>) -> Value {
        let v = ids.into_iter().map(|n| self.node(n)).collect();
        self.array(v)
    }
    pub fn node_id(&self, v: &Value) -> Option<Id> {
        match v {
            Value::Obj(o) => match &*o.kind.borrow() {
                Kind::Node(n) => Some(*n),
                _ => None,
            },
            _ => None,
        }
    }

    fn part(&mut self, g: Group, id: Id) -> Value {
        let p = self.proto("Object");
        Value::Obj(self.obj(Kind::Part(g, id), p))
    }

    /// Elements stay, anything else becomes text.
    fn to_node(&mut self, v: &Value) -> R<Id> {
        if let Some(n) = self.node_id(v) {
            return Ok(n);
        }
        let s = self.to_str(v)?;
        Ok(self.dom.text_node(&s))
    }

    fn put_in(&mut self, parent: Id, n: Id, before: Option<Id>) -> R<()> {
        self.charge(8)?;
        if matches!(n, DOC | WINDOW) || !self.dom.insert(parent, n, before) {
            return self.type_error("an element cannot be put inside itself");
        }
        Ok(())
    }

    fn parse_html(&mut self, s: &str) -> R<Id> {
        self.charge(s.len() / 8)?;
        self.check(s.len().saturating_mul(8))?;
        let f = self.dom.create("#fragment");
        self.dom.parse_into(f, s, false);
        self.check(0)?;
        Ok(f)
    }

    fn attr(&self, id: Id, k: &str) -> Option<String> {
        self.dom.n(id).attr(k).map(str::to_string)
    }

    // ---------- reading a property ----------

    pub fn web_get(&mut self, o: &ObjRef, k: Atom) -> R<Option<Value>> {
        let (g, id) = match &*o.kind.borrow() {
            Kind::Node(n) => (Group::Node, *n),
            Kind::Part(g, n) => (*g, *n),
            _ => return Ok(None),
        };
        let name = self.atoms.name(k);
        let name = &*name;
        Ok(match g {
            Group::Node => return self.node_get(id, name),
            Group::ClassList => {
                let v = self.attr(id, "class").unwrap_or_default();
                match name {
                    "length" => Some(Value::Num(v.split_whitespace().count() as f64)),
                    "value" => Some(self.str(v)),
                    _ => index_of(name).map(|i| v.split_whitespace().nth(i).map_or(Value::Undef, |c| self.str(c))),
                }
            }
            Group::Style | Group::Computed => {
                if names(g).contains(&name) {
                    None
                } else if name == "cssText" {
                    let v = self.attr(id, "style").unwrap_or_default();
                    Some(self.str(v))
                } else {
                    let v = self.style_value(g, id, &kebab(name));
                    Some(self.str(v))
                }
            }
            Group::Dataset => self.attr(id, &format!("data-{}", kebab(name))).map(|v| self.str(v)),
            Group::Storage => match name {
                "length" => Some(Value::Num(self.web.storage.len() as f64)),
                _ if names(g).contains(&name) => None,
                _ => self.web.storage.iter().find(|s| s.0 == name).map(|s| self.str(s.1.clone())),
            },
            Group::Location => match name {
                "hash" | "href" => Some(self.str(self.web.hash.clone())),
                "pathname" | "search" | "host" | "hostname" | "origin" => Some(self.str("")),
                "protocol" => Some(self.str("file:")),
                _ => None,
            },
            _ => None,
        })
    }

    fn style_value(&self, g: Group, id: Id, prop: &str) -> String {
        if g == Group::Computed {
            if prop.starts_with("--") {
                return self.dom.css.resolve(self.dom.css.var(prop).unwrap_or(""));
            }
            let v = self.dom.cascade(id, None).into_iter().rev().find(|d| d.0 == prop).map(|d| d.1.to_string()).unwrap_or_default();
            return self.dom.css.resolve(&v);
        }
        style_list(self.dom.n(id).attr("style").unwrap_or("")).into_iter().rev().find(|d| d.0 == prop).map(|d| d.1).unwrap_or_default()
    }

    fn node_get(&mut self, id: Id, name: &str) -> R<Option<Value>> {
        if id == DOC {
            let v = match name {
                "body" | "head" => Some(self.dom.find_tag(name)),
                "documentElement" => Some(self.dom.find_tag("html")),
                "activeElement" => Some(self.web.focus.or_else(|| self.dom.find_tag("body"))),
                _ => None,
            };
            if let Some(v) = v {
                return Ok(Some(self.maybe(v)));
            }
            match name {
                "title" => return Ok(Some(self.str(self.web.title.clone()))),
                "readyState" => return Ok(Some(self.str("complete"))),
                "hidden" => return Ok(Some(Value::Bool(false))),
                "visibilityState" => return Ok(Some(self.str("visible"))),
                "cookie" => return Ok(Some(self.str(""))),
                "defaultView" => return Ok(Some(Value::Obj(self.global.clone()))),
                _ => {}
            }
        }
        let n = self.dom.n(id);
        let tag = n.tag.clone();
        let is_text = n.is_text();
        let element = |it: &Interp, v: Option<Id>| v.filter(|&p| it.dom.n(p).is_element());
        Ok(Some(match name {
            "nodeType" => Value::Num(match &*tag { "#text" => 3.0, "#document" => 9.0, "#fragment" => 11.0, _ => 1.0 }),
            "nodeName" | "tagName" => self.str(tag.to_uppercase()),
            "localName" => self.str(&*tag),
            "parentNode" => {
                let p = n.parent;
                self.maybe(p)
            }
            "parentElement" => {
                let p = element(self, n.parent);
                self.maybe(p)
            }
            "children" => {
                let v = self.dom.elements(id);
                self.nodes(v)
            }
            "childNodes" => {
                let v = n.kids.clone();
                self.nodes(v)
            }
            "childElementCount" => Value::Num(self.dom.elements(id).len() as f64),
            "firstChild" | "lastChild" => {
                let v = if name == "firstChild" { n.kids.first() } else { n.kids.last() }.copied();
                self.maybe(v)
            }
            "firstElementChild" => {
                let v = self.dom.elements(id).first().copied();
                self.maybe(v)
            }
            "lastElementChild" => {
                let v = self.dom.elements(id).last().copied();
                self.maybe(v)
            }
            "nextElementSibling" | "previousElementSibling" => {
                let v = self.dom.sibling(id, if name.starts_with('n') { 1 } else { -1 });
                self.maybe(v)
            }
            "nextSibling" | "previousSibling" => {
                let v = n.parent.and_then(|p| {
                    let kids = &self.dom.n(p).kids;
                    let i = kids.iter().position(|&k| k == id)?;
                    kids.get(i.checked_add_signed(if name.starts_with('n') { 1 } else { -1 })?).copied()
                });
                self.maybe(v)
            }
            "ownerDocument" => self.node(DOC),
            "isConnected" => Value::Bool(self.dom.contains(DOC, id)),
            "textContent" | "innerText" | "data" | "nodeValue" => {
                if matches!(name, "data" | "nodeValue") && !is_text {
                    return Ok(if name == "data" { None } else { Some(Value::Null) });
                }
                let s = self.dom.text_content(id);
                self.check_string(s.len())?;
                self.str(s)
            }
            "innerHTML" | "outerHTML" => {
                let s = self.dom.html(id, name == "outerHTML");
                self.charge(s.len() / 16)?;
                self.check_string(s.len())?;
                self.str(s)
            }
            "classList" => self.part(Group::ClassList, id),
            "style" => self.part(Group::Style, id),
            "dataset" => self.part(Group::Dataset, id),
            "content" if &*tag == "template" => self.node(id),
            "value" if matches!(&*tag, "input" | "select" | "textarea" | "option" | "button" | "progress" | "meter" | "output") => {
                let v = self.dom.value(id);
                if matches!(&*tag, "progress" | "meter") { Value::Num(super::str_num(&v)) } else { self.str(v) }
            }
            "valueAsNumber" => Value::Num(self.dom.value(id).trim().parse().unwrap_or(f64::NAN)),
            "checked" if &*tag == "input" => Value::Bool(self.dom.checked(id)),
            "selected" if &*tag == "option" => {
                let mut p = n.parent;
                while let Some(q) = p.filter(|&q| &*self.dom.n(q).tag != "select") {
                    p = self.dom.n(q).parent;
                }
                Value::Bool(p.is_some_and(|s| self.dom.selected(s).and_then(|i| self.dom.options(s).get(i).copied()) == Some(id)))
            }
            "selectedIndex" if &*tag == "select" => Value::Num(self.dom.selected(id).map_or(-1.0, |i| i as f64)),
            "options" if &*tag == "select" => {
                let v = self.dom.options(id);
                self.nodes(v)
            }
            "selectedOptions" if &*tag == "select" => {
                let v = self.dom.selected(id).and_then(|i| self.dom.options(id).get(i).copied()).into_iter().collect();
                self.nodes(v)
            }
            "offsetWidth" | "clientWidth" | "scrollWidth" => Value::Num(self.web.rects.get(&id).map_or(0.0, |r| r[2]) as f64),
            "offsetHeight" | "clientHeight" | "scrollHeight" => Value::Num(self.web.rects.get(&id).map_or(0.0, |r| r[3]) as f64),
            "offsetTop" => Value::Num(self.web.rects.get(&id).map_or(0.0, |r| r[1]) as f64),
            "offsetLeft" => Value::Num(self.web.rects.get(&id).map_or(0.0, |r| r[0]) as f64),
            "scrollTop" | "scrollLeft" => Value::Num(0.0),
            "namespaceURI" => self.str("http://www.w3.org/1999/xhtml"),
            _ => {
                if let Some(ev) = name.strip_prefix("on").filter(|e| !e.is_empty()) {
                    let f = n.listeners.iter().find(|l| l.prop && l.kind == ev).map(|l| l.func.clone());
                    return Ok(Some(f.unwrap_or(Value::Null)));
                }
                if let Some((_, at)) = FLAGS.iter().find(|f| f.0 == name) {
                    return Ok(Some(Value::Bool(n.attr(at).is_some())));
                }
                match MIRROR.iter().find(|m| m.0 == name) {
                    Some((_, at)) => match n.attr(at) {
                        Some(v) => self.str(v),
                        None if name == "type" && &*tag == "input" => self.str("text"),
                        None if name == "type" && &*tag == "button" => self.str("submit"),
                        None if name == "tabIndex" => Value::Num(-1.0),
                        None => self.str(""),
                    },
                    None => return Ok(None),
                }
            }
        }))
    }

    // ---------- writing a property ----------

    /// False when the name means nothing here, so it is kept as a plain property.
    pub fn web_set(&mut self, o: &ObjRef, k: Atom, v: &Value) -> R<bool> {
        let (g, id) = match &*o.kind.borrow() {
            Kind::Node(n) => (Group::Node, *n),
            Kind::Part(g, n) => (*g, *n),
            _ => return Ok(false),
        };
        let name = self.atoms.name(k);
        let name = &*name;
        match g {
            Group::Node => return self.node_set(id, name, v),
            Group::ClassList if name == "value" => {
                let s = self.to_str(v)?;
                self.dom.set_attr(id, "class", &s);
            }
            Group::Style => {
                let s = self.to_str(v)?;
                if name == "cssText" { self.dom.set_attr(id, "style", &s) } else { self.set_style(id, &kebab(name), &s) }
            }
            Group::Dataset => {
                let s = self.to_str(v)?;
                self.dom.set_attr(id, &format!("data-{}", kebab(name)), &s);
            }
            Group::Storage => {
                let s = self.to_str(v)?;
                self.store(name, Some(&s))?;
            }
            Group::Location => {
                let s = self.to_str(v)?;
                match name {
                    "hash" => self.go(&s),
                    "href" if s.starts_with('#') => self.go(&s),
                    "href" => self.web.notices.push("this page tried to open another address, which the Reader does not do".into()),
                    _ => {}
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn set_style(&mut self, id: Id, prop: &str, v: &str) {
        let mut list = style_list(self.dom.n(id).attr("style").unwrap_or(""));
        list.retain(|d| d.0 != prop);
        let v = v.trim();
        if !v.is_empty() && !v.contains(';') {
            list.push((prop.to_string(), v.to_string()));
        }
        let s = list.iter().map(|(k, v)| format!("{k}: {v};")).collect::<Vec<_>>().join(" ");
        self.dom.set_attr(id, "style", &s);
    }

    /// Goes to a place in the page, as a click on `#place` does.
    pub fn go(&mut self, hash: &str) {
        let h = hash.trim_start_matches('#');
        let h = if h.is_empty() { String::new() } else { format!("#{h}") };
        if h == self.web.hash {
            return;
        }
        if let Some(n) = self.dom.by_id(h.trim_start_matches('#')) {
            self.web.scroll = Some(Scroll::To(n));
        }
        self.web.hash = h;
        self.web.hash_changed = true;
    }

    fn store(&mut self, k: &str, v: Option<&str>) -> R<()> {
        let held: usize = self.web.storage.iter().filter(|s| s.0 != k).map(|s| s.0.len() + s.1.len()).sum();
        if let Some(v) = v {
            if held + k.len() + v.len() > STORAGE_MAX {
                return self.fail("QuotaExceededError", "the page's storage is full");
            }
            match self.web.storage.iter_mut().find(|s| s.0 == k) {
                Some(s) if s.1 == v => return Ok(()),
                Some(s) => s.1 = v.to_string(),
                None => self.web.storage.push((k.to_string(), v.to_string())),
            }
        } else {
            self.web.storage.retain(|s| s.0 != k);
        }
        self.web.storage_changed = true;
        Ok(())
    }

    fn node_set(&mut self, id: Id, name: &str, v: &Value) -> R<bool> {
        self.charge(4)?;
        if let Some(ev) = name.strip_prefix("on").filter(|e| !e.is_empty()) {
            let node = self.dom.m(id);
            let old: Vec<Listener> = node.listeners.extract_if(.., |l| l.prop && l.kind == ev).collect();
            drop(old);
            if self.callable(v) {
                self.dom.m(id).listeners.push(Listener { kind: ev.to_string(), func: v.clone(), once: false, prop: true });
            }
            return Ok(true);
        }
        let tag = self.dom.n(id).tag.clone();
        if let Some((_, at)) = FLAGS.iter().find(|f| f.0 == name) {
            if self.truthy(v) { self.dom.set_attr(id, at, "") } else { self.dom.del_attr(id, at) }
            return Ok(true);
        }
        match name {
            "textContent" | "innerText" | "data" | "nodeValue" => {
                let s = if matches!(v, Value::Null) { Rc::new(String::new()) } else { self.to_str(v)? };
                if self.dom.n(id).is_text() {
                    self.dom.m(id).text = s.to_string();
                } else {
                    self.dom.clear(id);
                    if !s.is_empty() {
                        let t = self.dom.text_node(&s);
                        self.dom.append(id, t);
                    }
                }
            }
            "innerHTML" | "outerHTML" => {
                let s = self.to_str(v)?;
                let f = self.parse_html(&s)?;
                if name == "innerHTML" {
                    self.dom.clear(id);
                    self.put_in(id, f, None)?;
                } else if let Some(p) = self.dom.n(id).parent {
                    self.put_in(p, f, Some(id))?;
                    self.dom.detach(id);
                }
            }
            "value" if matches!(&*tag, "input" | "textarea" | "select" | "button" | "option" | "progress" | "meter") => {
                let s = self.to_str(v)?;
                if &*tag == "select" {
                    let at = self.dom.options(id).iter().position(|&o| self.dom.value(o) == **s);
                    self.dom.select(id, at);
                } else if matches!(&*tag, "button" | "option" | "progress" | "meter") {
                    self.dom.set_attr(id, "value", &s);
                } else {
                    self.dom.m(id).value = Some(s.to_string());
                }
            }
            "valueAsNumber" => {
                let s = self.to_str(v)?;
                self.dom.m(id).value = Some(s.to_string());
            }
            "checked" => {
                let on = self.truthy(v);
                self.dom.set_checked(id, on);
            }
            "selected" if &*tag == "option" => {
                let on = self.truthy(v);
                let mut p = self.dom.n(id).parent;
                while let Some(q) = p.filter(|&q| &*self.dom.n(q).tag != "select") {
                    p = self.dom.n(q).parent;
                }
                match p {
                    Some(s) if on => {
                        let at = self.dom.options(s).iter().position(|&o| o == id);
                        self.dom.select(s, at);
                    }
                    _ => self.dom.m(id).checked = Some(on),
                }
            }
            "selectedIndex" if &*tag == "select" => {
                let i = self.to_num(v)?;
                self.dom.select(id, if i >= 0.0 { Some(i as usize) } else { None });
            }
            "title" if id == DOC => self.web.title = self.to_str(v)?.to_string(),
            "style" => {
                let s = self.to_str(v)?;
                self.dom.set_attr(id, "style", &s);
            }
            "scrollTop" | "scrollLeft" => {}
            _ => match MIRROR.iter().find(|m| m.0 == name) {
                Some((_, at)) if id != DOC => {
                    let s = self.to_str(v)?;
                    self.dom.set_attr(id, at, &s);
                }
                _ => return Ok(false),
            },
        }
        self.check(0)?;
        Ok(true)
    }

    pub fn web_keys(&self, g: Group, id: Id) -> Vec<String> {
        match g {
            Group::Dataset => self.dom.n(id).attrs.iter().filter_map(|a| a.0.strip_prefix("data-")).map(camel).collect(),
            Group::Storage => self.web.storage.iter().map(|s| s.0.clone()).collect(),
            _ => vec![],
        }
    }

    pub fn web_delete(&mut self, o: &ObjRef, k: Atom) -> R<()> {
        let part = match &*o.kind.borrow() {
            Kind::Part(g, n) => Some((*g, *n)),
            _ => None,
        };
        let name = self.atoms.name(k);
        match part {
            Some((Group::Dataset, n)) => self.dom.del_attr(n, &format!("data-{}", kebab(&name))),
            Some((Group::Storage, _)) => self.store(&name, None)?,
            Some((Group::Style, n)) => self.set_style(n, &kebab(&name), ""),
            _ => {}
        }
        Ok(())
    }

    // ---------- calls ----------

    pub fn web_call(&mut self, g: Group, n: &'static str, this: &Value, args: &[Value]) -> R {
        let first = arg(args, 0);
        if g == Group::Window {
            return self.window_call(n, args);
        }
        let part = match this {
            Value::Obj(o) => match &*o.kind.borrow() {
                Kind::Node(n) => Some((Group::Node, *n)),
                Kind::Part(g, n) => Some((*g, *n)),
                _ => None,
            },
            _ => None,
        };
        let Some((_, id)) = part.filter(|p| p.0 == g || (g == Group::Style && p.0 == Group::Computed)) else {
            return self.type_error(format!("{n} was called on the wrong kind of object"));
        };
        match g {
            Group::Node => return self.node_call(id, n, args),
            Group::ClassList => {
                let v = self.attr(id, "class").unwrap_or_default();
                let mut list: Vec<String> = v.split_whitespace().map(str::to_string).collect();
                let c = self.to_str(&first)?;
                let mut result = Value::Undef;
                match n {
                    "add" | "remove" => {
                        for x in args {
                            let c = self.to_str(x)?;
                            list.retain(|l| *l != **c || n == "add");
                            if n == "add" && !list.iter().any(|l| *l == **c) {
                                list.push(c.to_string());
                            }
                        }
                    }
                    "toggle" => {
                        let on = match arg(args, 1) {
                            Value::Undef => !list.iter().any(|l| *l == **c),
                            f => self.truthy(&f),
                        };
                        list.retain(|l| *l != **c);
                        if on {
                            list.push(c.to_string());
                        }
                        result = Value::Bool(on);
                    }
                    "replace" => {
                        let to = self.to_str(&arg(args, 1))?;
                        let at = list.iter().position(|l| *l == **c);
                        if let Some(i) = at {
                            list[i] = to.to_string();
                        }
                        result = Value::Bool(at.is_some());
                    }
                    "contains" => return Ok(Value::Bool(list.iter().any(|l| *l == **c))),
                    "item" => {
                        let i = self.to_num(&first)? as usize;
                        return Ok(list.get(i).map_or(Value::Null, |s| self.str(s.clone())));
                    }
                    "forEach" => {
                        let v = list.into_iter().map(|s| self.str(s)).collect();
                        let arr = self.array(v);
                        return self.builtin(Group::Arr, "forEach", &arr, args);
                    }
                    _ => return Ok(self.str(v)),
                }
                let joined = list.join(" ");
                if joined != v {
                    self.dom.set_attr(id, "class", &joined);
                }
                return Ok(result);
            }
            Group::Style | Group::Computed => {
                let p = self.to_str(&first)?;
                match n {
                    "getPropertyValue" => {
                        let g = part.map_or(g, |p| p.0);
                        let v = self.style_value(g, id, &p);
                        return Ok(self.str(v));
                    }
                    _ if g == Group::Computed => {}
                    "setProperty" => {
                        let v = self.to_str(&arg(args, 1))?;
                        self.set_style(id, &p, &v);
                    }
                    _ => self.set_style(id, &p, ""),
                }
            }
            Group::Storage => {
                let k = self.to_str(&first)?;
                match n {
                    "getItem" => return Ok(self.web.storage.iter().find(|s| s.0 == **k).map_or(Value::Null, |s| self.str(s.1.clone()))),
                    "setItem" => {
                        let v = self.to_str(&arg(args, 1))?;
                        self.store(&k, Some(&v))?;
                    }
                    "removeItem" => self.store(&k, None)?,
                    "key" => {
                        let i = self.to_num(&first)? as usize;
                        return Ok(self.web.storage.get(i).map_or(Value::Null, |s| self.str(s.0.clone())));
                    }
                    _ => {
                        self.web.storage.clear();
                        self.web.storage_changed = true;
                    }
                }
            }
            Group::Location => match n {
                "toString" => return Ok(self.str(self.web.hash.clone())),
                "assign" | "replace" => {
                    let s = self.to_str(&first)?;
                    if s.starts_with('#') {
                        self.go(&s);
                    }
                }
                _ => {}
            },
            Group::History if matches!(n, "pushState" | "replaceState") => {
                let url = arg(args, 2);
                if !matches!(url, Value::Undef | Value::Null) {
                    let s = self.to_str(&url)?;
                    self.web.hash = s.find('#').map_or(String::new(), |p| s[p..].to_string());
                }
            }
            _ => {}
        }
        Ok(Value::Undef)
    }

    fn window_call(&mut self, n: &'static str, args: &[Value]) -> R {
        let first = arg(args, 0);
        Ok(match n {
            "parseInt" | "parseFloat" => return self.parse_number(n, args),
            "isNaN" => Value::Bool(self.to_num(&first)?.is_nan()),
            "isFinite" => Value::Bool(self.to_num(&first)?.is_finite()),
            "setTimeout" | "setInterval" | "requestAnimationFrame" | "queueMicrotask" => {
                if !self.callable(&first) {
                    return self.type_error(format!("{n} needs a function, text is not run as code"));
                }
                if self.web.timers.len() >= TIMERS_MAX {
                    return Err(Ab::Stop("it started too many timers".into()));
                }
                let ms = self.to_num(&arg(args, 1))?;
                let wait = if matches!(n, "setTimeout" | "setInterval") && ms > 0.0 { Duration::from_millis(ms.min(2147483647.0) as u64) } else { Duration::ZERO };
                let frame = n == "requestAnimationFrame";
                let every = (n == "setInterval").then_some(wait.max(FRAME));
                self.web.next_timer += 1;
                let id = self.web.next_timer;
                let wait = if n == "setTimeout" || n == "queueMicrotask" { wait } else { wait.max(FRAME) };
                let more = if frame { vec![] } else { args.get(2..).unwrap_or(&[]).to_vec() };
                self.web.timers.push(Timer { id, func: first, args: more, due: Instant::now() + wait, every, frame });
                Value::Num(id as f64)
            }
            "clearTimeout" | "clearInterval" | "cancelAnimationFrame" => {
                let id = self.to_num(&first)?;
                let gone: Vec<Timer> = self.web.timers.extract_if(.., |t| t.id as f64 == id).collect();
                drop(gone);
                Value::Undef
            }
            "addEventListener" | "removeEventListener" | "dispatchEvent" => return self.node_call(WINDOW, n, args),
            "scrollTo" | "scroll" => {
                let y = if let Value::Obj(_) = first { self.get_named(&first, "top")? } else { arg(args, 1) };
                let y = self.to_num(&y)?;
                self.web.scroll = Some(Scroll::Top(if y.is_finite() { y as f32 } else { 0.0 }));
                Value::Undef
            }
            "matchMedia" => {
                let q = self.to_str(&first)?;
                let o = self.plain();
                let hit = super::dom::media_applies(&q);
                self.put(&o, "matches", Value::Bool(hit));
                self.put(&o, "media", Value::Str(q));
                for k in ["addEventListener", "removeEventListener", "addListener", "removeListener"] {
                    let f = self.native(Group::Window, "noop");
                    self.put(&o, k, f);
                }
                Value::Obj(o)
            }
            "getComputedStyle" => match self.node_id(&first) {
                Some(id) => self.part(Group::Computed, id),
                None => return self.type_error("getComputedStyle needs an element"),
            },
            "alert" => {
                let s = self.to_str(&first)?;
                if self.web.notices.len() < 5 {
                    self.web.notices.push(s.chars().take(200).collect());
                }
                Value::Undef
            }
            // nobody is asked, so the safe answer is no
            "confirm" => Value::Bool(false),
            "prompt" => Value::Null,
            "encodeURIComponent" | "encodeURI" => {
                let s = self.to_str(&first)?;
                self.check_string(s.len() * 3)?;
                let keep: &[u8] = if n == "encodeURI" { b"-_.!~*'();/?:@&=+$,#" } else { b"-_.!~*'()" };
                let mut out = String::new();
                for &b in s.as_bytes() {
                    if b.is_ascii_alphanumeric() || keep.contains(&b) { out.push(b as char) } else { out.push_str(&format!("%{b:02X}")) }
                }
                self.str(out)
            }
            "decodeURIComponent" | "decodeURI" => {
                let s = self.to_str(&first)?;
                let b = s.as_bytes();
                let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
                while i < b.len() {
                    if b[i] == b'%' {
                        let hex = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok());
                        let Some(h) = hex else { return self.fail("URIError", "URI malformed") };
                        out.push(h);
                        i += 3;
                    } else {
                        out.push(b[i]);
                        i += 1;
                    }
                }
                match String::from_utf8(out) {
                    Ok(s) => self.str(s),
                    Err(_) => return self.fail("URIError", "URI malformed"),
                }
            }
            _ => Value::Undef,
        })
    }

    fn select_nodes(&mut self, root: Id, sel: &Value, first: bool) -> R<Vec<Id>> {
        let s = self.to_str(sel)?;
        self.charge(self.dom.nodes.len() / 2)?;
        match self.dom.query(root, &s, first) {
            Ok(v) => Ok(v),
            Err(e) => self.fail("SyntaxError", e),
        }
    }

    fn node_call(&mut self, id: Id, n: &'static str, args: &[Value]) -> R {
        let first = arg(args, 0);
        self.charge(8)?;
        self.check(0)?;
        let parent = self.dom.n(id).parent;
        Ok(match n {
            "createElement" | "createElementNS" => {
                let t = self.to_str(&if n == "createElementNS" { arg(args, 1) } else { first })?;
                if t.is_empty() || !t.starts_with(|c: char| c.is_ascii_alphabetic()) || t.contains(|c: char| c.is_whitespace() || "<>/\"'=".contains(c)) {
                    return self.type_error(format!("'{t}' is not a valid element name"));
                }
                let e = self.dom.create(&t.to_ascii_lowercase());
                self.node(e)
            }
            "createTextNode" => {
                let s = self.to_str(&first)?;
                let t = self.dom.text_node(&s);
                self.node(t)
            }
            "createComment" => {
                let t = self.dom.text_node("");
                self.node(t)
            }
            "createDocumentFragment" => {
                let f = self.dom.create("#fragment");
                self.node(f)
            }
            "getElementById" => {
                let s = self.to_str(&first)?;
                self.charge(self.dom.nodes.len() / 4)?;
                let v = self.dom.by_id(&s);
                self.maybe(v)
            }
            "getElementsByClassName" | "getElementsByTagName" => {
                let s = self.to_str(&first)?;
                self.charge(self.dom.nodes.len() / 2)?;
                let class = n.ends_with("ClassName");
                let v = self.dom.all(id).into_iter().filter(|&k| {
                    let e = self.dom.n(k);
                    e.is_element() && if class { s.split_whitespace().all(|c| e.has_class(c)) } else { **s == *"*" || s.eq_ignore_ascii_case(&e.tag) }
                });
                let v = v.collect();
                self.nodes(v)
            }
            "querySelector" => {
                let v = self.select_nodes(id, &first, true)?.first().copied();
                self.maybe(v)
            }
            "querySelectorAll" => {
                let v = self.select_nodes(id, &first, false)?;
                self.nodes(v)
            }
            "append" | "prepend" | "replaceChildren" => {
                let mut list = Vec::new();
                for v in args {
                    list.push(self.to_node(v)?);
                }
                if n == "replaceChildren" {
                    self.dom.clear(id);
                }
                let before = if n == "prepend" { self.dom.n(id).kids.first().copied() } else { None };
                for k in list {
                    self.put_in(id, k, before)?;
                }
                Value::Undef
            }
            "appendChild" | "insertBefore" => {
                let Some(k) = self.node_id(&first) else { return self.type_error(format!("{n} needs an element")) };
                let before = self.node_id(&arg(args, 1)).filter(|_| n == "insertBefore");
                if before.is_some_and(|b| self.dom.n(b).parent != Some(id)) {
                    return self.type_error("the element to insert before is not in here");
                }
                self.put_in(id, k, before)?;
                first
            }
            "before" | "after" | "replaceWith" => {
                let Some(p) = parent else { return Ok(Value::Undef) };
                let at = if n == "after" {
                    let kids = &self.dom.n(p).kids;
                    kids.iter().position(|&k| k == id).and_then(|i| kids.get(i + 1).copied())
                } else {
                    Some(id)
                };
                for v in args {
                    let k = self.to_node(v)?;
                    self.put_in(p, k, at)?;
                }
                if n == "replaceWith" {
                    self.dom.detach(id);
                }
                Value::Undef
            }
            "insertAdjacentHTML" | "insertAdjacentElement" => {
                let what = if n.ends_with("HTML") {
                    let s = self.to_str(&arg(args, 1))?;
                    self.parse_html(&s)?
                } else {
                    self.to_node(&arg(args, 1))?
                };
                let at = self.to_str(&first)?;
                let (p, before) = match &*at.to_ascii_lowercase() {
                    "afterbegin" => (Some(id), self.dom.n(id).kids.first().copied()),
                    "beforeend" => (Some(id), None),
                    "beforebegin" => (parent, Some(id)),
                    "afterend" => {
                        let kids = parent.map(|p| self.dom.n(p).kids.clone()).unwrap_or_default();
                        (parent, kids.iter().position(|&k| k == id).and_then(|i| kids.get(i + 1).copied()))
                    }
                    _ => return self.fail("SyntaxError", format!("'{at}' is not a place to insert")),
                };
                if let Some(p) = p {
                    self.put_in(p, what, before)?;
                }
                Value::Undef
            }
            "remove" => {
                self.dom.detach(id);
                Value::Undef
            }
            "removeChild" | "replaceChild" => {
                let gone = if n == "removeChild" { first.clone() } else { arg(args, 1) };
                let Some(k) = self.node_id(&gone).filter(|&k| self.dom.n(k).parent == Some(id)) else {
                    return self.type_error("the element is not in here");
                };
                if n == "replaceChild" {
                    let new = self.to_node(&first)?;
                    self.put_in(id, new, Some(k))?;
                }
                self.dom.detach(k);
                gone
            }
            "cloneNode" => {
                let deep = self.truthy(&first);
                if deep {
                    let k = self.dom.all(id).len();
                    self.charge(k * 4)?;
                    self.check(k * 300)?;
                }
                let c = self.dom.clone_node(id, deep, 0);
                self.node(c)
            }
            "getAttribute" | "getAttributeNS" | "hasAttribute" => {
                let k = self.to_str(&if n == "getAttributeNS" { arg(args, 1) } else { first })?.to_ascii_lowercase();
                let v = self.attr(id, &k);
                if n == "hasAttribute" { Value::Bool(v.is_some()) } else { v.map_or(Value::Null, |v| self.str(v)) }
            }
            "setAttribute" | "setAttributeNS" => {
                let i = (n == "setAttributeNS") as usize;
                let k = self.to_str(&arg(args, i))?;
                let v = self.to_str(&arg(args, i + 1))?;
                if k.is_empty() || k.contains(|c: char| c.is_whitespace() || "<>\"'=/".contains(c)) {
                    return self.type_error(format!("'{k}' is not a valid attribute name"));
                }
                self.dom.set_attr(id, &k, &v);
                Value::Undef
            }
            "removeAttribute" => {
                let k = self.to_str(&first)?;
                self.dom.del_attr(id, &k);
                Value::Undef
            }
            "toggleAttribute" => {
                let k = self.to_str(&first)?;
                let on = match arg(args, 1) {
                    Value::Undef => self.attr(id, &k.to_ascii_lowercase()).is_none(),
                    v => self.truthy(&v),
                };
                if on { self.dom.set_attr(id, &k, "") } else { self.dom.del_attr(id, &k) }
                Value::Bool(on)
            }
            "getAttributeNames" => {
                let v = self.dom.n(id).attrs.iter().map(|a| self.str(&*a.0)).collect();
                self.array(v)
            }
            "hasChildNodes" => Value::Bool(!self.dom.n(id).kids.is_empty()),
            "addEventListener" => {
                let kind = self.to_str(&first)?.to_string();
                let func = arg(args, 1);
                let opts = arg(args, 2);
                let once = if let Value::Obj(_) = opts { self.get_named(&opts, "once")? } else { Value::Undef };
                let once = self.truthy(&once);
                let twice = self.dom.n(id).listeners.iter().any(|l| !l.prop && l.kind == kind && self.strict_eq(&l.func, &func));
                if self.callable(&func) && !twice {
                    self.dom.m(id).listeners.push(Listener { kind, func, once, prop: false });
                }
                Value::Undef
            }
            "removeEventListener" => {
                let (kind, func) = (self.to_str(&first)?, arg(args, 1));
                let at = self.dom.n(id).listeners.iter().position(|l| !l.prop && l.kind == **kind && self.strict_eq(&l.func, &func));
                if let Some(i) = at {
                    let gone = self.dom.m(id).listeners.remove(i);
                    drop(gone);
                }
                Value::Undef
            }
            "dispatchEvent" => {
                let bubbles = self.get(&first, a::BUBBLES)?;
                let bubbles = self.truthy(&bubbles);
                if !matches!(&first, Value::Obj(o) if matches!(&*o.kind.borrow(), Kind::Event(..))) {
                    return self.type_error("dispatchEvent needs an Event");
                }
                Value::Bool(self.fire(id, &first, bubbles)?)
            }
            "closest" | "matches" => {
                let s = self.to_str(&first)?;
                let sels = match parse_selectors(&s) {
                    Ok(v) => v,
                    Err(e) => return self.fail("SyntaxError", e),
                };
                let mut at = Some(id).filter(|&k| self.dom.n(k).is_element());
                while let Some(k) = at {
                    self.charge(2)?;
                    let hit = sels.iter().any(|s| self.dom.matches(k, s));
                    if hit || n == "matches" {
                        return Ok(if n == "matches" { Value::Bool(hit) } else { self.node(k) });
                    }
                    at = self.dom.n(k).parent.filter(|&p| self.dom.n(p).is_element());
                }
                if n == "matches" { Value::Bool(false) } else { Value::Null }
            }
            "contains" => Value::Bool(self.node_id(&first).is_some_and(|k| self.dom.contains(id, k))),
            "click" => {
                self.click(id)?;
                Value::Undef
            }
            "focus" | "blur" => {
                self.set_focus(if n == "focus" { Some(id) } else { None })?;
                Value::Undef
            }
            "scrollIntoView" => {
                self.web.scroll = Some(Scroll::To(id));
                Value::Undef
            }
            "getBoundingClientRect" => {
                let r = self.web.rects.get(&id).copied().unwrap_or([0.0; 4]);
                let o = self.plain();
                for (k, v) in [("x", r[0]), ("y", r[1]), ("left", r[0]), ("top", r[1]), ("width", r[2]), ("height", r[3]), ("right", r[0] + r[2]), ("bottom", r[1] + r[3])] {
                    self.put(&o, k, Value::Num(v as f64));
                }
                Value::Obj(o)
            }
            _ => Value::Undef,
        })
    }

    // ---------- events ----------

    pub fn event(&mut self, kind: &str, bubbles: bool) -> Value {
        let p = self.proto("Event");
        let o = self.obj(Kind::Event(false, false, false), p);
        let t = self.str(kind);
        let mut props = o.props.borrow_mut();
        props.set(a::TYPE, t);
        props.set(a::BUBBLES, Value::Bool(bubbles));
        props.set(a::TARGET, Value::Null);
        drop(props);
        Value::Obj(o)
    }

    fn event_state(&self, e: &Value) -> (bool, bool, bool) {
        match e {
            Value::Obj(o) => match &*o.kind.borrow() {
                Kind::Event(a, b, c) => (*a, *b, *c),
                _ => (false, false, false),
            },
            _ => (false, false, false),
        }
    }

    /// Runs the listeners from `target` outwards. False when one called preventDefault.
    /// An error in a listener becomes a notice and the others still run, as in a browser.
    pub fn fire(&mut self, target: Id, e: &Value, bubbles: bool) -> R<bool> {
        self.tick()?;
        let kind_v = self.get(e, a::TYPE)?;
        let kind = self.to_str(&kind_v)?;
        let t = if target == WINDOW { Value::Obj(self.global.clone()) } else { self.node(target) };
        self.set(e, a::TARGET, t)?;
        let mut path = vec![target];
        if bubbles {
            let mut p = self.dom.n(target).parent;
            while let Some(q) = p {
                path.push(q);
                p = self.dom.n(q).parent;
            }
            if path.last() == Some(&DOC) {
                path.push(WINDOW);
            }
        }
        for n in path {
            let funcs: Vec<(Value, bool)> = self.dom.n(n).listeners.iter().filter(|l| l.kind == **kind).map(|l| (l.func.clone(), l.prop)).collect();
            let mut funcs = funcs;
            let on = format!("on{kind}");
            if n == WINDOW {
                let k = self.atoms.get(&on);
                let f = self.global.props.borrow().get(k).cloned();
                funcs.extend(f.filter(|f| self.callable(f)).map(|f| (f, true)));
            } else if !funcs.iter().any(|f| f.1) {
                if let Some(src) = self.attr(n, &on) {
                    match self.handler(&src) {
                        Ok(f) => funcs.push((f, true)),
                        Err(e) => self.notice(e)?,
                    }
                }
            }
            if funcs.is_empty() {
                continue;
            }
            let this = if n == WINDOW { Value::Obj(self.global.clone()) } else { self.node(n) };
            self.set(e, a::CURRENT_TARGET, this.clone())?;
            if self.dom.n(n).listeners.iter().any(|l| l.once && l.kind == **kind) {
                let gone: Vec<Listener> = self.dom.m(n).listeners.extract_if(.., |l| l.once && l.kind == **kind).collect();
                drop(gone);
            }
            for (f, prop) in funcs {
                match self.call(&f, this.clone(), vec![e.clone()]) {
                    Ok(Value::Bool(false)) if prop => {
                        self.builtin(Group::Event, "preventDefault", e, &[])?;
                    }
                    Ok(_) => {}
                    Err(e) => self.notice(e)?,
                }
                if self.event_state(e).2 {
                    break;
                }
            }
            if self.event_state(e).1 {
                break;
            }
        }
        Ok(!self.event_state(e).0)
    }

    /// False when the script took the key for itself.
    pub fn fire_key(&mut self, target: Id, kind: &str, key: &str, ctrl: bool) -> R<bool> {
        let e = self.event(kind, true);
        if let Value::Obj(o) = &e {
            let k = self.str(key);
            o.props.borrow_mut().set(a::KEY, k);
            self.put(o, "ctrlKey", Value::Bool(ctrl));
            let code = match key {
                " " => "Space".to_string(),
                k if k.len() == 1 && k.as_bytes()[0].is_ascii_alphabetic() => format!("Key{}", k.to_ascii_uppercase()),
                k if k.len() == 1 && k.as_bytes()[0].is_ascii_digit() => format!("Digit{k}"),
                k => k.to_string(),
            };
            let code = self.str(code);
            self.put(o, "code", code);
        }
        self.fire(target, &e, true)
    }

    pub fn fire_named(&mut self, target: Id, kind: &str, bubbles: bool) -> R<bool> {
        let e = self.event(kind, bubbles);
        self.fire(target, &e, bubbles)
    }

    /// Script errors are shown and forgotten; limits still end everything.
    pub fn notice(&mut self, e: Ab) -> R<()> {
        if let Ab::Stop(_) = e {
            return Err(e);
        }
        let s = self.describe(e);
        if self.web.notices.len() < 5 {
            self.web.notices.push(format!("script error: {s}"));
        }
        Ok(())
    }

    /// The text of an `onclick="..."` attribute as a function.
    fn handler(&mut self, src: &str) -> R {
        let code = format!("(function (event) {{{src}\n}})");
        match parse(&code, &mut self.atoms) {
            Ok(f) => match f.body.body.first() {
                Some(Stmt::Expr(Expr::Func(f))) => Ok(self.global_closure(f)),
                _ => self.fail("SyntaxError", "bad event handler"),
            },
            Err(e) => self.fail("SyntaxError", e),
        }
    }

    pub fn set_focus(&mut self, to: Option<Id>) -> R<()> {
        let to = to.filter(|&n| matches!(&*self.dom.n(n).tag, "input" | "textarea" | "select" | "button" | "a") || self.dom.n(n).attr("tabindex").is_some());
        if to == self.web.focus {
            return Ok(());
        }
        let old = std::mem::replace(&mut self.web.focus, to);
        self.dom.version += 1;
        if let Some(o) = old {
            self.fire_named(o, "blur", false)?;
            self.fire_named(o, "focusout", true)?;
        }
        if let Some(n) = to {
            self.fire_named(n, "focus", false)?;
            self.fire_named(n, "focusin", true)?;
        }
        Ok(())
    }

    /// A click with everything a browser does afterwards. Gives the address of a link to
    /// somewhere else; only the caller knows whether a person clicked.
    pub fn click(&mut self, id: Id) -> R<Option<String>> {
        self.tick()?;
        let tag = self.dom.n(id).tag.clone();
        if self.dom.n(id).attr("disabled").is_some() && matches!(&*tag, "button" | "input" | "select" | "textarea") {
            return Ok(None);
        }
        let kind = self.attr(id, "type").unwrap_or_default();
        let box_like = &*tag == "input" && matches!(&*kind, "checkbox" | "radio");
        let was = self.dom.checked(id);
        // a radio can only be put back by checking the one that was on
        let mates: Vec<(Id, Option<bool>)> = if box_like { self.dom.all(DOC).into_iter().filter(|&n| self.dom.n(n).attr("type") == Some("radio")).map(|n| (n, self.dom.n(n).checked)).collect() } else { vec![] };
        if box_like {
            self.dom.set_checked(id, kind == "radio" || !was);
        }
        let go = self.fire_named(id, "click", true)?;
        if !go {
            if box_like {
                self.dom.m(id).checked = Some(was);
                mates.into_iter().for_each(|(n, c)| self.dom.m(n).checked = c);
            }
            return Ok(None);
        }
        if box_like {
            if self.dom.checked(id) != was {
                self.fire_named(id, "input", true)?;
                self.fire_named(id, "change", true)?;
            }
            return Ok(None);
        }
        // the nearest element that does something by itself
        let mut at = Some(id);
        while let Some(n) = at {
            let tag = self.dom.n(n).tag.clone();
            match &*tag {
                "a" => {
                    let Some(h) = self.attr(n, "href") else { return Ok(None) };
                    if let Some(f) = h.strip_prefix('#') {
                        let same = self.web.hash.trim_start_matches('#') == f;
                        self.go(f);
                        if same {
                            self.web.scroll = self.dom.by_id(f).map(Scroll::To).or(Some(Scroll::Top(0.0)).filter(|_| f.is_empty()));
                        }
                        return Ok(None);
                    }
                    return Ok(Some(h));
                }
                "label" => {
                    let to = match self.attr(n, "for") {
                        Some(f) => self.dom.by_id(&f),
                        None => self.dom.all(n).into_iter().find(|&k| matches!(&*self.dom.n(k).tag, "input" | "select" | "textarea" | "button")),
                    };
                    if let Some(t) = to.filter(|&t| t != id && !self.dom.contains(t, id)) {
                        let text = matches!(&*self.dom.n(t).tag, "textarea" | "select") || !matches!(self.dom.n(t).attr("type"), Some("checkbox" | "radio"));
                        if text && &*self.dom.n(t).tag != "button" {
                            self.set_focus(Some(t))?;
                        }
                        return self.click(t);
                    }
                    return Ok(None);
                }
                "summary" => {
                    if let Some(d) = self.dom.n(n).parent.filter(|&p| &*self.dom.n(p).tag == "details") {
                        if self.attr(d, "open").is_some() { self.dom.del_attr(d, "open") } else { self.dom.set_attr(d, "open", "") }
                        self.fire_named(d, "toggle", false)?;
                    }
                    return Ok(None);
                }
                "button" | "input" => {
                    let t = self.attr(n, "type").unwrap_or_default();
                    let submit = t == "submit" || (&*tag == "button" && t.is_empty());
                    let mut p = self.dom.n(n).parent;
                    while let Some(q) = p.filter(|&q| &*self.dom.n(q).tag != "form") {
                        p = self.dom.n(q).parent;
                    }
                    if let (Some(f), true) = (p, submit) {
                        self.fire_named(f, "submit", true)?;
                    }
                    return Ok(None);
                }
                _ => {}
            }
            at = self.dom.n(n).parent;
        }
        Ok(None)
    }

    /// Runs the timers whose time has come.
    pub fn run_timers(&mut self) -> R<()> {
        let now = Instant::now();
        let mut due: Vec<(Instant, u32)> = self.web.timers.iter().filter(|t| t.due <= now).map(|t| (t.due, t.id)).collect();
        due.sort();
        for (_, id) in due {
            // an earlier one may have cancelled it
            let Some(i) = self.web.timers.iter().position(|t| t.id == id) else { continue };
            let t = &mut self.web.timers[i];
            let (f, mut args) = (t.func.clone(), t.args.clone());
            if t.frame {
                args = vec![Value::Num(super::builtins::now_ms())];
            }
            match t.every {
                Some(e) => t.due = now + e,
                None => drop(self.web.timers.remove(i)),
            }
            if let Err(e) = self.call(&f, Value::Undef, args) {
                self.notice(e)?;
            }
        }
        Ok(())
    }

    /// For `x in window`, used by the tests that prove what scripts cannot reach.
    #[cfg(test)]
    pub fn has_global(&mut self, name: &str) -> bool {
        let k = self.atoms.get(name);
        let g = Value::Obj(self.global.clone());
        !matches!(self.lookup(&g, k), Ok(Found::Nothing))
    }
}
