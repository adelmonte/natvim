//! User configuration (`config.toml`) and the small state file that
//! remembers toggles, the sidebar layout, recent files and cursor positions.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::core::config as kit;
use crate::theme::ThemeConfig;

pub const APP: &str = "natvim";

pub const DEFAULT_TOML: &str = r##"# natvim configuration. Delete a line to get its default back.
# `natvim --print-default-config` prints this file.

[editor]
tab_width = 4            # width of a tab, and of one indent step
expand_tab = true        # insert spaces for Tab (files that already use tabs keep them)
number = true            # line numbers
relative_number = false  # distances from the cursor line instead
scrolloff = 3            # lines kept visible above and below the cursor
auto_pairs = true        # typing ( also inserts )
indent_guides = true     # thin vertical lines at each indent step
show_whitespace = true   # draw spaces as a dim dot and tabs as an arrow
leader = ","             # prefix key for the shortcut menu in normal mode
cua_esc_exits = true     # false: Esc in CUA mode only clears the selection
icons = true             # Nerd Font icons in the file tree and tabs

[files]
# Never listed in the file tree.
never_show = [".git", "node_modules", ".DS_Store", "thumbs.db"]
# Skipped by the file finder (directory names, or *.ext).
ignore = [
    ".git", ".hg", ".svn", "node_modules", "target", "__pycache__", ".cache",
    "*.png", "*.jpg", "*.jpeg", "*.gif", "*.webp", "*.ico", "*.bmp",
    "*.pdf", "*.doc", "*.docx", "*.xls", "*.xlsx", "*.odt",
    "*.zip", "*.tar", "*.gz", "*.xz", "*.zst", "*.7z", "*.rar",
    "*.mp3", "*.flac", "*.ogg", "*.wav", "*.mp4", "*.mkv", "*.webm",
    "*.ttf", "*.otf", "*.woff", "*.woff2",
    "*.o", "*.so", "*.a", "*.bin", "*.exe", "*.class", "*.pyc", "*.db", "*.sqlite",
]

[spell]
# Hunspell dictionary without the extension; empty means look in /usr/share/hunspell.
dictionary = ""
# Spell checking starts switched on for these file types.
filetypes = ["markdown", "text", "gitcommit"]

[theme]
# bg = "#2B3241"
# surface = "#384052"
# surface2 = "#404C61"
# dim = "#485B6A"
# text = "#D8E1F2"
# bright = "#F9FBFD"
# blue = "#82B0D6"
# sky = "#9ECBF2"
# navy = "#6A8CAC"
# red = "#BF616A"
# orange = "#F4B589"
# yellow = "#EACB8B"
# green = "#9BCA96"
# purple = "#C796C7"
# comment = "#BF616A"
# selection = "#BF616A"

[keys]
# Keys that work in every mode. One key or a list of keys per action.
# save = "ctrl-s"
# new_file = "ctrl-t"
# close = ["ctrl-w", "ctrl-q"]
# rename = "f2"
# find_file = "ctrl-p"
# toggle_sidebar = "ctrl-b"
# cycle_focus = "ctrl-e"
# toggle_cua = "alt-c"
# comment = ["ctrl-/", "ctrl-_"]
# next_buffer = "alt-]"
# prev_buffer = "alt-["
"##;

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EditorConfig {
    pub tab_width: usize,
    pub expand_tab: bool,
    pub number: bool,
    pub relative_number: bool,
    pub scrolloff: usize,
    pub auto_pairs: bool,
    pub indent_guides: bool,
    pub show_whitespace: bool,
    pub leader: String,
    pub cua_esc_exits: bool,
    pub icons: bool,
}

impl Default for EditorConfig {
    fn default() -> Self {
        Self {
            tab_width: 4,
            expand_tab: true,
            number: true,
            relative_number: false,
            scrolloff: 3,
            auto_pairs: true,
            indent_guides: true,
            show_whitespace: true,
            leader: ",".into(),
            cua_esc_exits: true,
            icons: true,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FilesConfig {
    pub never_show: Vec<String>,
    pub ignore: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpellConfig {
    pub dictionary: String,
    pub filetypes: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum KeyList {
    One(String),
    Many(Vec<String>),
}

impl KeyList {
    pub fn keys(&self) -> Vec<String> {
        match self {
            KeyList::One(s) => vec![s.clone()],
            KeyList::Many(v) => v.clone(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub editor: EditorConfig,
    pub files: FilesConfig,
    pub spell: SpellConfig,
    pub theme: ThemeConfig,
    pub keys: BTreeMap<String, KeyList>,
}

impl Config {
    pub fn load(path: Option<&Path>) -> kit::Loaded<Config> {
        kit::load(APP, path, DEFAULT_TOML)
    }

    #[cfg(test)]
    pub fn builtin() -> Config {
        toml::from_str(DEFAULT_TOML).expect("built-in default config must parse")
    }

    pub fn ignored(&self, name: &str) -> bool {
        self.files.ignore.iter().any(|p| match p.strip_prefix('*') {
            Some(ext) => name.len() > ext.len() && name.to_ascii_lowercase().ends_with(ext),
            None => p == name,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedPos {
    pub path: String,
    pub line: usize,
    pub col: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub wrap: bool,
    pub spell: bool,
    pub show_hidden: bool,
    pub sidebar_open: bool,
    pub sidebar_width: u16,
    pub sidebar_ratio: f32,
    pub recent: Vec<String>,
    pub pos: Vec<SavedPos>,
    #[serde(skip)]
    pub path: Option<PathBuf>,
}

impl Default for State {
    fn default() -> Self {
        Self { wrap: false, spell: false, show_hidden: false, sidebar_open: true, sidebar_width: 37, sidebar_ratio: 0.5, recent: Vec::new(), pos: Vec::new(), path: None }
    }
}

impl State {
    pub fn dir() -> PathBuf {
        kit::state_dir(APP)
    }

    pub fn load() -> State {
        let path = Self::dir().join("state.toml");
        let mut s: State = std::fs::read_to_string(&path).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default();
        s.sidebar_width = s.sidebar_width.clamp(16, 80);
        s.sidebar_ratio = s.sidebar_ratio.clamp(0.2, 0.9);
        s.path = Some(path);
        s
    }

    /// A state that is never written; used by tests and the frame dump.
    pub fn ephemeral() -> State {
        State::default()
    }

    pub fn save(&self) {
        let Some(path) = &self.path else { return };
        if let Ok(text) = toml::to_string(self) {
            let _ = kit::write_atomic(path, text.as_bytes());
        }
    }

    pub fn touch_recent(&mut self, path: &Path) {
        let p = path.to_string_lossy().into_owned();
        self.recent.retain(|r| *r != p);
        self.recent.insert(0, p);
        self.recent.truncate(100);
    }

    pub fn remember_pos(&mut self, path: &Path, line: usize, col: usize) {
        let p = path.to_string_lossy().into_owned();
        self.pos.retain(|e| e.path != p);
        self.pos.insert(0, SavedPos { path: p, line, col });
        self.pos.truncate(300);
    }

    pub fn pos_for(&self, path: &Path) -> Option<(usize, usize)> {
        let p = path.to_string_lossy();
        self.pos.iter().find(|e| e.path == p).map(|e| (e.line, e.col))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_parses() {
        let c = Config::builtin();
        assert_eq!(c.editor.tab_width, 4);
        assert!(c.ignored("photo.PNG"));
        assert!(c.ignored("node_modules"));
        assert!(!c.ignored("main.rs"));
    }

    #[test]
    fn state_round_trips() {
        let mut s = State::default();
        s.remember_pos(Path::new("/a/b"), 3, 4);
        s.touch_recent(Path::new("/a/b"));
        let back: State = toml::from_str(&toml::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.pos_for(Path::new("/a/b")), Some((3, 4)));
        assert_eq!(back.recent, vec!["/a/b"]);
    }
}
