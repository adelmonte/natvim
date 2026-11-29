//! Application state and everything that changes it.

pub mod actions;
mod bg;
mod files;
mod input;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ratatui::layout::Rect;

use crate::action::{self, Action};
use crate::buffer::{Buffer, Pos};
use crate::clipboard::Clipboard;
use crate::command::Completion;
use crate::config::{Config, State};
use crate::core::keys::KeyCombo;
use crate::edit::Editor;
use crate::git::Repo;
use crate::highlight::Syntaxes;
use crate::outline::Symbol;
use crate::spell::Dict;
use crate::theme::Theme;
use crate::tree::Tree;
use crate::ui::input::TextInput;
use crate::ui::mouse::MouseMap;
use crate::ui::picker::Picker;

pub use bg::Bg;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Editor,
    Tree,
    Outline,
}

/// What the top half of the sidebar lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Files,
    Buffers,
    Git,
}

/// What fills the window when no file is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Home {
    Dashboard,
    Tree,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Hit {
    Backdrop,
    Tab(usize),
    TabClose(usize),
    TreeRow(usize),
    OutlineRow(usize),
    SideBorder,
    SideSplit,
    SideTab(usize),
    ListRow(usize),
    Text,
    Gutter,
    Scrollbar,
    MenuItem(usize),
    PickerRow(usize),
    Completion(usize),
    Button(usize),
    DashButton(usize),
    Status,
}

/// One screen row of the text area and the buffer text it shows.
#[derive(Clone, Copy, Debug)]
pub struct RowMap {
    pub line: usize,
    pub start: usize,
    pub end: usize,
    pub indent: usize,
}

/// Where things were drawn in the last frame, for mouse handling.
#[derive(Debug, Default)]
pub struct Lay {
    pub size: Rect,
    pub side: Rect,
    pub tree: Rect,
    pub outline: Rect,
    pub text: Rect,
    pub rows: Vec<RowMap>,
    pub hits: MouseMap<Hit>,
    pub picker_rows: usize,
}

pub struct Cmdline {
    /// ':' for commands, '/' and '?' for search.
    pub kind: char,
    pub input: TextInput,
    pub items: Vec<Completion>,
    pub sel: Option<usize>,
    pub scroll: usize,
    hist: Option<usize>,
    origin: Pos,
    origin_top: (usize, usize),
}

pub struct MenuItem {
    pub label: String,
    pub hint: String,
    pub action: Option<Action>,
}

pub struct Menu {
    pub x: u16,
    pub y: u16,
    pub items: Vec<MenuItem>,
    pub sel: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Pending {
    Close(u64),
    Quit,
    Delete(PathBuf),
    Overwrite(u64, PathBuf),
}

pub struct Confirm {
    pub title: String,
    pub lines: Vec<String>,
    pub buttons: Vec<(String, char)>,
    pub sel: usize,
    pub what: Pending,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PromptKind {
    NewFile,
    NewDir,
    Rename(PathBuf),
}

pub struct Prompt {
    pub title: String,
    pub input: TextInput,
    pub kind: PromptKind,
}

pub enum Overlay {
    Cmdline(Cmdline),
    Picker(Box<Picker>),
    Menu(Menu),
    Confirm(Confirm),
    Prompt(Prompt),
    /// The leader menu, with the keys pressed so far.
    Hints(Vec<char>),
    Help(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drag {
    None,
    Text,
    SideBorder,
    SideSplit,
    Scrollbar,
}

#[derive(Debug, Default)]
pub struct Opts {
    pub files: Vec<PathBuf>,
    pub dir: Option<PathBuf>,
    pub cua: bool,
    pub no_dashboard: bool,
    /// Start with an empty untitled file instead of the start screen.
    pub new: bool,
    pub tree: bool,
    pub line: Option<usize>,
    pub config: Option<PathBuf>,
    /// Talk to the outside world: clipboard, git, worker threads.
    pub live: bool,
}

pub struct App {
    pub cfg: Config,
    pub theme: Theme,
    pub state: State,
    pub config_path: PathBuf,
    pub bufs: Vec<Buffer>,
    pub cur: usize,
    pub ed: Editor,
    pub syn: Option<Arc<Syntaxes>>,
    pub focus: Focus,
    pub home: Home,
    /// The start screen was asked for while files are open.
    pub show_home: bool,
    /// The saved sidebar setting, when this run overrides it.
    pub sidebar_was: Option<bool>,
    pub tree: Tree,
    pub side: Side,
    pub side_sel: usize,
    pub outline: Vec<Symbol>,
    outline_key: (u64, u64),
    pub outline_sel: usize,
    pub outline_scroll: usize,
    pub outline_seen: usize,
    pub overlay: Option<Overlay>,
    pub msg: Option<(String, bool, Instant)>,
    pub lay: Lay,
    pub cursor: Option<(u16, u16)>,
    pub quit: bool,
    pub dirty: bool,
    pub number: bool,
    pub relative: bool,
    pub repo: Option<Repo>,
    pub dict: Option<Dict>,
    pub date: String,
    pub live: bool,
    /// Another frame is wanted soon (highlighting still catching up).
    pub more: bool,
    dict_loading: bool,
    git_base: HashMap<PathBuf, Option<String>>,
    keymap: HashMap<KeyCombo, Action>,
    next_id: u64,
    untitled: usize,
    click: (Instant, u16, u16, u8),
    drag: Drag,
    cmd_history: Vec<String>,
    search_history: Vec<String>,
    last_edit: Instant,
    last_version: (u64, u64),
    generation: Arc<AtomicU64>,
    tx: Sender<Bg>,
    rx: Receiver<Bg>,
}

impl App {
    pub fn new(cfg: Config, config_path: PathBuf, mut warnings: Vec<String>, state: State, opts: Opts) -> Self {
        let theme = Theme::new(&cfg.theme, &mut warnings);
        let mut keymap = HashMap::new();
        for (k, a) in action::default_keys() {
            if let Some(k) = action::parse_key(k, &mut warnings) {
                keymap.insert(k, a);
            }
        }
        for (name, keys) in &cfg.keys {
            let Some(act) = Action::from_name(name) else {
                warnings.push(format!("keys: unknown action '{name}'"));
                continue;
            };
            keymap.retain(|_, a| *a != act);
            for k in keys.keys() {
                if let Some(k) = action::parse_key(&k, &mut warnings) {
                    keymap.insert(k, act.clone());
                }
            }
        }
        let mut ed = Editor::new(Clipboard::new(opts.live));
        ed.auto_pairs = cfg.editor.auto_pairs;
        ed.cua_esc_exits = cfg.editor.cua_esc_exits;
        ed.leader = cfg.editor.leader.chars().next().unwrap_or(',');

        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let abs = |p: &Path| if p.is_absolute() { p.to_path_buf() } else { cwd.join(p) };
        let files: Vec<PathBuf> = opts.files.iter().map(|p| abs(p)).collect();
        let root = match (&opts.dir, files.first()) {
            (Some(d), _) => abs(d),
            // A file opened from a launcher has a useless working directory;
            // show the file's project (or folder) instead.
            (None, Some(f)) if !f.starts_with(&cwd) || cwd == dirs::home_dir().unwrap_or_default() => project_root(f),
            _ => cwd,
        };
        let home = if opts.dir.is_some() || opts.no_dashboard || opts.tree { Home::Tree } else { Home::Dashboard };
        let (tx, rx) = std::sync::mpsc::channel();
        let mut app = Self {
            theme,
            config_path,
            bufs: Vec::new(),
            cur: 0,
            ed,
            syn: None,
            focus: if (opts.dir.is_some() || opts.tree) && files.is_empty() { Focus::Tree } else { Focus::Editor },
            home,
            show_home: false,
            sidebar_was: None,
            tree: Tree::new(root, state.show_hidden, cfg.files.never_show.clone()),
            side: Side::Files,
            side_sel: 0,
            outline: Vec::new(),
            outline_key: (0, u64::MAX),
            outline_sel: 0,
            outline_scroll: 0,
            outline_seen: usize::MAX,
            overlay: None,
            msg: None,
            lay: Lay::default(),
            cursor: None,
            quit: false,
            dirty: true,
            number: cfg.editor.number,
            relative: cfg.editor.relative_number,
            repo: None,
            dict: None,
            date: String::new(),
            live: opts.live,
            more: false,
            dict_loading: false,
            git_base: HashMap::new(),
            keymap,
            next_id: 1,
            untitled: 0,
            click: (Instant::now(), 0, 0, 0),
            drag: Drag::None,
            cmd_history: Vec::new(),
            search_history: Vec::new(),
            last_edit: Instant::now(),
            last_version: (0, 0),
            generation: Arc::new(AtomicU64::new(0)),
            tx,
            rx,
            state,
            cfg,
        };
        if opts.live {
            app.start_background();
        } else {
            app.syn = Some(Arc::new(Syntaxes::load()));
        }
        for f in &files {
            app.open_path(f);
        }
        if !files.is_empty() {
            app.switch_to(0);
            if let Some(l) = opts.line {
                let b = &mut app.bufs[0];
                b.cursor = b.clamp(Pos::new(l.saturating_sub(1), 0), true);
            }
        }
        if (opts.dir.is_some() || opts.tree) && !app.state.sidebar_open {
            // Shown for this run only; the remembered choice stays closed.
            app.sidebar_was = Some(false);
            app.state.sidebar_open = true;
        }
        if opts.new && files.is_empty() {
            app.new_file();
        }
        if opts.cua {
            app.ed.cua = true;
            app.ed.mode = crate::edit::Mode::Cua;
        }
        if let Some(w) = warnings.first() {
            app.error(w.clone());
        }
        app
    }

    pub fn buf(&self) -> Option<&Buffer> {
        self.bufs.get(self.cur)
    }

    pub fn buf_mut(&mut self) -> Option<&mut Buffer> {
        self.bufs.get_mut(self.cur)
    }

    pub fn info(&mut self, text: impl Into<String>) {
        self.msg = Some((text.into(), false, Instant::now()));
        self.dirty = true;
    }

    pub fn error(&mut self, text: impl Into<String>) {
        self.msg = Some((text.into(), true, Instant::now()));
        self.dirty = true;
    }

    pub fn sidebar_visible(&self) -> bool {
        self.state.sidebar_open && self.lay.size.width >= 60 && !self.on_dashboard()
    }

    pub fn wrap(&self) -> bool {
        self.state.wrap
    }

    /// Whether spell checking applies to the current buffer.
    pub fn spell_on(&self) -> bool {
        self.buf().is_some_and(|b| b.spell.unwrap_or(self.state.spell))
    }

    pub fn leader_items(&self, path: &[char]) -> Vec<action::Hint> {
        let mut items = action::leader_menu();
        for k in path {
            match items.into_iter().find(|i| i.key == *k) {
                Some(i) => items = i.sub,
                None => return Vec::new(),
            }
        }
        items
    }

    /// Rows of the sidebar's Buffers and Git lists: path, label, git letter.
    pub fn side_items(&self) -> Vec<(PathBuf, String, Option<char>)> {
        let root = &self.tree.root;
        let rel = |p: &Path| p.strip_prefix(root).unwrap_or(p).display().to_string();
        let status = |p: &Path| self.repo.as_ref().and_then(|r| r.status.get(p)).copied();
        match self.side {
            Side::Files => Vec::new(),
            Side::Buffers => self.bufs.iter().map(|b| (b.path.clone().unwrap_or_default(), b.path.as_deref().map(rel).unwrap_or_else(|| b.name()), b.path.as_deref().and_then(status))).collect(),
            Side::Git => {
                let mut v: Vec<_> = self.repo.iter().flat_map(|r| r.status.iter()).filter(|(p, _)| !p.is_dir()).map(|(p, s)| (p.clone(), rel(p), Some(*s))).collect();
                v.sort();
                v
            }
        }
    }

    /// Title for the terminal window.
    pub fn title(&self) -> String {
        match self.buf() {
            Some(b) => format!("{}{} - natvim", b.name(), if b.modified() { " ●" } else { "" }),
            None => "natvim".to_string(),
        }
    }

    /// Keep the outline in step with the current buffer.
    pub fn refresh_outline(&mut self) {
        let Some(b) = self.bufs.get(self.cur) else {
            self.outline.clear();
            self.outline_key = (0, u64::MAX);
            return;
        };
        let key = (b.id, b.version);
        if key != self.outline_key && b.line_count() < 50_000 {
            self.outline_key = key;
            let lines: Vec<String> = (0..b.line_count()).map(|l| b.line(l)).collect();
            self.outline = crate::outline::arrange(crate::outline::compute(&lines, &b.filetype), &b.filetype);
        }
        if self.focus != Focus::Outline {
            self.outline_sel = crate::outline::current(&self.outline, b.cursor.line).unwrap_or(0);
        }
    }

    /// Periodic work: expire messages, refresh git signs, feed pickers.
    pub fn tick(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            self.on_bg(m);
        }
        if let Some((_, err, at)) = &self.msg
            && at.elapsed() > Duration::from_secs(if *err { 8 } else { 4 })
        {
            self.msg = None;
            self.dirty = true;
        }
        if let Some(b) = self.bufs.get(self.cur) {
            let v = (b.id, b.version);
            if v != self.last_version {
                self.last_version = v;
                self.last_edit = Instant::now();
            }
        }
        self.refresh_signs(false);
        if let Some(Overlay::Picker(p)) = &mut self.overlay
            && p.due()
        {
            let (query, root) = (p.input.text.clone(), p.root.clone());
            self.start_grep(&query, &root);
        }
    }

    /// Whether something is in flight, so the loop should poll quickly.
    pub fn busy(&self) -> bool {
        self.more
            || self.msg.is_some()
            || self.dict_loading
            || self.syn.is_none()
            || matches!(&self.overlay, Some(Overlay::Picker(p)) if p.loading || p.waiting())
            || self.bufs.get(self.cur).is_some_and(|b| b.signs_version != b.version && b.path.as_ref().is_some_and(|p| matches!(self.git_base.get(p), Some(Some(_)))))
    }
}

/// The repository root above `file`, or its folder.
fn project_root(file: &Path) -> PathBuf {
    let dir = file.parent().unwrap_or(Path::new("/"));
    let mut d = dir;
    loop {
        if d.join(".git").exists() {
            return d.to_path_buf();
        }
        match d.parent() {
            Some(p) if p != Path::new("/") && Some(p) != dirs::home_dir().as_deref() => d = p,
            _ => return dir.to_path_buf(),
        }
    }
}
