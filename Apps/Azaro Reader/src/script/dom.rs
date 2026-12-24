//! The element tree of a page with scripts: HTML in and out, selectors, and the CSS cascade.
//! Nodes live in one table and point at each other by number.

use super::interp::{ObjRef, Value};
use crate::html::decode_entities;
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

pub type Id = u32;
pub const DOC: Id = 0;
/// listeners on `window` hang on this node, which is never part of the tree
pub const WINDOW: Id = 1;

/// Walks that recurse stop this deep, so a script cannot run us out of stack.
pub const MAX_DEPTH: usize = 200;
/// Width of the page in CSS pixels, what `@media` sees (855 pt at 0.75 pt a pixel).
pub const VIEW_W: f32 = 1140.0;

pub struct Listener {
    pub kind: String,
    pub func: Value,
    pub once: bool,
    /// set through `el.onclick = f`, replaced by the next such assignment
    pub prop: bool,
}

#[derive(Default)]
pub struct Node {
    /// lower case tag, "#text", "#document", "#fragment"; empty when the slot is free
    pub tag: Rc<str>,
    pub text: String,
    pub attrs: Vec<(Rc<str>, String)>,
    pub parent: Option<Id>,
    pub kids: Vec<Id>,
    /// what was typed or set by a script; None means the attribute still counts
    pub value: Option<String>,
    pub checked: Option<bool>,
    pub listeners: Vec<Listener>,
    pub wrapper: Option<ObjRef>,
    pub mark: u32,
}

impl Node {
    pub fn is_text(&self) -> bool {
        &*self.tag == "#text"
    }
    pub fn is_element(&self) -> bool {
        !self.tag.is_empty() && !self.tag.starts_with('#')
    }
    pub fn attr(&self, k: &str) -> Option<&str> {
        self.attrs.iter().find(|a| &*a.0 == k).map(|a| a.1.as_str())
    }
    pub fn has_class(&self, c: &str) -> bool {
        self.attr("class").is_some_and(|v| v.split_whitespace().any(|x| x == c))
    }
}

pub struct Dom {
    pub nodes: Vec<Node>,
    free: Vec<Id>,
    names: HashSet<Rc<str>>,
    /// goes up with every change, so the page is laid out again only when needed
    pub version: u64,
    pub css: Css,
    /// a checksum of the style sheets `css` was read from
    css_seen: u64,
}

pub fn is_void(tag: &str) -> bool {
    matches!(tag, "br" | "hr" | "img" | "input" | "meta" | "link" | "area" | "base" | "col" | "embed" | "param" | "source" | "track" | "wbr")
}

fn closes_p(tag: &str) -> bool {
    matches!(
        tag,
        "p" | "div" | "ul" | "ol" | "dl" | "table" | "pre" | "blockquote" | "section" | "article" | "aside" | "header" | "footer" | "main" | "nav"
            | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "hr" | "form" | "figure" | "details" | "fieldset"
    )
}

pub fn escape(s: &str, attr: bool, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' if !attr => out.push_str("&lt;"),
            '>' if !attr => out.push_str("&gt;"),
            '"' if attr => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}

impl Dom {
    pub fn new() -> Dom {
        let mut d = Dom { nodes: Vec::new(), free: Vec::new(), names: HashSet::new(), version: 0, css: Css::default(), css_seen: 0 };
        d.create("#document");
        d.create("#window");
        d
    }

    /// The tree of a whole file, always with html, head and body.
    pub fn from_html(src: &str) -> Dom {
        let mut d = Dom::new();
        let html = d.create("html");
        let head = d.create("head");
        let body = d.create("body");
        d.append(DOC, html);
        d.append(html, head);
        d.append(html, body);
        d.parse_into(body, src, true);
        d.refresh_css();
        d
    }

    /// Reads the style elements again when a script added or changed one.
    pub fn refresh_css(&mut self) {
        let css: String = self.all(DOC).into_iter().filter(|&n| &*self.n(n).tag == "style").map(|n| self.text_content(n) + "\n").collect();
        let mut h = DefaultHasher::new();
        css.hash(&mut h);
        if h.finish() != self.css_seen {
            self.css_seen = h.finish();
            self.css = Css::parse(&css);
            self.version += 1;
        }
    }

    fn name(&mut self, s: &str) -> Rc<str> {
        if let Some(r) = self.names.get(s) {
            return r.clone();
        }
        let r: Rc<str> = s.into();
        self.names.insert(r.clone());
        r
    }

    pub fn n(&self, id: Id) -> &Node {
        &self.nodes[id as usize]
    }
    pub fn m(&mut self, id: Id) -> &mut Node {
        self.version += 1;
        &mut self.nodes[id as usize]
    }

    pub fn create(&mut self, tag: &str) -> Id {
        let tag = self.name(tag);
        let node = Node { tag, ..Default::default() };
        match self.free.pop() {
            Some(i) => {
                self.nodes[i as usize] = node;
                i
            }
            None => {
                self.nodes.push(node);
                self.nodes.len() as Id - 1
            }
        }
    }

    pub fn text_node(&mut self, s: &str) -> Id {
        let id = self.create("#text");
        self.nodes[id as usize].text = s.to_string();
        id
    }

    /// Frees every node whose mark is not `live`.
    pub fn sweep(&mut self, live: u32) -> Vec<Node> {
        let dead = self.nodes.iter_mut().filter(|n| n.mark != live && !n.tag.is_empty()).map(std::mem::take).collect();
        // numbers of living nodes cannot change, so only empty slots at the end go away
        while self.nodes.last().is_some_and(|n| n.tag.is_empty()) {
            self.nodes.pop();
        }
        if self.nodes.capacity() > self.nodes.len() * 2 {
            self.nodes.shrink_to_fit();
        }
        self.free = (0..self.nodes.len()).rev().filter(|&i| self.nodes[i].tag.is_empty()).map(|i| i as Id).collect();
        dead
    }

    pub fn find_tag(&self, tag: &str) -> Option<Id> {
        self.all(DOC).into_iter().find(|&n| &*self.n(n).tag == tag)
    }
    pub fn by_id(&self, id: &str) -> Option<Id> {
        self.all(DOC).into_iter().find(|&n| self.n(n).attr("id") == Some(id))
    }

    /// Every node below `root` in document order, without `root`.
    pub fn all(&self, root: Id) -> Vec<Id> {
        let mut out = Vec::new();
        let mut stack: Vec<Id> = self.n(root).kids.iter().rev().copied().collect();
        while let Some(i) = stack.pop() {
            out.push(i);
            stack.extend(self.n(i).kids.iter().rev());
        }
        out
    }

    pub fn contains(&self, root: Id, mut n: Id) -> bool {
        loop {
            if n == root {
                return true;
            }
            match self.n(n).parent {
                Some(p) => n = p,
                None => return false,
            }
        }
    }

    // ---------- changes ----------

    pub fn detach(&mut self, n: Id) {
        if let Some(p) = self.m(n).parent.take() {
            self.m(p).kids.retain(|&k| k != n);
        }
    }

    pub fn append(&mut self, parent: Id, n: Id) -> bool {
        self.insert(parent, n, None)
    }

    /// Puts `n` before `before`, or last. A fragment hands over its children.
    /// False when that would make a loop.
    pub fn insert(&mut self, parent: Id, n: Id, before: Option<Id>) -> bool {
        if &*self.n(n).tag == "#fragment" {
            let kids = std::mem::take(&mut self.m(n).kids);
            for k in kids {
                self.nodes[k as usize].parent = None;
                if !self.insert(parent, k, before) {
                    return false;
                }
            }
            return true;
        }
        if self.contains(n, parent) {
            return false;
        }
        if before == Some(n) {
            return true;
        }
        self.detach(n);
        let at = before.and_then(|b| self.n(parent).kids.iter().position(|&k| k == b));
        let kids = &mut self.m(parent).kids;
        match at {
            Some(i) => kids.insert(i, n),
            None => kids.push(n),
        }
        self.m(n).parent = Some(parent);
        true
    }

    pub fn clear(&mut self, n: Id) {
        for k in std::mem::take(&mut self.m(n).kids) {
            self.m(k).parent = None;
        }
    }

    pub fn set_attr(&mut self, n: Id, k: &str, v: &str) {
        let k = self.name(&k.to_ascii_lowercase());
        let node = self.m(n);
        match node.attrs.iter_mut().find(|a| a.0 == k) {
            Some(a) => a.1 = v.to_string(),
            None => node.attrs.push((k, v.to_string())),
        }
    }
    pub fn del_attr(&mut self, n: Id, k: &str) {
        self.m(n).attrs.retain(|a| !a.0.eq_ignore_ascii_case(k));
    }

    pub fn clone_node(&mut self, n: Id, deep: bool, depth: usize) -> Id {
        let src = self.n(n);
        let (tag, text, attrs, value, checked, kids) = (src.tag.clone(), src.text.clone(), src.attrs.clone(), src.value.clone(), src.checked, src.kids.clone());
        let c = self.create(&tag);
        *self.m(c) = Node { tag, text, attrs, value, checked, ..Default::default() };
        if deep && depth < MAX_DEPTH {
            for k in kids {
                let k = self.clone_node(k, true, depth + 1);
                self.append(c, k);
            }
        }
        c
    }

    // ---------- reading ----------

    pub fn text_content(&self, n: Id) -> String {
        if self.n(n).is_text() {
            return self.n(n).text.clone();
        }
        self.all(n).into_iter().filter(|&k| self.n(k).is_text()).map(|k| self.n(k).text.as_str()).collect()
    }

    pub fn html(&self, n: Id, outer: bool) -> String {
        let mut s = String::new();
        if outer {
            self.write(n, &mut s, 0);
        } else {
            self.n(n).kids.iter().for_each(|&k| self.write(k, &mut s, 0));
        }
        s
    }

    fn write(&self, id: Id, out: &mut String, depth: usize) {
        let n = self.n(id);
        if n.is_text() {
            let raw = n.parent.is_some_and(|p| matches!(&*self.n(p).tag, "script" | "style"));
            return if raw { out.push_str(&n.text) } else { escape(&n.text, false, out) };
        }
        if n.is_element() {
            out.push('<');
            out.push_str(&n.tag);
            for (k, v) in &n.attrs {
                out.push(' ');
                out.push_str(k);
                out.push_str("=\"");
                escape(v, true, out);
                out.push('"');
            }
            out.push('>');
        }
        if depth < MAX_DEPTH {
            n.kids.iter().for_each(|&k| self.write(k, out, depth + 1));
        }
        if n.is_element() && !is_void(&n.tag) {
            out.push_str("</");
            out.push_str(&n.tag);
            out.push('>');
        }
    }

    /// The value a form control has now.
    pub fn value(&self, id: Id) -> String {
        let n = self.n(id);
        match &*n.tag {
            "select" => {
                let opts = self.options(id);
                self.selected(id).and_then(|i| opts.get(i)).map(|&o| self.value(o)).unwrap_or_default()
            }
            "option" => n.attr("value").map(str::to_string).unwrap_or_else(|| self.text_content(id).split_whitespace().collect::<Vec<_>>().join(" ")),
            "textarea" => n.value.clone().unwrap_or_else(|| self.text_content(id)),
            "input" => {
                let raw = n.value.clone().or_else(|| n.attr("value").map(str::to_string));
                match n.attr("type").unwrap_or("text") {
                    "range" => {
                        let (lo, hi, step) = self.range(id);
                        let v = raw.and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or((lo + hi) / 2.0);
                        super::num_str(snap(v, lo, hi, step))
                    }
                    "checkbox" | "radio" => raw.unwrap_or_else(|| "on".into()),
                    _ => raw.unwrap_or_default(),
                }
            }
            _ => n.value.clone().or_else(|| n.attr("value").map(str::to_string)).unwrap_or_default(),
        }
    }

    pub fn range(&self, id: Id) -> (f64, f64, f64) {
        let num = |k: &str, d: f64| self.n(id).attr(k).and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite()).unwrap_or(d);
        let lo = num("min", 0.0);
        (lo, num("max", 100.0).max(lo), num("step", 1.0).max(0.0))
    }

    pub fn checked(&self, id: Id) -> bool {
        let n = self.n(id);
        n.checked.unwrap_or_else(|| n.attr("checked").is_some())
    }

    /// Checking a radio button clears the others with its name.
    pub fn set_checked(&mut self, id: Id, on: bool) {
        if on && self.n(id).attr("type") == Some("radio") {
            if let Some(name) = self.n(id).attr("name").map(str::to_string) {
                let mut top = id;
                while let Some(p) = self.n(top).parent {
                    top = p;
                }
                for o in self.all(top) {
                    if self.n(o).attr("type") == Some("radio") && self.n(o).attr("name") == Some(&name) {
                        self.m(o).checked = Some(false);
                    }
                }
            }
        }
        self.m(id).checked = Some(on);
    }

    pub fn options(&self, select: Id) -> Vec<Id> {
        self.all(select).into_iter().filter(|&o| &*self.n(o).tag == "option").collect()
    }

    pub fn selected(&self, select: Id) -> Option<usize> {
        let opts = self.options(select);
        opts.iter()
            .rposition(|&o| self.n(o).checked == Some(true))
            .or_else(|| opts.iter().rposition(|&o| self.n(o).checked.is_none() && self.n(o).attr("selected").is_some()))
            .or(if opts.is_empty() || opts.iter().any(|&o| self.n(o).checked.is_some()) { None } else { Some(0) })
    }

    pub fn select(&mut self, select: Id, index: Option<usize>) {
        for (i, o) in self.options(select).into_iter().enumerate() {
            self.m(o).checked = Some(Some(i) == index);
        }
    }

    // ---------- HTML in ----------

    /// Parses `src` as children of `root`. `whole` is a full file: html, head and body already exist.
    pub fn parse_into(&mut self, root: Id, src: &str, whole: bool) {
        let mut stack = vec![root];
        let head = if whole { self.find_tag("head") } else { None };
        let mut i = 0;
        while i < src.len() {
            let top = *stack.last().unwrap_or(&root);
            let rest = &src[i..];
            let Some(tag_src) = rest.strip_prefix('<') else {
                let end = rest.find('<').unwrap_or(rest.len());
                self.add_text(top, &decode_entities(&rest[..end]), whole && top == root);
                i += end;
                continue;
            };
            if rest.starts_with("<!--") {
                i += rest[4..].find("-->").map_or(rest.len(), |p| p + 7);
                continue;
            }
            if rest.starts_with("<!") || rest.starts_with("<?") {
                i += rest.find('>').map_or(rest.len(), |p| p + 1);
                continue;
            }
            if !tag_src.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/') {
                self.add_text(top, "<", false);
                i += 1;
                continue;
            }
            let Some(end) = crate::html::find_tag_end(tag_src) else { break };
            let raw = &tag_src[..end];
            i += end + 2;
            if let Some(name) = raw.strip_prefix('/') {
                let name = name.trim().to_ascii_lowercase();
                if let Some(p) = stack.iter().rposition(|&s| *self.n(s).tag == *name).filter(|&p| p > 0) {
                    stack.truncate(p);
                }
                continue;
            }
            let self_close = raw.ends_with('/');
            let raw = raw.trim_end_matches('/');
            let split = raw.find(|c: char| c.is_whitespace()).unwrap_or(raw.len());
            let name = raw[..split].to_ascii_lowercase();
            if whole && matches!(&*name, "html" | "head" | "body") {
                if let Some(n) = self.find_tag(&name) {
                    self.read_attrs(n, &raw[split..]);
                }
                continue;
            }
            self.auto_close(&mut stack, &name);
            let mut parent = *stack.last().unwrap_or(&root);
            if let Some(h) = head.filter(|_| parent == root && matches!(&*name, "title" | "style" | "meta" | "link")) {
                parent = h;
            }
            let id = self.create(&name);
            self.read_attrs(id, &raw[split..]);
            self.append(parent, id);
            if matches!(&*name, "script" | "style" | "textarea" | "title") && !self_close {
                let close = format!("</{name}");
                let body = &src[i..];
                let end = crate::html::find_ci(body, &close).unwrap_or(body.len());
                let text = &body[..end];
                let text = if matches!(&*name, "script" | "style") { text.to_string() } else { decode_entities(text) };
                if !text.is_empty() {
                    let t = self.text_node(text.strip_prefix('\n').filter(|_| &*name == "textarea").unwrap_or(&text));
                    self.append(id, t);
                }
                i += end;
                i += src[i..].find('>').map_or(src.len() - i, |p| p + 1);
                continue;
            }
            if !self_close && !is_void(&name) && stack.len() < MAX_DEPTH {
                stack.push(id);
            }
        }
    }

    fn add_text(&mut self, parent: Id, s: &str, skip_blank: bool) {
        if s.is_empty() || (skip_blank && s.trim().is_empty()) {
            return;
        }
        if let Some(&l) = self.n(parent).kids.last().filter(|&&l| self.n(l).is_text()) {
            self.m(l).text.push_str(s);
            return;
        }
        let t = self.text_node(s);
        self.append(parent, t);
    }

    fn read_attrs(&mut self, id: Id, mut s: &str) {
        loop {
            s = s.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
            if s.is_empty() {
                return;
            }
            let end = s.char_indices().skip(1).find(|&(_, c)| c.is_whitespace() || c == '=' || c == '/').map_or(s.len(), |p| p.0);
            let key = s[..end].to_ascii_lowercase();
            s = s[end..].trim_start();
            let mut val = String::new();
            if let Some(r) = s.strip_prefix('=') {
                let r = r.trim_start();
                let q = r.chars().next().filter(|&c| c == '"' || c == '\'');
                let (v, after) = match q {
                    Some(q) => {
                        let e = r[1..].find(q).map_or(r.len(), |p| p + 1);
                        (&r[1..e], r.get(e + 1..).unwrap_or(""))
                    }
                    None => r.split_at(r.find(|c: char| c.is_whitespace()).unwrap_or(r.len())),
                };
                val = decode_entities(v);
                s = after;
            }
            if self.n(id).attr(&key).is_none() {
                self.set_attr(id, &key, &val);
            }
        }
    }

    /// Ends elements whose closing tag may be left out, such as `<li>` before the next `<li>`.
    fn auto_close(&self, stack: &mut Vec<Id>, tag: &str) {
        let (ends, stop): (&[&str], &[&str]) = match tag {
            "li" => (&["li"], &["ul", "ol"]),
            "td" | "th" => (&["td", "th"], &["tr", "table"]),
            "tr" => (&["tr", "td", "th"], &["table"]),
            "tbody" | "thead" | "tfoot" => (&["tbody", "thead", "tfoot", "tr", "td", "th"], &["table"]),
            "option" | "optgroup" => (&["option"], &["select"]),
            "dt" | "dd" => (&["dt", "dd"], &["dl"]),
            t if closes_p(t) => (&["p"], &["div", "td", "th", "li", "section", "article", "button", "label", "svg", "table", "blockquote"]),
            _ => return,
        };
        for i in (1..stack.len()).rev() {
            let t = &*self.n(stack[i]).tag;
            if ends.contains(&t) {
                // close the outermost of the group, so a new row also ends the open cell
                let mut k = i;
                while k > 1 && ends.contains(&&*self.n(stack[k - 1]).tag) {
                    k -= 1;
                }
                stack.truncate(k);
                return;
            }
            if stop.contains(&t) {
                return;
            }
        }
    }

    // ---------- selectors ----------

    pub fn query(&self, root: Id, sel: &str, first: bool) -> Result<Vec<Id>, String> {
        let sels = parse_selectors(sel)?;
        let mut out = Vec::new();
        for n in self.all(root) {
            if self.n(n).is_element() && sels.iter().any(|s| s.pseudo.is_none() && self.matches(n, s)) {
                out.push(n);
                if first {
                    break;
                }
            }
        }
        Ok(out)
    }

    pub fn matches(&self, n: Id, s: &Selector) -> bool {
        self.match_at(n, &s.parts, &mut 2000)
    }

    fn match_at(&self, n: Id, parts: &[(Comb, Compound)], budget: &mut u32) -> bool {
        // many nested "a b c" parts can try an explosive number of ancestors
        if *budget == 0 {
            return false;
        }
        *budget -= 1;
        let Some(((comb, last), rest)) = parts.split_last() else { return true };
        if !self.match_one(n, last) {
            return false;
        }
        if rest.is_empty() {
            return true;
        }
        let parent = self.n(n).parent.filter(|&p| self.n(p).is_element());
        match comb {
            Comb::Child => parent.is_some_and(|p| self.match_at(p, rest, budget)),
            Comb::Descendant => {
                let mut p = parent;
                while let Some(q) = p {
                    if self.match_at(q, rest, budget) {
                        return true;
                    }
                    p = self.n(q).parent.filter(|&x| self.n(x).is_element());
                }
                false
            }
            Comb::Next => self.sibling(n, -1).is_some_and(|p| self.match_at(p, rest, budget)),
            Comb::Later => {
                let mut p = self.sibling(n, -1);
                while let Some(q) = p {
                    if self.match_at(q, rest, budget) {
                        return true;
                    }
                    p = self.sibling(q, -1);
                }
                false
            }
        }
    }

    pub fn elements(&self, n: Id) -> Vec<Id> {
        self.n(n).kids.iter().copied().filter(|&k| self.n(k).is_element()).collect()
    }

    pub fn sibling(&self, n: Id, dir: isize) -> Option<Id> {
        let sibs = self.elements(self.n(n).parent?);
        let i = sibs.iter().position(|&k| k == n)?;
        sibs.get(i.checked_add_signed(dir)?).copied()
    }

    fn match_one(&self, id: Id, c: &Compound) -> bool {
        let n = self.n(id);
        c.tag.as_ref().is_none_or(|t| **t == *n.tag)
            && c.classes.iter().all(|k| n.has_class(k))
            && c.id.as_ref().is_none_or(|i| n.attr("id") == Some(i))
            && c.attrs.iter().all(|(k, op, v)| {
                n.attr(k).is_some_and(|x| match op {
                    b'=' => x == v,
                    b'~' => x.split_whitespace().any(|w| w == v),
                    b'^' => !v.is_empty() && x.starts_with(v.as_str()),
                    b'$' => !v.is_empty() && x.ends_with(v.as_str()),
                    b'*' => !v.is_empty() && x.contains(v.as_str()),
                    b'|' => x == v || x.strip_prefix(v.as_str()).is_some_and(|r| r.starts_with('-')),
                    _ => true,
                })
            })
            && c.pseudos.iter().all(|p| match p {
                Pseudo::Nth(a, b, last) => {
                    let Some(p) = n.parent else { return false };
                    let sibs = self.elements(p);
                    let Some(i) = sibs.iter().position(|&k| k == id) else { return false };
                    let k = if *last { sibs.len() - i } else { i + 1 } as i64;
                    if *a == 0 { k == *b } else { (k - b) % a == 0 && (k - b) / a >= 0 }
                }
                Pseudo::Not(list) => !list.iter().any(|s| self.matches(id, s)),
                Pseudo::Is(list) => list.iter().any(|s| self.matches(id, s)),
                Pseudo::Checked => self.checked(id),
                Pseudo::Disabled(on) => n.attr("disabled").is_some() == *on,
                Pseudo::Root => &*n.tag == "html",
                Pseudo::Empty => n.kids.is_empty(),
                Pseudo::Never => false,
            })
    }

    /// The declarations that apply to `n`, weakest first, then its own style attribute.
    /// `pseudo` asks for `::before` or `::after` instead.
    pub fn cascade<'a>(&'a self, n: Id, pseudo: Option<bool>) -> Vec<(&'a str, &'a str)> {
        let mut hits: Vec<(bool, u32, usize, &Decls)> = Vec::new();
        for (i, r) in self.css.rules.iter().enumerate() {
            if r.sel.pseudo == pseudo && self.matches(n, &r.sel) {
                hits.push((false, r.sel.spec, i, &r.decls));
                if r.decls.iter().any(|d| d.2) {
                    hits.push((true, r.sel.spec, i, &r.decls));
                }
            }
        }
        hits.sort_by_key(|h| (h.0, h.1, h.2));
        let inline = if pseudo.is_none() { self.n(n).attr("style").unwrap_or("") } else { "" };
        let mut out = Vec::new();
        for h in hits.iter().filter(|h| !h.0) {
            out.extend(h.3.iter().filter(|d| !d.2).map(|d| (d.0.as_str(), d.1.as_str())));
        }
        out.extend(split_decls(inline).filter_map(|d| d.split_once(':')).map(|(k, v)| (k.trim(), v.trim().trim_end_matches("!important"))));
        for h in hits.iter().filter(|h| h.0) {
            out.extend(h.3.iter().filter(|d| d.2).map(|d| (d.0.as_str(), d.1.as_str())));
        }
        out
    }
}

pub fn snap(v: f64, lo: f64, hi: f64, step: f64) -> f64 {
    let v = v.clamp(lo, hi);
    if step <= 0.0 {
        return v;
    }
    let k = ((v - lo) / step).round();
    let v = if lo + k * step > hi + 1e-9 { lo + (k - 1.0) * step } else { lo + k * step };
    // 0.30000000000000004 reads as 0.3
    (v * 1e10).round() / 1e10
}

// ---------- CSS ----------

type Decls = Vec<(String, String, bool)>;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Comb { Descendant, Child, Next, Later }

#[derive(Default, Debug)]
pub struct Compound {
    tag: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
    attrs: Vec<(String, u8, String)>,
    pseudos: Vec<Pseudo>,
}

#[derive(Debug)]
enum Pseudo {
    /// an + b, counted from the end
    Nth(i64, i64, bool),
    Not(Vec<Selector>),
    Is(Vec<Selector>),
    Checked,
    Disabled(bool),
    Root,
    Empty,
    /// hover, focus and the like: a page on paper has no such state
    Never,
}

#[derive(Debug)]
pub struct Selector {
    /// each part with how it relates to the one before it
    parts: Vec<(Comb, Compound)>,
    spec: u32,
    /// Some(true) for ::before, Some(false) for ::after
    pseudo: Option<bool>,
}

struct Rule {
    sel: Selector,
    decls: Rc<Decls>,
}

#[derive(Default)]
pub struct Css {
    rules: Vec<Rule>,
    /// custom properties of :root, html and body
    pub vars: Vec<(String, String)>,
}

/// Splits at `;` outside quotes and brackets.
fn split_decls(s: &str) -> impl Iterator<Item = &str> {
    split_top(s, b';')
}

pub fn split_top(s: &str, sep: u8) -> impl Iterator<Item = &str> {
    let mut rest = Some(s);
    std::iter::from_fn(move || {
        let s = rest?;
        let (mut depth, mut quote) = (0i32, 0u8);
        for (i, &c) in s.as_bytes().iter().enumerate() {
            match c {
                _ if quote != 0 => {
                    if c == quote {
                        quote = 0;
                    }
                }
                b'"' | b'\'' => quote = c,
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth -= 1,
                _ if c == sep && depth <= 0 => {
                    rest = Some(&s[i + 1..]);
                    return Some(&s[..i]);
                }
                _ => {}
            }
        }
        rest = None;
        Some(s)
    })
}

/// Where the block opened just before `s` closes.
fn block_end(s: &str) -> usize {
    let (mut depth, mut quote) = (1, 0u8);
    for (i, &c) in s.as_bytes().iter().enumerate() {
        match c {
            _ if quote != 0 => {
                if c == quote || c == b'\n' {
                    quote = 0;
                }
            }
            b'"' | b'\'' => quote = c,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
            }
            _ => {}
        }
    }
    s.len()
}

pub fn media_applies(q: &str) -> bool {
    let q = q.to_ascii_lowercase();
    split_top(&q, b',').any(|q| {
        !q.contains("print")
            && !q.contains("not ")
            && q.split('(').skip(1).all(|f| {
                let f = f.split(')').next().unwrap_or("");
                let Some((k, v)) = f.split_once(':') else { return false };
                let v = v.trim();
                let px = v.strip_suffix("px").and_then(|n| n.trim().parse::<f32>().ok()).or_else(|| v.strip_suffix("em").and_then(|n| n.trim_end_matches('r').trim().parse::<f32>().ok()).map(|n| n * 16.0));
                match (k.trim(), px) {
                    ("max-width", Some(p)) => VIEW_W <= p,
                    ("min-width", Some(p)) => VIEW_W >= p,
                    ("prefers-color-scheme", _) => v == "light",
                    ("prefers-reduced-motion", _) => v == "no-preference",
                    _ => false,
                }
            })
    })
}

impl Css {
    pub fn parse(src: &str) -> Css {
        let mut clean = String::with_capacity(src.len());
        let mut rest = src;
        while let Some(p) = rest.find("/*") {
            clean.push_str(&rest[..p]);
            rest = rest[p + 2..].find("*/").map_or("", |e| &rest[p + 2 + e + 2..]);
        }
        clean.push_str(rest);
        let mut css = Css::default();
        css.add(&clean, 0);
        css
    }

    fn add(&mut self, mut s: &str, depth: usize) {
        loop {
            s = s.trim_start_matches(|c: char| c.is_whitespace() || c == ';' || c == '}');
            let Some(open) = s.find('{') else { return };
            if let Some(semi) = s.find(';').filter(|&p| p < open && s.starts_with('@')) {
                s = &s[semi + 1..];
                continue;
            }
            let head = s[..open].trim();
            let body = &s[open + 1..];
            let end = block_end(body);
            s = body.get(end + 1..).unwrap_or("");
            let body = &body[..end];
            if let Some(at) = head.strip_prefix('@') {
                let applies = at.strip_prefix("media").map_or(at.starts_with("supports") || at.starts_with("layer"), media_applies);
                if applies && depth < 8 {
                    self.add(body, depth + 1);
                }
                continue;
            }
            let decls: Decls = split_decls(body)
                .filter_map(|d| d.split_once(':'))
                .map(|(k, v)| {
                    let v = v.trim();
                    let imp = v.ends_with("!important");
                    let k = k.trim();
                    (if k.starts_with("--") { k.to_string() } else { k.to_ascii_lowercase() }, v.trim_end_matches("!important").trim().to_string(), imp)
                })
                .collect();
            let decls = Rc::new(decls);
            for one in split_top(head, b',') {
                if matches!(one.trim(), ":root" | "html" | "body") {
                    for d in decls.iter().filter(|d| d.0.starts_with("--")) {
                        self.vars.retain(|v| v.0 != d.0);
                        self.vars.push((d.0.clone(), d.1.clone()));
                    }
                }
                if let Ok(sel) = parse_selector(one, 0) {
                    self.rules.push(Rule { sel, decls: decls.clone() });
                }
            }
        }
    }

    pub fn var(&self, name: &str) -> Option<&str> {
        self.vars.iter().find(|v| v.0 == name).map(|v| v.1.as_str())
    }

    /// Puts the values of `var(--x, fallback)` in place.
    pub fn resolve(&self, v: &str) -> String {
        let mut out = v.to_string();
        for _ in 0..16 {
            let Some(p) = out.find("var(") else { break };
            let mut depth = 0;
            let Some(e) = out[p + 3..].bytes().position(|c| {
                depth += (c == b'(') as i32 - (c == b')') as i32;
                depth == 0
            }) else {
                break;
            };
            let inner = &out[p + 4..p + 3 + e];
            let (name, fallback) = inner.split_once(',').map_or((inner, None), |(a, b)| (a, Some(b)));
            let val = self.var(name.trim()).or(fallback).unwrap_or("").trim().to_string();
            if out.len() + val.len() > 4096 {
                break;
            }
            out.replace_range(p..p + 4 + e, &val);
        }
        out
    }
}

pub fn parse_selectors(s: &str) -> Result<Vec<Selector>, String> {
    split_top(s, b',').map(|one| parse_selector(one, 0)).collect()
}

fn parse_selector(src: &str, depth: usize) -> Result<Selector, String> {
    let bad = || format!("'{}' is not a selector I know", src.trim().chars().take(60).collect::<String>());
    let s: Vec<char> = src.trim().chars().collect();
    if s.is_empty() || depth > 3 {
        return Err(bad());
    }
    let ident = |i: &mut usize| -> Option<String> {
        let from = *i;
        let mut out = String::new();
        while let Some(&c) = s.get(*i) {
            if c == '\\' && *i + 1 < s.len() {
                out.push(s[*i + 1]);
                *i += 2;
            } else if c.is_alphanumeric() || c == '-' || c == '_' {
                out.push(c);
                *i += 1;
            } else {
                break;
            }
        }
        (*i > from).then_some(out)
    };
    let mut parts: Vec<(Comb, Compound)> = Vec::new();
    let mut cur = Compound::default();
    let mut comb = Comb::Descendant;
    let mut used = false;
    let mut spec = (0u32, 0u32, 0u32);
    let mut pseudo = None;
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if c.is_whitespace() || matches!(c, '>' | '+' | '~') {
            let mut next = Comb::Descendant;
            while let Some(&c) = s.get(i).filter(|c| c.is_whitespace() || matches!(c, '>' | '+' | '~')) {
                match c {
                    '>' => next = Comb::Child,
                    '+' => next = Comb::Next,
                    '~' => next = Comb::Later,
                    _ => {}
                }
                i += 1;
            }
            if !used || parts.len() > 40 {
                return Err(bad());
            }
            parts.push((comb, std::mem::take(&mut cur)));
            comb = next;
            used = false;
            continue;
        }
        used = true;
        match c {
            '*' => i += 1,
            '.' => {
                i += 1;
                cur.classes.push(ident(&mut i).ok_or_else(bad)?);
                spec.1 += 1;
            }
            '#' => {
                i += 1;
                cur.id = Some(ident(&mut i).ok_or_else(bad)?);
                spec.0 += 1;
            }
            '[' => {
                let end = s[i..].iter().position(|&c| c == ']').ok_or_else(bad)? + i;
                let body: String = s[i + 1..end].iter().collect();
                i = end + 1;
                spec.1 += 1;
                match body.split_once('=') {
                    None => cur.attrs.push((body.trim().to_ascii_lowercase(), 0, String::new())),
                    Some((k, v)) => {
                        let op = k.bytes().last().filter(|b| b"~^$*|".contains(b)).unwrap_or(b'=');
                        let k = k.trim_end_matches(['~', '^', '$', '*', '|']).trim().to_ascii_lowercase();
                        cur.attrs.push((k, op, v.trim().trim_matches(['"', '\'']).to_string()));
                    }
                }
            }
            ':' => {
                i += 1;
                let double = s.get(i) == Some(&':');
                i += double as usize;
                let name = ident(&mut i).ok_or_else(bad)?;
                let mut arg = String::new();
                if s.get(i) == Some(&'(') {
                    let mut d = 0;
                    let end = s[i..].iter().position(|&c| {
                        d += (c == '(') as i32 - (c == ')') as i32;
                        d == 0
                    });
                    let end = end.ok_or_else(bad)? + i;
                    arg = s[i + 1..end].iter().collect();
                    i = end + 1;
                }
                let list = |a: &str| split_top(a, b',').map(|x| parse_selector(x, depth + 1)).collect::<Result<Vec<_>, _>>();
                spec.1 += 1;
                match &*name {
                    "before" | "after" => {
                        pseudo = Some(name == "before");
                        spec.1 -= 1;
                        spec.2 += 1;
                    }
                    _ if double => cur.pseudos.push(Pseudo::Never),
                    "first-child" => cur.pseudos.push(Pseudo::Nth(0, 1, false)),
                    "last-child" => cur.pseudos.push(Pseudo::Nth(0, 1, true)),
                    "only-child" => cur.pseudos.extend([Pseudo::Nth(0, 1, false), Pseudo::Nth(0, 1, true)]),
                    "nth-child" | "nth-last-child" => {
                        let a = arg.replace(' ', "").to_ascii_lowercase();
                        let (a, b) = match &*a {
                            "odd" => (2, 1),
                            "even" => (2, 0),
                            _ => match a.split_once('n') {
                                Some((x, y)) => {
                                    let x = match x {
                                        "" | "+" => 1,
                                        "-" => -1,
                                        x => x.parse().map_err(|_| bad())?,
                                    };
                                    (x, if y.is_empty() { 0 } else { y.parse().map_err(|_| bad())? })
                                }
                                None => (0, a.parse().map_err(|_| bad())?),
                            },
                        };
                        cur.pseudos.push(Pseudo::Nth(a, b, name.contains("last")));
                    }
                    "not" => cur.pseudos.push(Pseudo::Not(list(&arg)?)),
                    "is" | "where" => cur.pseudos.push(Pseudo::Is(list(&arg)?)),
                    "checked" => cur.pseudos.push(Pseudo::Checked),
                    "disabled" => cur.pseudos.push(Pseudo::Disabled(true)),
                    "enabled" => cur.pseudos.push(Pseudo::Disabled(false)),
                    "root" => cur.pseudos.push(Pseudo::Root),
                    "empty" => cur.pseudos.push(Pseudo::Empty),
                    "hover" | "focus" | "active" | "focus-visible" | "focus-within" | "visited" | "link" | "target" | "open" => cur.pseudos.push(Pseudo::Never),
                    _ => return Err(bad()),
                }
            }
            _ => {
                cur.tag = Some(ident(&mut i).ok_or_else(bad)?.to_ascii_lowercase());
                spec.2 += 1;
            }
        }
    }
    if !used {
        return Err(bad());
    }
    parts.push((comb, cur));
    Ok(Selector { parts, spec: spec.0.min(99) * 10_000 + spec.1.min(99) * 100 + spec.2.min(99), pseudo })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frag(html: &str) -> Dom {
        let mut d = Dom::new();
        d.parse_into(DOC, html, false);
        d
    }

    #[test]
    fn html_goes_in_and_comes_out() {
        for s in [
            "<p class=\"a b\">one <b>two</b> &amp; &lt;three&gt;</p>",
            "<ul><li>1</li><li>2</li></ul>",
            "<input type=\"text\" value=\"a&quot;b\"><br>",
            "<svg viewbox=\"0 0 1 1\"><circle r=\"1\"></circle></svg>",
            "<script>if(a<b && c>d){}</script>",
        ] {
            assert_eq!(frag(s).html(DOC, false), s);
        }
        assert_eq!(frag("<ul><li>1<li>2</ul><p>a<p>b").html(DOC, false), "<ul><li>1</li><li>2</li></ul><p>a</p><p>b</p>");
        assert_eq!(frag("<table><tr><td>1<td>2<tr><td>3</table>").html(DOC, false), "<table><tr><td>1</td><td>2</td></tr><tr><td>3</td></tr></table>");
        assert_eq!(frag("</b>a < b<!-- c --><i disabled x=1 y='2'>").html(DOC, false), "a &lt; b<i disabled=\"\" x=\"1\" y=\"2\"></i>");
    }

    #[test]
    fn broken_html_never_panics() {
        for s in ["<", "</", "<a", "<a b", "<a b=", "<a b='", "<!--", "<!", "<script>", "<title>x", "<é>", "<a é>", "<a =>", "<p/ /x>", "<a b=\"é\"é"] {
            frag(s);
            Dom::from_html(s);
        }
        let deep = frag(&"<div>".repeat(5000));
        deep.html(DOC, false);
    }

    #[test]
    fn whole_file_has_head_and_body() {
        let d = Dom::from_html("<!doctype html><html lang=en><head><title>A &amp; B</title><style>p{color:red}</style></head><body class=x><p>hi</p></body></html>");
        assert_eq!(d.text_content(d.find_tag("title").unwrap()), "A & B");
        let body = d.find_tag("body").unwrap();
        assert!(d.n(body).has_class("x"));
        assert_eq!(d.html(body, false), "<p>hi</p>");
        assert_eq!(d.cascade(d.find_tag("p").unwrap(), None), [("color", "red")]);
    }

    #[test]
    fn selectors_find_the_right_elements() {
        let d = frag("<div id=a class='x y'><p data-k=v1>1</p><p class=x>2</p><span><i>3</i></span><input type=checkbox checked></div><p>4</p>");
        let n = |s: &str| d.query(DOC, s, false).unwrap().len();
        for (s, want) in [
            ("p", 3), ("#a p", 2), ("#a > i", 0), ("#a i", 1), (".x", 2), ("div.x.y", 1), ("p.x, i", 2), ("[data-k]", 1), ("[data-k='v1']", 1), ("[data-k^=v]", 1),
            ("p:first-child", 1), ("p:nth-child(2)", 2), (":not(p)", 4), ("p + p", 1), ("p ~ span", 1), ("*", 7), ("input:checked", 1), ("p:nth-child(odd)", 1), ("a:hover", 0),
        ] {
            assert_eq!(n(s), want, "{s}");
        }
        for s in ["", ">", "p >", "p:frob", "[a", ".", "p,,i"] {
            assert!(d.query(DOC, s, false).is_err(), "{s}");
        }
    }

    #[test]
    fn cascade_orders_by_weight_and_reads_variables() {
        let mut d = frag("<p class=c id=i style='margin:1px'>x</p>");
        d.css = Css::parse(
            ":root{--a:#111;--b:var(--a)} #i{color:blue} p{color:red!important} .c{color:green}/* x */
            @media (max-width:900px){p{top:1px}} @media (min-width:900px){p{top:2px}} @media (max-width:1200px){p{left:3px}} @media print{p{top:3px}} @import 'x'; .c::after{content:'a;b'}",
        );
        let p = d.query(DOC, "p", true).unwrap()[0];
        let c = d.cascade(p, None);
        assert_eq!(c.iter().rfind(|x| x.0 == "color").unwrap().1, "red");
        assert_eq!(c.iter().filter(|x| x.0 == "top").map(|x| x.1).collect::<Vec<_>>(), ["2px"]);
        assert_eq!(c.iter().filter(|x| x.0 == "left").map(|x| x.1).collect::<Vec<_>>(), ["3px"]);
        assert!(c.contains(&("margin", "1px")));
        assert_eq!(d.cascade(p, Some(false)), [("content", "'a;b'")]);
        assert_eq!(d.css.resolve("1px solid var(--b)"), "1px solid #111");
        assert_eq!(d.css.resolve("var(--none, 2px)"), "2px");
        // a variable that names itself must end
        assert!(Css::parse(":root{--x:var(--x) var(--x)}").resolve("var(--x)").len() < 10_000);
    }

    #[test]
    fn tree_moves_keep_one_parent_and_no_loops() {
        let mut d = frag("<div><p>1</p><p>2</p></div><section></section>");
        let q = |d: &Dom, s: &str| d.query(DOC, s, true).unwrap()[0];
        let (div, p, sec) = (q(&d, "div"), q(&d, "p"), q(&d, "section"));
        assert!(d.append(sec, p));
        assert_eq!(d.html(DOC, false), "<div><p>2</p></div><section><p>1</p></section>");
        assert!(!d.append(p, sec), "a parent cannot move into its child");
        assert!(d.insert(DOC, sec, Some(div)));
        assert_eq!(d.n(DOC).kids[0], sec);
    }

    #[test]
    fn form_values_follow_the_attributes_until_changed() {
        let mut d = frag("<input type=range min=0 max=1 step=0.1 value=0.34><select><option value=a>A<option selected>B</select><input type=radio name=r checked><input type=radio name=r>");
        let all = d.elements(DOC);
        assert_eq!(d.value(all[0]), "0.3");
        assert_eq!(d.value(all[1]), "B");
        d.select(all[1], Some(0));
        assert_eq!(d.value(all[1]), "a");
        d.set_checked(all[3], true);
        assert!(!d.checked(all[2]) && d.checked(all[3]));
    }
}
