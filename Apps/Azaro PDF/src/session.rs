//! Open tabs, saved on every tab change and on exit, restored on launch.
//! File format (session.txt, no serde): first line `active <index>`, then one line per
//! tab: `<zoom>\t<position>\t<path>`, zoom is `w` (fit width), `p` (fit page) or a factor,
//! position is page index plus the fraction of that page scrolled past.

use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Zoom {
    FitWidth,
    FitPage,
    /// 1.0 is 100%: the page at its real size on a 96 dpi screen
    Fixed(f64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    pub path: String,
    pub zoom: Zoom,
    pub pos: f64,
}

impl Tab {
    pub fn new(path: &str) -> Tab {
        Tab { path: path.to_string(), zoom: Zoom::FitWidth, pos: 0.0 }
    }
    pub fn name(&self) -> String {
        std::path::Path::new(&self.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| self.path.clone())
    }
}

fn file() -> Option<PathBuf> {
    crate::platform::config_dir().map(|d| d.join("session.txt"))
}

pub fn encode(tabs: &[Tab], active: usize) -> String {
    let mut s = format!("active {active}\n");
    for t in tabs {
        let z = match t.zoom {
            Zoom::FitWidth => "w".to_string(),
            Zoom::FitPage => "p".to_string(),
            Zoom::Fixed(f) => format!("{f:.4}"),
        };
        s += &format!("{z}\t{:.4}\t{}\n", t.pos, t.path);
    }
    s
}

pub fn decode(s: &str) -> (Vec<Tab>, usize) {
    let mut active = 0;
    let mut tabs = Vec::new();
    for line in s.lines() {
        if let Some(a) = line.strip_prefix("active ") {
            active = a.trim().parse().unwrap_or(0);
            continue;
        }
        let mut it = line.splitn(3, '\t');
        let (Some(z), Some(p), Some(path)) = (it.next(), it.next(), it.next()) else { continue };
        let zoom = match z {
            "w" => Zoom::FitWidth,
            "p" => Zoom::FitPage,
            f => Zoom::Fixed(f.parse().unwrap_or(1.0)),
        };
        tabs.push(Tab { path: path.to_string(), zoom, pos: p.parse().unwrap_or(0.0) });
    }
    let active = active.min(tabs.len().saturating_sub(1));
    (tabs, active)
}

pub fn load() -> (Vec<Tab>, usize) {
    file().and_then(|f| std::fs::read_to_string(f).ok()).map(|s| decode(&s)).unwrap_or_default()
}

pub fn save(tabs: &[Tab], active: usize) {
    if let Some(f) = file() {
        let _ = std::fs::write(f, encode(tabs, active));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_keeps_tabs_zoom_and_position() {
        let tabs = vec![
            Tab { path: "D:\\a b\\x.pdf".into(), zoom: Zoom::FitWidth, pos: 3.25 },
            Tab { path: "/home/u/y.pdf".into(), zoom: Zoom::Fixed(1.5), pos: 0.0 },
            Tab { path: "z.pdf".into(), zoom: Zoom::FitPage, pos: 10.5 },
        ];
        let (back, active) = decode(&encode(&tabs, 2));
        assert_eq!(back, tabs);
        assert_eq!(active, 2);
    }
}
