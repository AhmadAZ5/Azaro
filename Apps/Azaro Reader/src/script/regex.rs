//! Regular expressions for page scripts: compiled to a small program and run by backtracking on
//! an explicit stack, so a nasty pattern runs out of steps instead of stack or time.

/// Steps one match may take. `(a+)+$` style patterns explode, this stops them.
const MAX_STEPS: usize = 2_000_000;
const MAX_PROG: usize = 20_000;

#[derive(Clone, Debug)]
enum I {
    Char(char),
    Any,
    Set(Box<(bool, Vec<(char, char)>)>),
    /// try the first, then the second
    Split(usize, usize),
    Jmp(usize),
    Save(usize),
    Start,
    End,
    Word(bool),
    Back(usize),
    /// ahead, negated, where the program goes on
    Look(bool, bool, usize),
    /// remembers where a loop body started, so an empty turn ends the loop
    Mark(usize),
    Progress(usize),
    Match,
}

#[derive(Debug)]
pub struct Regex {
    prog: Vec<I>,
    pub groups: usize,
    pub names: Vec<(String, usize)>,
    marks: usize,
    icase: bool,
    multi: bool,
    dotall: bool,
    pub global: bool,
    pub sticky: bool,
}

enum Node {
    Empty,
    One(I),
    Cat(Vec<Node>),
    Alt(Vec<Node>),
    Group(Option<usize>, Box<Node>),
    Look(bool, bool, Box<Node>),
    /// min, max, greedy
    Rep(Box<Node>, usize, Option<usize>, bool),
}

struct P<'a> {
    s: &'a [char],
    i: usize,
    groups: usize,
    names: Vec<(String, usize)>,
    depth: usize,
}

type R<T> = Result<T, String>;

fn fold(c: char) -> char {
    let mut l = c.to_lowercase();
    match (l.next(), l.next()) {
        (Some(x), None) => x,
        _ => c,
    }
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn class(c: char) -> Option<(bool, Vec<(char, char)>)> {
    let set = match c.to_ascii_lowercase() {
        'd' => vec![('0', '9')],
        'w' => vec![('a', 'z'), ('A', 'Z'), ('0', '9'), ('_', '_')],
        's' => vec![('\t', '\r'), (' ', ' '), ('\u{a0}', '\u{a0}'), ('\u{2000}', '\u{200a}'), ('\u{2028}', '\u{2029}'), ('\u{202f}', '\u{202f}'), ('\u{3000}', '\u{3000}'), ('\u{feff}', '\u{feff}')],
        _ => return None,
    };
    Some((c.is_ascii_uppercase(), set))
}

/// Everything the ranges leave out, for `[^\S]` style classes inside a class.
fn invert(mut v: Vec<(char, char)>) -> Vec<(char, char)> {
    v.sort();
    let mut out = Vec::new();
    let mut next = 0u32;
    for (a, b) in v {
        if a as u32 > next {
            out.extend(char::from_u32(next).zip(char::from_u32(a as u32 - 1)));
        }
        next = next.max(b as u32 + 1);
    }
    out.extend(char::from_u32(next).map(|a| (a, char::MAX)));
    out
}

impl P<'_> {
    fn peek(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }
    fn eat(&mut self, c: char) -> bool {
        let hit = self.peek() == Some(c);
        self.i += hit as usize;
        hit
    }
    fn looking(&self, t: &str) -> bool {
        t.chars().enumerate().all(|(k, c)| self.s.get(self.i + k) == Some(&c))
    }

    fn alt(&mut self) -> R<Node> {
        self.depth += 1;
        if self.depth > 60 {
            return Err("the pattern is nested too deeply".into());
        }
        let mut alts = vec![self.cat()?];
        while self.eat('|') {
            alts.push(self.cat()?);
        }
        self.depth -= 1;
        Ok(if alts.len() == 1 { alts.remove(0) } else { Node::Alt(alts) })
    }

    fn cat(&mut self) -> R<Node> {
        let mut v = Vec::new();
        while let Some(c) = self.peek().filter(|c| !matches!(c, '|' | ')')) {
            self.i += 1;
            let n = self.atom(c)?;
            v.push(self.repeat(n)?);
        }
        Ok(Node::Cat(v))
    }

    fn number(&mut self) -> Option<usize> {
        let s = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.i += 1;
        }
        self.s[s..self.i].iter().collect::<String>().parse().ok()
    }

    fn repeat(&mut self, n: Node) -> R<Node> {
        let (min, max) = match self.peek() {
            Some('*') => (0, None),
            Some('+') => (1, None),
            Some('?') => (0, Some(1)),
            Some('{') => {
                let save = self.i;
                self.i += 1;
                let min = self.number();
                let max = if self.eat(',') { self.number() } else { min };
                let (Some(min), true) = (min, self.peek() == Some('}')) else {
                    // a brace that is no repeat count is an ordinary character
                    self.i = save;
                    return Ok(n);
                };
                if max.is_some_and(|m| m < min) || min > 1000 || max.is_some_and(|m| m > 1000) {
                    return Err("bad repeat count".into());
                }
                (min, max)
            }
            _ => return Ok(n),
        };
        self.i += 1;
        let greedy = !self.eat('?');
        if matches!(self.peek(), Some('*' | '+' | '?')) {
            return Err("nothing to repeat".into());
        }
        Ok(Node::Rep(Box::new(n), min, max, greedy))
    }

    fn atom(&mut self, c: char) -> R<Node> {
        Ok(match c {
            '.' => Node::One(I::Any),
            '^' => Node::One(I::Start),
            '$' => Node::One(I::End),
            '(' => {
                let n = if self.looking("?:") {
                    self.i += 2;
                    Node::Group(None, Box::new(self.alt()?))
                } else if self.looking("?=") || self.looking("?!") {
                    let neg = self.looking("?!");
                    self.i += 2;
                    Node::Look(true, neg, Box::new(self.alt()?))
                } else if self.looking("?<=") || self.looking("?<!") {
                    return Err("lookbehind is not supported".into());
                } else {
                    self.groups += 1;
                    let g = self.groups;
                    if self.looking("?<") {
                        self.i += 2;
                        let s = self.i;
                        while self.peek().is_some_and(|c| c != '>') {
                            self.i += 1;
                        }
                        self.names.push((self.s[s..self.i].iter().collect(), g));
                        self.i += 1;
                    }
                    Node::Group(Some(g), Box::new(self.alt()?))
                };
                if !self.eat(')') {
                    return Err("a ( is never closed".into());
                }
                n
            }
            '[' => {
                let neg = self.eat('^');
                let mut set = Vec::new();
                loop {
                    let Some(c) = self.peek() else { return Err("a [ is never closed".into()) };
                    self.i += 1;
                    if c == ']' {
                        break;
                    }
                    let lo = if c == '\\' {
                        match self.escape(true)? {
                            Ok(c) => c,
                            Err((neg, s)) => {
                                set.extend(if neg { invert(s) } else { s });
                                continue;
                            }
                        }
                    } else {
                        c
                    };
                    let mut hi = lo;
                    if self.peek() == Some('-') && self.s.get(self.i + 1).is_some_and(|&c| c != ']') {
                        let save = self.i;
                        self.i += 2;
                        let c = self.s[self.i - 1];
                        match if c == '\\' { self.escape(true)? } else { Ok(c) } {
                            Ok(c) => hi = c,
                            Err(_) => self.i = save,
                        }
                    }
                    if hi < lo {
                        return Err("range out of order".into());
                    }
                    set.push((lo, hi));
                }
                Node::One(I::Set(Box::new((neg, set))))
            }
            '\\' => match self.peek() {
                Some(b @ ('b' | 'B')) => {
                    self.i += 1;
                    Node::One(I::Word(b == 'b'))
                }
                Some('1'..='9') => Node::One(I::Back(self.number().unwrap_or(0))),
                _ => match self.escape(false)? {
                    Ok(c) => Node::One(I::Char(c)),
                    Err(set) => Node::One(I::Set(Box::new(set))),
                },
            },
            '*' | '+' | '?' => return Err("nothing to repeat".into()),
            c => Node::One(I::Char(c)),
        })
    }

    /// After a backslash: one character, or a class such as `\d`.
    #[allow(clippy::type_complexity)]
    fn escape(&mut self, in_class: bool) -> R<Result<char, (bool, Vec<(char, char)>)>> {
        let Some(c) = self.peek() else { return Err("the pattern ends in a backslash".into()) };
        self.i += 1;
        if let Some(s) = class(c) {
            return Ok(Err(s));
        }
        let hex = |p: &mut Self, n: usize| {
            let h: String = p.s.iter().skip(p.i).take(n).collect();
            let v = u32::from_str_radix(&h, 16).ok().filter(|_| h.len() == n).and_then(char::from_u32);
            p.i += if v.is_some() { n } else { 0 };
            v
        };
        Ok(Ok(match c {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            'f' => '\u{c}',
            'v' => '\u{b}',
            '0' => '\0',
            'b' if in_class => '\u{8}',
            'x' => hex(self, 2).unwrap_or('x'),
            'u' => {
                if self.eat('{') {
                    let s = self.i;
                    while self.peek().is_some_and(|c| c != '}') {
                        self.i += 1;
                    }
                    let h: String = self.s[s..self.i].iter().collect();
                    self.i += 1;
                    u32::from_str_radix(&h, 16).ok().and_then(char::from_u32).ok_or("bad escape")?
                } else {
                    hex(self, 4).unwrap_or('u')
                }
            }
            'p' | 'P' => return Err("\\p is not supported".into()),
            c => c,
        }))
    }
}

impl Regex {
    pub fn new(src: &str, flags: &str) -> R<Regex> {
        if let Some(f) = flags.chars().find(|c| !"gimsuyd".contains(*c)) {
            return Err(format!("unknown flag {f}"));
        }
        let s: Vec<char> = src.chars().collect();
        let mut p = P { s: &s, i: 0, groups: 0, names: Vec::new(), depth: 0 };
        let node = p.alt()?;
        if p.i < s.len() {
            return Err("unmatched )".into());
        }
        let has = |c| flags.contains(c);
        let mut re = Regex {
            prog: Vec::new(),
            groups: p.groups + 1,
            names: p.names,
            marks: 0,
            icase: has('i'),
            multi: has('m'),
            dotall: has('s'),
            global: has('g'),
            sticky: has('y'),
        };
        re.emit(&node)?;
        re.prog.push(I::Match);
        Ok(re)
    }

    fn emit(&mut self, n: &Node) -> R<()> {
        if self.prog.len() > MAX_PROG {
            return Err("the pattern is too big".into());
        }
        match n {
            Node::Empty => {}
            Node::One(i) => {
                let mut i = i.clone();
                if let (I::Char(c), true) = (&mut i, self.icase) {
                    *c = fold(*c);
                }
                self.prog.push(i);
            }
            Node::Cat(v) => {
                for x in v {
                    self.emit(x)?;
                }
            }
            Node::Alt(v) => {
                let mut ends = Vec::new();
                for (k, x) in v.iter().enumerate() {
                    if k + 1 < v.len() {
                        let split = self.prog.len();
                        self.prog.push(I::Split(split + 1, 0));
                        self.emit(x)?;
                        ends.push(self.prog.len());
                        self.prog.push(I::Jmp(0));
                        self.prog[split] = I::Split(split + 1, self.prog.len());
                    } else {
                        self.emit(x)?;
                    }
                }
                let end = self.prog.len();
                for e in ends {
                    self.prog[e] = I::Jmp(end);
                }
            }
            Node::Group(None, x) => self.emit(x)?,
            Node::Group(Some(g), x) => {
                self.prog.push(I::Save(g * 2));
                self.emit(x)?;
                self.prog.push(I::Save(g * 2 + 1));
            }
            Node::Look(ahead, neg, x) => {
                let at = self.prog.len();
                self.prog.push(I::Match);
                self.emit(x)?;
                self.prog.push(I::Match);
                self.prog[at] = I::Look(*ahead, *neg, self.prog.len());
            }
            Node::Rep(x, min, max, greedy) => {
                for _ in 0..*min {
                    self.emit(x)?;
                }
                let split = |yes, no| if *greedy { I::Split(yes, no) } else { I::Split(no, yes) };
                match max {
                    Some(max) => {
                        let mut splits = Vec::new();
                        for _ in *min..*max {
                            splits.push(self.prog.len());
                            self.prog.push(I::Match);
                            self.emit(x)?;
                        }
                        let end = self.prog.len();
                        for s in splits {
                            self.prog[s] = split(s + 1, end);
                        }
                    }
                    None => {
                        let m = self.marks;
                        self.marks += 1;
                        let top = self.prog.len();
                        self.prog.push(I::Match);
                        self.prog.push(I::Mark(m));
                        self.emit(x)?;
                        self.prog.push(I::Progress(m));
                        self.prog.push(I::Jmp(top));
                        self.prog[top] = split(top + 1, self.prog.len());
                    }
                }
            }
        }
        Ok(())
    }

    /// The first match at or after `from`: start and end of every group, usize::MAX when unused.
    /// Err when the pattern needs too many steps.
    pub fn exec(&self, text: &[char], from: usize) -> Result<Option<Vec<usize>>, ()> {
        let mut steps = 0;
        for at in from..=text.len() {
            // skip quickly to where a fixed first character could match
            if let (I::Char(c), false) = (&self.prog[0], self.sticky) {
                if text.get(at).is_none_or(|t| if self.icase { fold(*t) != *c } else { t != c }) {
                    continue;
                }
            }
            let mut caps = vec![usize::MAX; self.groups * 2];
            if let Some(end) = self.run(text, 0, at, &mut caps, &mut steps)? {
                caps[0] = at;
                caps[1] = end;
                return Ok(Some(caps));
            }
            if self.sticky {
                break;
            }
        }
        Ok(None)
    }

    fn run(&self, text: &[char], pc: usize, at: usize, caps: &mut Vec<usize>, steps: &mut usize) -> Result<Option<usize>, ()> {
        enum B { Try(usize, usize), Cap(usize, usize), Mark(usize, usize) }
        let mut marks = vec![usize::MAX; self.marks];
        let mut stack = vec![B::Try(pc, at)];
        while let Some(b) = stack.pop() {
            let (mut pc, mut i) = match b {
                B::Try(pc, i) => (pc, i),
                B::Cap(k, v) => {
                    caps[k] = v;
                    continue;
                }
                B::Mark(k, v) => {
                    marks[k] = v;
                    continue;
                }
            };
            loop {
                *steps += 1;
                if *steps > MAX_STEPS || stack.len() > 200_000 {
                    return Err(());
                }
                let ok = match &self.prog[pc] {
                    I::Match => return Ok(Some(i)),
                    I::Char(c) => text.get(i).is_some_and(|t| if self.icase { fold(*t) == *c } else { t == c }),
                    I::Any => text.get(i).is_some_and(|t| self.dotall || !matches!(t, '\n' | '\r')),
                    I::Set(s) => text.get(i).is_some_and(|&t| {
                        let hit = |t: char| s.1.iter().any(|&(a, b)| a <= t && t <= b);
                        s.0 != (hit(t) || (self.icase && (hit(fold(t)) || t.to_uppercase().next().is_some_and(hit))))
                    }),
                    I::Split(a, b) => {
                        stack.push(B::Try(*b, i));
                        pc = *a;
                        continue;
                    }
                    I::Jmp(a) => {
                        pc = *a;
                        continue;
                    }
                    I::Save(k) => {
                        stack.push(B::Cap(*k, caps[*k]));
                        caps[*k] = i;
                        pc += 1;
                        continue;
                    }
                    I::Mark(k) => {
                        stack.push(B::Mark(*k, marks[*k]));
                        marks[*k] = i;
                        pc += 1;
                        continue;
                    }
                    I::Progress(k) => {
                        if marks[*k] == i {
                            break;
                        }
                        pc += 1;
                        continue;
                    }
                    I::Start => {
                        if i == 0 || (self.multi && text[i - 1] == '\n') {
                            pc += 1;
                            continue;
                        }
                        break;
                    }
                    I::End => {
                        if i == text.len() || (self.multi && text[i] == '\n') {
                            pc += 1;
                            continue;
                        }
                        break;
                    }
                    I::Word(want) => {
                        let w = |k: Option<usize>| k.and_then(|k| text.get(k)).is_some_and(|&c| is_word(c));
                        if (w(i.checked_sub(1)) != w(Some(i))) == *want {
                            pc += 1;
                            continue;
                        }
                        break;
                    }
                    I::Back(g) => {
                        let (s, e) = (caps.get(g * 2).copied().unwrap_or(usize::MAX), caps.get(g * 2 + 1).copied().unwrap_or(usize::MAX));
                        if s != usize::MAX && e != usize::MAX && s <= e {
                            let n = e - s;
                            let same = text.len() - i >= n && (0..n).all(|k| text[s + k] == text[i + k] || (self.icase && fold(text[s + k]) == fold(text[i + k])));
                            if !same {
                                break;
                            }
                            i += n;
                        }
                        pc += 1;
                        continue;
                    }
                    I::Look(_, neg, next) => {
                        // nesting is bounded by the pattern parser
                        let mut inner = caps.clone();
                        let hit = self.run(text, pc + 1, i, &mut inner, steps)?.is_some();
                        if hit == *neg {
                            break;
                        }
                        if hit {
                            for k in 0..caps.len() {
                                if caps[k] != inner[k] {
                                    stack.push(B::Cap(k, caps[k]));
                                    caps[k] = inner[k];
                                }
                            }
                        }
                        pc = *next;
                        continue;
                    }
                };
                if !ok {
                    break;
                }
                i += 1;
                pc += 1;
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(re: &str, flags: &str, text: &str) -> Option<Vec<String>> {
        let t: Vec<char> = text.chars().collect();
        let m = Regex::new(re, flags).unwrap().exec(&t, 0).unwrap()?;
        Some(m.chunks(2).map(|c| if c[0] == usize::MAX { "-".into() } else { t[c[0]..c[1]].iter().collect() }).collect())
    }

    #[test]
    fn matches_like_a_browser() {
        let cases: &[(&str, &str, &str, &[&str])] = &[
            (r"^(-?\d*\.?\d+)\s*/\s*(-?\d*\.?\d+)$", "", "-1.5 / 3", &["-1.5 / 3", "-1.5", "3"]),
            (r"unsupervised|k-?means|pca|cluster", "i", "we use K-Means here", &["K-Means"]),
            (r"reduc\w* (the )?variance", "", "it reduces the variance", &["reduces the variance", "the "]),
            (r"(a|ab)(c|bcd)(d*)", "", "abcd", &["abcd", "a", "bcd", ""]),
            (r"<.+?>", "", "<b>x</b>", &["<b>"]),
            (r"<.+>", "", "<b>x</b>", &["<b>x</b>"]),
            (r"(\w)\1", "", "hello", &["ll", "l"]),
            (r"\bcat\b", "", "concat cat", &["cat"]),
            (r"a(?=b)", "", "acab", &["a"]),
            (r"a(?!c)\w", "", "acab", &["ab"]),
            (r"[^a-c\s]+", "", "ab xyz", &["xyz"]),
            (r"x{2,3}", "", "xxxx", &["xxx"]),
            (r"(a*)*b", "", "aab", &["aab", "aa"]),
            (r"^b", "m", "a\nb", &["b"]),
            (r"bias.?2|bias².*variance", "", "bias² + variance", &["bias² + variance"]),
            (r"tp/\(tp\+fp\)", "", "is tp/(tp+fp)", &["tp/(tp+fp)"]),
            (r"[−–]", "", "1–2", &["–"]),
            (r"(?<y>\d{4})", "", "in 2026", &["2026", "2026"]),
            (r"a{b", "", "a{b", &["a{b"]),
            (r"(a)|(b)", "", "b", &["b", "-", "b"]),
        ];
        for (re, f, text, want) in cases {
            assert_eq!(find(re, f, text).unwrap_or_default(), *want, "/{re}/{f} on {text}");
        }
        assert!(find("^a$", "", "ba").is_none());
    }

    #[test]
    fn bad_patterns_are_errors() {
        for re in ["(", ")", "[a", "*a", "a{3,1}", "a**", "[z-a]", "\\", "(?<=a)b", "a{2000}"] {
            assert!(Regex::new(re, "").is_err(), "{re}");
        }
        assert!(Regex::new("a", "q").is_err());
        assert!(Regex::new(&"(".repeat(500), "").is_err());
        assert!(Regex::new("((((a{1000}){1000}){1000}){1000})", "").is_err());
    }

    #[test]
    fn runaway_pattern_runs_out_of_steps() {
        let t: Vec<char> = "a".repeat(40).chars().chain(['!']).collect();
        assert!(Regex::new("(a+)+$", "").unwrap().exec(&t, 0).is_err());
    }
}
