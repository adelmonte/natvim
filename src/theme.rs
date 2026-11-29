//! Colours. The palette is the one the old Neovim config used, with comments
//! and the selection moved off the error red.

use ratatui::style::{Color, Modifier, Style};
use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ThemeConfig {
    pub bg: String,
    pub surface: String,
    pub surface2: String,
    pub dim: String,
    pub text: String,
    pub bright: String,
    pub blue: String,
    pub sky: String,
    pub navy: String,
    pub red: String,
    pub orange: String,
    pub yellow: String,
    pub green: String,
    pub purple: String,
    pub comment: String,
    pub selection: String,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        let s = String::from;
        Self {
            bg: s("#2B3241"),
            surface: s("#384052"),
            surface2: s("#404C61"),
            dim: s("#485B6A"),
            text: s("#D8E1F2"),
            bright: s("#F9FBFD"),
            blue: s("#82B0D6"),
            sky: s("#9ECBF2"),
            navy: s("#6A8CAC"),
            red: s("#BF616A"),
            orange: s("#F4B589"),
            yellow: s("#EACB8B"),
            green: s("#9BCA96"),
            purple: s("#C796C7"),
            comment: s("#7F92AD"),
            selection: s("#3F5672"),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub bg: Color,
    pub surface: Color,
    pub surface2: Color,
    pub dim: Color,
    pub text: Color,
    pub bright: Color,
    pub blue: Color,
    pub sky: Color,
    pub navy: Color,
    pub red: Color,
    pub orange: Color,
    pub yellow: Color,
    pub green: Color,
    pub purple: Color,
    pub comment: Color,
    pub selection: Color,
}

/// What a piece of source text is, as far as colouring goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Comment,
    String,
    Number,
    Constant,
    Keyword,
    Type,
    Function,
    Preproc,
    Special,
    Punct,
    Tag,
    Heading,
    Bold,
    Italic,
    Link,
    Raw,
}

pub fn parse_hex(s: &str) -> Option<Color> {
    let h = s.trim().strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let n = u32::from_str_radix(h, 16).ok()?;
    Some(Color::Rgb((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

impl Theme {
    pub fn new(cfg: &ThemeConfig, warnings: &mut Vec<String>) -> Self {
        let d = ThemeConfig::default();
        let mut get = |name: &str, v: &str, dv: &str| {
            parse_hex(v).unwrap_or_else(|| {
                warnings.push(format!("theme.{name}: '{v}' is not a #rrggbb colour"));
                parse_hex(dv).expect("default colour")
            })
        };
        Self {
            bg: get("bg", &cfg.bg, &d.bg),
            surface: get("surface", &cfg.surface, &d.surface),
            surface2: get("surface2", &cfg.surface2, &d.surface2),
            dim: get("dim", &cfg.dim, &d.dim),
            text: get("text", &cfg.text, &d.text),
            bright: get("bright", &cfg.bright, &d.bright),
            blue: get("blue", &cfg.blue, &d.blue),
            sky: get("sky", &cfg.sky, &d.sky),
            navy: get("navy", &cfg.navy, &d.navy),
            red: get("red", &cfg.red, &d.red),
            orange: get("orange", &cfg.orange, &d.orange),
            yellow: get("yellow", &cfg.yellow, &d.yellow),
            green: get("green", &cfg.green, &d.green),
            purple: get("purple", &cfg.purple, &d.purple),
            comment: get("comment", &cfg.comment, &d.comment),
            selection: get("selection", &cfg.selection, &d.selection),
        }
    }

    pub fn base(&self) -> Style {
        Style::new().fg(self.text).bg(self.bg)
    }

    pub fn dim(&self) -> Style {
        Style::new().fg(self.dim).bg(self.bg)
    }

    pub fn muted(&self) -> Style {
        Style::new().fg(self.comment).bg(self.bg)
    }

    pub fn bar(&self) -> Style {
        Style::new().fg(self.text).bg(self.surface)
    }

    pub fn selected(&self) -> Style {
        Style::new().fg(self.bright).bg(self.surface2).add_modifier(Modifier::BOLD)
    }

    pub fn border(&self, focused: bool) -> Style {
        Style::new().fg(if focused { self.navy } else { self.dim }).bg(self.bg)
    }

    pub fn title(&self) -> Style {
        Style::new().fg(self.sky).bg(self.bg).add_modifier(Modifier::BOLD)
    }

    pub fn kind(&self, k: Kind) -> Style {
        let s = Style::new();
        match k {
            Kind::Text => s.fg(self.text),
            Kind::Comment => s.fg(self.comment).add_modifier(Modifier::ITALIC),
            Kind::String => s.fg(self.green),
            Kind::Number => s.fg(self.purple),
            Kind::Constant => s.fg(self.blue).add_modifier(Modifier::BOLD),
            Kind::Keyword => s.fg(self.blue).add_modifier(Modifier::BOLD),
            Kind::Type => s.fg(self.blue),
            Kind::Function => s.fg(self.sky).add_modifier(Modifier::BOLD),
            Kind::Preproc => s.fg(self.navy),
            Kind::Special => s.fg(self.yellow),
            Kind::Punct => s.fg(self.bright),
            Kind::Tag => s.fg(self.sky),
            Kind::Heading => s.fg(self.sky).add_modifier(Modifier::BOLD),
            Kind::Bold => s.fg(self.bright).add_modifier(Modifier::BOLD),
            Kind::Italic => s.fg(self.text).add_modifier(Modifier::ITALIC),
            Kind::Link => s.fg(self.sky).add_modifier(Modifier::UNDERLINED),
            Kind::Raw => s.fg(self.orange),
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::new(&ThemeConfig::default(), &mut Vec::new())
    }
}
