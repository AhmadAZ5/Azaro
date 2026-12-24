/// Color themes for Azaro Zwake (using Rgb = (u8, u8, u8) from hq.rs)
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub name: &'static str,
    pub primary: (u8, u8, u8),
    pub accent: (u8, u8, u8),
    pub text: (u8, u8, u8),
}

pub const THEME_DEFAULT: Theme = Theme {
    name: "Default (Terracotta Accent)",
    primary: (38, 38, 36),   // Warm dark grey
    accent: (217, 119, 87),  // Terracotta
    text: (250, 249, 245),   // Warm white
};

pub const THEME_MIDNIGHT: Theme = Theme {
    name: "Midnight",
    primary: (26, 26, 46),   // Very Dark Blue
    accent: (76, 201, 240),  // Cyan
    text: (224, 224, 224),   // Light Grey
};

pub const THEME_PAPER: Theme = Theme {
    name: "Paper",
    primary: (248, 244, 227),  // Cream
    accent: (107, 91, 149),    // Deep Purple
    text: (51, 51, 51),        // Dark Grey
};

pub const THEME_AMBER: Theme = Theme {
    name: "Amber",
    primary: (45, 45, 45),     // Dark Grey
    accent: (255, 179, 71),    // Amber
    text: (255, 255, 255),     // White
};

pub const THEME_FOREST: Theme = Theme {
    name: "Forest",
    primary: (30, 41, 59),     // Dark Slate
    accent: (52, 211, 153),    // Emerald Green
    text: (226, 232, 240),     // Light Grey
};

pub const THEME_AZARO: Theme = Theme {
    name: "Azaro",
    primary: (0, 0, 0),        // Pure black
    accent: (0, 241, 231),     // Teal accent #00F1E7
    text: (237, 237, 237),     // Warm white #EDEDED
};

pub const THEME_ZWAKE: Theme = Theme {
    name: "Zwake",
    primary: (0, 0, 0),        // True black
    accent: (255, 246, 1),    // Yellow #FFF601
    text: (235, 235, 235),    // Warm white
};

pub const THEMES: [Theme; 7] = [
    THEME_DEFAULT,
    THEME_MIDNIGHT,
    THEME_PAPER,
    THEME_AMBER,
    THEME_FOREST,
    THEME_AZARO,
    THEME_ZWAKE,
];

pub fn get_default_theme() -> Theme {
    THEME_DEFAULT
}

pub fn get_theme_by_name(name: &str) -> Option<Theme> {
    THEMES.iter().find(|t| t.name == name).cloned()
}

pub fn get_theme_index_by_name(name: &str) -> Option<usize> {
    THEMES.iter().position(|t| t.name == name)
}

/// The theme a saved name stands for, the default when the name is empty or unknown
pub fn resolve(name: &str) -> Theme {
    get_theme_by_name(name).unwrap_or_else(get_default_theme)
}

/// Every colour the screens use, as 0xRRGGBB, worked out from a theme's three colours
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub bg: u32,
    pub chrome: u32,
    pub surface: u32,
    pub surface_alt: u32,
    pub border: u32,
    pub hover: u32,
    pub sel: u32,
    pub fg: u32,
    pub muted: u32,
    pub dim: u32,
    pub accent: u32,
    pub button: u32,
    pub button_hover: u32,
    /// text on a button filled with the accent
    pub on_accent: u32,
}

fn pack((r, g, b): (u8, u8, u8)) -> u32 {
    (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
}

/// Blend of two 0xRRGGBB colours, t = 0 is a, t = 1 is b
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |shift: u32| {
        let (x, y) = (((a >> shift) & 0xFF) as f32, ((b >> shift) & 0xFF) as f32);
        (x + (y - x) * t).round() as u32
    };
    (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

impl Theme {
    pub fn palette(&self) -> Palette {
        let (bg, fg, accent) = (pack(self.primary), pack(self.text), pack(self.accent));
        let lum = |c: u32| 0.299 * ((c >> 16) & 0xFF) as f32 + 0.587 * ((c >> 8) & 0xFF) as f32 + 0.114 * (c & 0xFF) as f32;
        let button = mix(accent, 0x000000, 0.14);
        Palette {
            bg,
            chrome: mix(bg, fg, 0.03),
            surface: mix(bg, fg, 0.06),
            surface_alt: mix(bg, fg, 0.10),
            border: mix(bg, fg, 0.16),
            hover: mix(bg, fg, 0.08),
            sel: mix(bg, accent, 0.2),
            fg,
            muted: mix(fg, bg, 0.30),
            dim: mix(fg, bg, 0.55),
            accent,
            button,
            button_hover: accent,
            on_accent: if lum(button) > 150.0 { 0x1A1A1A } else { 0xFFFFFF },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seven_named_colour_themes_exist_with_exact_colours() {
        let themes: Vec<&Theme> = THEMES.iter().collect();
        assert_eq!(themes.len(), 7);
        assert_eq!(themes[0].name, "Default (Terracotta Accent)");
        assert_eq!(themes[0].accent, (217, 119, 87));
        assert_eq!(themes[1].name, "Midnight");
        assert_eq!(themes[1].primary, (26, 26, 46));
        assert_eq!(themes[2].name, "Paper");
        assert_eq!(themes[2].text, (51, 51, 51));
        assert_eq!(themes[3].name, "Amber");
        assert_eq!(themes[4].name, "Forest");
        assert_eq!(themes[5].name, "Azaro");
        assert_eq!(themes[5].primary, (0, 0, 0));
        assert_eq!(themes[5].accent, (0, 241, 231));
        assert_eq!(themes[5].text, (237, 237, 237));
        assert_eq!(themes[6].name, "Zwake");
        assert_eq!(themes[6].primary, (0, 0, 0));
        assert_eq!(themes[6].accent, (255, 246, 1));
        assert_eq!(themes[6].text, (235, 235, 235));
    }

    #[test]
    fn unknown_theme_name_falls_back_to_default() {
        assert_eq!(get_theme_by_name("NonExistentTheme"), None);
        let default = get_default_theme();
        assert_eq!(default.name, "Default (Terracotta Accent)");
    }

    #[test]
    fn a_saved_name_picks_its_theme_and_a_bad_one_gets_the_default() {
        for theme in THEMES.iter() {
            assert_eq!(resolve(theme.name).name, theme.name);
        }
        assert_eq!(resolve("").name, THEME_DEFAULT.name);
        assert_eq!(resolve("no such theme").name, THEME_DEFAULT.name);
    }

    #[test]
    fn every_theme_keeps_text_readable_on_its_background() {
        let lum = |c: u32| 0.299 * ((c >> 16) & 0xFF) as f32 + 0.587 * ((c >> 8) & 0xFF) as f32 + 0.114 * (c & 0xFF) as f32;
        for theme in THEMES.iter() {
            let p = theme.palette();
            assert!((lum(p.fg) - lum(p.bg)).abs() > 100.0, "{} text on background", theme.name);
            assert!((lum(p.on_accent) - lum(p.button)).abs() > 100.0, "{} button label", theme.name);
        }
        assert_eq!(THEME_DEFAULT.palette().bg, 0x262624);
    }
}
