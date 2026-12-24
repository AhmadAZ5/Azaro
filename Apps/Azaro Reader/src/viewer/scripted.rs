//! Pages with scripts in the window: which clicks and keys belong to the page, and how a new
//! picture of it replaces the old one. The scripts themselves run in `script::page`.

use super::*;
use crate::script::page::{self, Focus, Input, Live, Wake};

/// Opening waits this long for the scripts, then shows the file without them until they are done.
const FIRST: Duration = Duration::from_millis(400);

/// The scripts behind the open file.
pub(super) struct Scripted {
    page: Live,
    /// the place in the page, `#ch-01` or nothing
    hash: String,
    /// places Alt+Left goes back to
    back: Vec<String>,
    /// the place Back asked for, which is not a new step
    returning: Option<String>,
    focus: Focus,
    /// where to scroll when the first picture comes late
    pos: Option<f64>,
    /// element a press began on
    press: Option<(u32, bool)>,
    /// slider being dragged: element, page and track
    slide: Option<(u32, usize, (f32, f32))>,
    /// the pointer is over something that reacts to a click
    pub(super) hand: bool,
}

/// Starts the scripts of a page. None when it has none, or when they cannot run here.
/// The picture is missing when they need longer than a moment.
pub(super) fn open(path: &str, tab: &Tab, wake: Wake) -> Option<(Scripted, Option<Arc<HtmlDoc>>, Option<String>)> {
    if !is_html_path(path) || std::fs::metadata(path).ok()?.len() > page::SRC_MAX as u64 {
        return None;
    }
    let src = std::fs::read_to_string(path).ok().filter(|s| page::has_script(s))?;
    let live = page::start(src, tab.hash.clone(), page::store_path(path), wake).ok()?;
    live.wait(FIRST);
    let n = live.take();
    let pos = n.doc.is_none().then_some(tab.pos);
    let s = Scripted { page: live, hash: tab.hash.clone(), back: vec![], returning: None, focus: n.focus, pos, press: None, slide: None, hand: false };
    // a failure is told again by take_news, once the plain file is there
    if n.failed {
        s.page.put_back(n);
        return Some((s, None, None));
    }
    Some((s, n.doc, n.notice))
}

impl ReaderWin {
    fn scripted(&mut self) -> Option<&mut Scripted> {
        self.doc.as_mut()?.scripted.as_mut()
    }

    /// Takes over what the scripts changed since the last look.
    pub(super) fn take_news(&mut self) {
        let Some(s) = self.scripted() else { return };
        let n = s.page.take();
        if let Some(m) = n.notice {
            self.status = m;
        }
        if n.failed {
            if let Some(d) = self.doc.as_mut() {
                d.scripted = None;
            }
            return self.redraw();
        }
        let Some(s) = self.scripted() else { return };
        s.focus = n.focus;
        let first = if n.doc.is_some() { s.pos.take() } else { None };
        if s.hash != n.hash {
            let old = std::mem::replace(&mut s.hash, n.hash.clone());
            if s.returning.take().as_ref() != Some(&n.hash) {
                s.back.push(old);
            }
            if let Some(t) = self.tabs.get_mut(self.active) {
                t.hash = n.hash;
            }
            session::save(&self.tabs, self.active);
        }
        if let Some(h) = n.doc {
            self.show_picture(h);
        }
        if let Some(p) = first {
            self.pending_pos = Some(p);
        } else if let Some((p, frac)) = n.scroll {
            self.pending_pos = None;
            self.go_to_position(p as f64 + frac);
        }
        if let Some(t) = n.link.and_then(|l| html::parse_href(&l)) {
            self.open_link_target(t);
        }
        self.redraw();
    }

    fn show_picture(&mut self, new: Arc<HtmlDoc>) {
        let Some(d) = self.doc.as_mut() else { return };
        let DocData::Html(old) = &d.data else { return };
        // a page that looks the same keeps its pixels, so a slider redraws one page and not all
        let same: Vec<bool> = (0..new.page_count()).map(|p| new.same_page(old, p)).collect();
        if same.len() == old.page_count() && same.iter().all(|s| *s) {
            // what reacts to the mouse may still have changed
            d.data = DocData::Html(new);
            return;
        }
        let kept = |p: usize| same.get(p) == Some(&true);
        self.bands.retain(|b| kept(b.page));
        self.thumbs.retain(|t| kept(t.0));
        self.glyphs.retain(|g| kept(g.0));
        self.links.clear();
        self.sel = None;
        self.search = None;
        // a page still being drawn on the other thread is the old one
        self.generation += 1;
        d.set_html(new);
        self.clamp_scroll();
    }

    fn hit_page(&self, page: usize, pt: (f32, f32)) -> Option<html::live::Hit> {
        let d = self.doc.as_ref().filter(|d| d.scripted.is_some())?;
        match &d.data {
            DocData::Html(h) => h.hit(page, pt.0, pt.1).cloned(),
            DocData::Pdf(_) => None,
        }
    }

    /// True when the press belongs to the page and nothing else should react to it.
    pub(super) fn page_press(&mut self, page: usize, pt: (f32, f32)) -> bool {
        let hit = self.hit_page(page, pt);
        let Some(s) = self.scripted() else { return false };
        s.press = None;
        let Some(h) = hit else {
            s.page.send(Input::Blur);
            return false;
        };
        if let Some(t) = h.track {
            s.slide = Some((h.node, page, t));
            self.page_slide(false);
            return true;
        }
        s.press = Some((h.node, h.active));
        h.active
    }

    /// Moves the slider being dragged to the pointer. True when there is one.
    pub(super) fn page_slide(&mut self, done: bool) -> bool {
        let Some((node, page, (a, b))) = self.scripted().and_then(|s| s.slide) else { return false };
        let x = self.point_on(page, self.cursor.x, self.cursor.y).0;
        if let Some(s) = self.scripted() {
            s.page.send(Input::Slide(node, (x - a) / (b - a).max(1.0), done));
            if done {
                s.slide = None;
            }
        }
        true
    }

    /// The button was let go. `plain` is a click on text that nothing else used.
    pub(super) fn page_release(&mut self, plain: bool) -> bool {
        if self.page_slide(true) {
            return true;
        }
        let Some((node, active)) = self.scripted().and_then(|s| s.press.take()) else { return false };
        let over = self.page_point(self.cursor.x, self.cursor.y).and_then(|(p, pt)| self.hit_page(p, pt));
        // leaving the element before letting go takes the click back
        if plain || (active && over.is_some_and(|h| h.node == node)) {
            if let Some(s) = self.scripted() {
                s.page.send(Input::Click(node));
            }
        }
        active
    }

    pub(super) fn page_hover(&self) -> bool {
        matches!(self.tool, Tool::Select | Tool::Pan)
            && self.page_point(self.cursor.x, self.cursor.y).and_then(|(p, pt)| self.hit_page(p, pt)).is_some_and(|h| h.active)
    }

    /// Goes back to the place in the page before this one.
    pub(super) fn page_back(&mut self) -> bool {
        let Some(s) = self.scripted() else { return false };
        let Some(h) = s.back.pop() else { return false };
        s.returning = Some(h.clone());
        s.page.send(Input::Hash(h));
        true
    }

    /// Goes to `#frag` by way of the scripts, which may have to build that part first.
    pub(super) fn page_goto(&mut self, frag: &str) -> bool {
        let Some(s) = self.scripted() else { return false };
        s.pos = None;
        s.page.send(Input::Hash(format!("#{frag}")));
        true
    }

    /// Gives a key to the control in focus. False when the reader should have it.
    pub(super) fn page_key(&mut self, key: &Key, text: Option<&str>) -> bool {
        let (ctrl, alt) = (self.mods.control_key(), self.mods.alt_key());
        let Some(s) = self.scripted() else { return false };
        let Some(i) = route(s.focus, key, text, ctrl, alt) else { return false };
        let i = match i {
            // asked for here, so the clipboard is read only when the person pastes
            Input::Text(t) if t.is_empty() => match platform::paste_text() {
                Some(t) => Input::Text(t),
                None => return true,
            },
            i => i,
        };
        s.page.send(i);
        true
    }
}

/// What a key means to the control in focus. Empty text stands for a paste.
fn route(focus: Focus, key: &Key, text: Option<&str>, ctrl: bool, alt: bool) -> Option<Input> {
    if focus == Focus::None || (alt && !ctrl) {
        return None;
    }
    let name = match key {
        Key::Named(NamedKey::Tab) if !ctrl => "Tab",
        Key::Named(NamedKey::Escape) => "Escape",
        Key::Named(NamedKey::Enter) => "Enter",
        Key::Named(NamedKey::Space) => " ",
        Key::Named(k) if focus != Focus::Control => match k {
            NamedKey::ArrowLeft => "ArrowLeft",
            NamedKey::ArrowRight => "ArrowRight",
            NamedKey::ArrowUp => "ArrowUp",
            NamedKey::ArrowDown => "ArrowDown",
            NamedKey::Home => "Home",
            NamedKey::End => "End",
            NamedKey::Backspace if focus == Focus::Text => "Backspace",
            NamedKey::Delete if focus == Focus::Text => "Delete",
            _ => return None,
        },
        // Ctrl and Alt together are AltGr, which types
        Key::Character(c) if focus == Focus::Text && ctrl && !alt => return c.eq_ignore_ascii_case("v").then(|| Input::Text(String::new())),
        Key::Character(c) if focus == Focus::Text => {
            let t = text.unwrap_or(c);
            // an accent that did not join its letter comes as two characters
            return Some(if t.chars().count() == 1 { Input::Key(t.to_string(), false) } else { Input::Text(t.to_string()) }).filter(|_| !t.is_empty());
        }
        _ => return None,
    };
    Some(Input::Key(name.to_string(), ctrl))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(f: Focus, k: Key, ctrl: bool) -> Option<String> {
        match route(f, &k, None, ctrl, false)? {
            Input::Key(k, c) => Some(if c { format!("ctrl {k}") } else { k }),
            Input::Text(t) => Some(format!("text {t}")),
            _ => None,
        }
    }

    #[test]
    fn keys_go_to_the_page_only_when_its_control_uses_them() {
        let ch = |c: &str| Key::Character(c.into());
        let named = Key::Named;
        for k in [ch("a"), named(NamedKey::Enter), named(NamedKey::Space), named(NamedKey::ArrowDown)] {
            assert_eq!(key(Focus::None, k, false), None);
        }
        assert_eq!(key(Focus::Control, named(NamedKey::Enter), false).as_deref(), Some("Enter"));
        assert_eq!(key(Focus::Control, named(NamedKey::ArrowDown), false), None);
        assert_eq!(key(Focus::Arrows, named(NamedKey::ArrowDown), false).as_deref(), Some("ArrowDown"));
        assert_eq!(key(Focus::Arrows, ch("a"), false), None);
        assert_eq!(key(Focus::Text, ch("a"), false).as_deref(), Some("a"));
        assert_eq!(key(Focus::Text, named(NamedKey::Backspace), true).as_deref(), Some("ctrl Backspace"));
        assert_eq!(key(Focus::Text, ch("v"), true).as_deref(), Some("text "));
        // the reader keeps its own shortcuts and page keys
        for k in [ch("f"), ch("w"), named(NamedKey::Tab)] {
            assert_eq!(key(Focus::Text, k, true), None);
        }
        assert_eq!(key(Focus::Text, named(NamedKey::PageDown), false), None);
    }

    #[test]
    fn altgr_types_and_alt_does_not() {
        let k = Key::Character("@".into());
        assert!(matches!(route(Focus::Text, &k, Some("@"), true, true), Some(Input::Key(t, false)) if t == "@"));
        assert!(route(Focus::Text, &Key::Named(NamedKey::ArrowLeft), None, false, true).is_none());
        assert!(matches!(route(Focus::Text, &Key::Character("e".into()), Some("^e"), false, false), Some(Input::Text(t)) if t == "^e"));
    }
}
