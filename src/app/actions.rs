//! Carrying out actions and command lines.

use std::path::{Path, PathBuf};

use super::{App, Cmdline, Confirm, Focus, Menu, MenuItem, Overlay, Pending, Prompt, PromptKind};
use crate::action::Action;
use crate::buffer::{Buffer, Pos};
use crate::command::{self, Addr, Range};
use crate::edit::search;
use crate::edit::Editor;
use crate::fold;
use crate::highlight;
use crate::spell;
use crate::theme::Kind;
use crate::ui::input::TextInput;
use crate::ui::picker::{Item, Picker, Source};

/// Misspelled words of one line as char-column ranges. In prose every word
/// counts; in code only comments are checked.
pub fn misspelled(dict: &spell::Dict, b: &Buffer, line: usize, text: &str) -> Vec<(usize, usize)> {
    if dict.is_empty() || text.len() > 2000 {
        return Vec::new();
    }
    let prose = b.hl.syntax.is_none() || matches!(b.filetype.as_str(), "markdown" | "gitcommit" | "text" | "latex" | "restructuredtext" | "orgmode");
    spell::words(text)
        .into_iter()
        .filter(|(s, _, w)| {
            let kind = b.hl.kind_at(line, *s);
            let checked = if prose { matches!(kind, Kind::Text | Kind::Heading | Kind::Bold | Kind::Italic | Kind::Comment) } else { kind == Kind::Comment };
            checked && !dict.ok(w)
        })
        .map(|(s, e, _)| (s, e))
        .collect()
}

impl App {
    fn eb(&mut self) -> Option<(&mut Editor, &mut Buffer)> {
        let b = self.bufs.get_mut(self.cur)?;
        Some((&mut self.ed, b))
    }

    pub fn open_cmdline(&mut self, kind: char, text: &str) {
        let (origin, origin_top) = self.buf().map(|b| (b.cursor, (b.top, b.top_sub))).unwrap_or_default();
        let mut c = Cmdline { kind, input: TextInput::new(text), items: Vec::new(), sel: None, scroll: 0, hist: None, origin, origin_top };
        if kind == ':' {
            c.items = command::complete(text, &self.tree.root);
        }
        self.overlay = Some(Overlay::Cmdline(c));
        self.dirty = true;
    }

    pub fn open_picker(&mut self, source: Source, query: &str) {
        let root = self.tree.root.clone();
        let mut p = Picker::new(source, root.clone(), query);
        match source {
            Source::Buffers => {
                let items = self.bufs.iter().map(|b| Item { text: b.path.as_ref().map(|p| p.strip_prefix(&root).unwrap_or(p).display().to_string()).unwrap_or_else(|| b.name()), path: b.path.clone().unwrap_or_default(), line: 0, col: b.id as usize }).collect();
                p.add(items);
            }
            Source::Recent => {
                let items = self.state.recent.iter().filter(|r| Path::new(r).is_file()).map(|r| Item { text: tilde(Path::new(r)), path: PathBuf::from(r), line: 0, col: 0 }).collect();
                p.add(items);
            }
            Source::Files | Source::Grep => {}
        }
        self.overlay = Some(Overlay::Picker(Box::new(p)));
        match source {
            Source::Files => self.start_files(&root),
            Source::Grep if !query.is_empty() => self.start_grep(query, &root),
            _ => {}
        }
        self.dirty = true;
    }

    pub fn accept_pick(&mut self, source: Source, item: Item) {
        if source == Source::Buffers {
            if let Some(i) = self.bufs.iter().position(|b| b.id as usize == item.col) {
                self.switch_to(i);
            }
            return;
        }
        if self.open_path(&item.path).is_some()
            && item.line > 0
            && let Some(b) = self.buf_mut()
        {
            let line = item.line - 1;
            let col = b.line(line).char_indices().take_while(|(i, _)| *i + 1 < item.col).count();
            b.cursor = b.clamp(Pos::new(line, col), true);
        }
    }

    fn goto_buffer(&mut self, idx: usize) {
        if idx < self.bufs.len() {
            self.switch_to(idx);
        }
    }

    fn word_under_cursor(&self) -> Option<(usize, usize, String)> {
        let b = self.buf()?;
        let line = b.line(b.cursor.line);
        spell::words(&line).into_iter().find(|(s, e, _)| *s <= b.cursor.col && b.cursor.col < (*e).max(*s + 1)).or_else(|| {
            let cs: Vec<char> = line.chars().collect();
            let wordy = |c: &char| c.is_alphanumeric() || *c == '_';
            let col = b.cursor.col.min(cs.len().saturating_sub(1));
            if cs.is_empty() || !wordy(&cs[col]) {
                return None;
            }
            let s = (0..=col).rev().take_while(|i| wordy(&cs[*i])).last()?;
            let e = (col..cs.len()).take_while(|i| wordy(&cs[*i])).last()? + 1;
            Some((s, e, cs[s..e].iter().collect()))
        })
    }

    /// Jump to the next (or previous) misspelled word.
    fn spell_jump(&mut self, forward: bool) {
        self.ensure_dict();
        let Some(dict) = &self.dict else {
            self.info("Dictionary still loading");
            return;
        };
        let Some(b) = self.bufs.get(self.cur) else { return };
        let n = b.line_count();
        let cur = b.cursor;
        let mut found = None;
        for step in 0..=n {
            let l = if forward { (cur.line + step) % n } else { (cur.line + n - step % n) % n };
            let bad = misspelled(dict, b, l, &b.line(l));
            let hit = if forward { bad.iter().find(|r| step > 0 || r.0 > cur.col) } else { bad.iter().rev().find(|r| step > 0 || r.0 < cur.col) };
            if let Some(r) = hit {
                found = Some(Pos::new(l, r.0));
                break;
            }
        }
        match found {
            Some(p) => self.bufs[self.cur].cursor = p,
            None => self.info("No misspelled words"),
        }
    }

    fn spell_items(&mut self) -> Vec<MenuItem> {
        if !self.spell_on() {
            return Vec::new();
        }
        let Some((s, e, word)) = self.word_under_cursor() else { return Vec::new() };
        let (Some(dict), Some(b)) = (&self.dict, self.buf()) else { return Vec::new() };
        if dict.ok(&word) || !word.chars().all(|c| c.is_alphabetic() || c == '\'') {
            return Vec::new();
        }
        let base = b.line_start(b.cursor.line);
        let mut items: Vec<MenuItem> = dict.suggest(&word, 8).into_iter().map(|w| MenuItem { label: format!("\u{f04c6} {w}"), hint: String::new(), action: Some(Action::Replace(base + s, base + e, w)) }).collect();
        items.push(MenuItem { label: format!("\u{f0752} Add \"{word}\" to Dictionary"), hint: String::new(), action: Some(Action::SpellAdd) });
        items.push(MenuItem { label: String::new(), hint: String::new(), action: None });
        items
    }

    pub fn editor_menu(&mut self, x: u16, y: u16) {
        let item = |label: &str, hint: &str, a: Action| MenuItem { label: label.to_string(), hint: hint.to_string(), action: Some(a) };
        let sep = || MenuItem { label: String::new(), hint: String::new(), action: None };
        let mut items = self.spell_items();
        items.extend([
            item("\u{f0190} Cut (Ctrl+X)", "", Action::Cut),
            item("\u{f018f} Copy (Ctrl+C)", "", Action::Copy),
            item("\u{f0192} Paste (Ctrl+V)", "", Action::Paste),
            item("\u{f01b4} Delete", "", Action::Delete),
            item("\u{f0489} Select All (Ctrl+A)", "", Action::SelectAll),
            sep(),
            item("\u{f054c} Undo (Ctrl+Z)", "", Action::Undo),
            item("\u{f044e} Redo (Ctrl+Y)", "", Action::Redo),
            sep(),
            item("\u{f0189} Comment (Ctrl+/)", "", Action::Comment),
            item("\u{f0455} Rename File (F2)", "", Action::Rename),
            sep(),
            item("\u{f030c} Toggle CUA Mode (Alt+C)", "", Action::ToggleCua),
            item("\u{f035f} Toggle Sidebar (Ctrl+B)", "", Action::ToggleSidebar),
            item("\u{f05b6} Toggle Line Wrap (,W)", "", Action::ToggleWrap),
            item("\u{f04c6} Toggle Spell Check (,S)", "", Action::ToggleSpell),
            sep(),
            item("\u{f02d6} Key Reference (F1)", "", Action::Help),
            item("\u{f02dc} Dashboard", "", Action::Home),
        ]);
        self.overlay = Some(Overlay::Menu(Menu { x, y, items, sel: 0 }));
    }

    pub fn tree_menu(&mut self, x: u16, y: u16) {
        let item = |label: &str, hint: &str, a: Action| MenuItem { label: label.to_string(), hint: hint.to_string(), action: Some(a) };
        let sep = || MenuItem { label: String::new(), hint: String::new(), action: None };
        let items = vec![
            item("\u{f0214} New File (a)", "", Action::TreeNewFile),
            item("\u{f0257} New Folder (A)", "", Action::TreeNewDir),
            sep(),
            item("\u{f03cc} Open (Enter)", "", Action::TreeOpen),
            item("\u{f0645} Use as Tree Root (C)", "", Action::TreeRoot),
            sep(),
            item("\u{f0190} Cut (x)", "", Action::TreeCut),
            item("\u{f018f} Copy (y)", "", Action::TreeCopy),
            item("\u{f0192} Paste (p)", "", Action::TreePaste),
            sep(),
            item("\u{f0455} Rename (r)", "", Action::TreeRename),
            item("\u{f0252} Copy Absolute Path", "", Action::TreeCopyPath(true)),
            item("\u{f0252} Copy Relative Path", "", Action::TreeCopyPath(false)),
            item("\u{f0613} Toggle Hidden Files (.)", "", Action::ToggleHidden),
            sep(),
            item("\u{f01b4} Delete (d)", "", Action::TreeDelete),
        ];
        self.overlay = Some(Overlay::Menu(Menu { x, y, items, sel: 0 }));
    }

    fn prompt(&mut self, title: &str, text: &str, kind: PromptKind) {
        self.overlay = Some(Overlay::Prompt(Prompt { title: title.to_string(), input: TextInput::new(text), kind }));
    }

    pub fn run(&mut self, a: Action) {
        self.dirty = true;
        match a {
            Action::Save => {
                if !self.bufs.is_empty() {
                    self.save(self.cur);
                }
            }
            Action::SaveAs => {
                if self.bufs.is_empty() {
                    return;
                }
                let start = match self.buf().and_then(|b| b.path.clone()) {
                    Some(p) => tilde(&p),
                    None => format!("{}/", tilde(&self.base_dir())),
                };
                self.open_cmdline(':', &format!("saveas {start}"));
            }
            Action::SaveAll => {
                if self.save_all().is_none() {
                    self.info("All files saved");
                }
            }
            Action::SudoSave => self.sudo_save(),
            Action::NewFile => self.new_file(),
            Action::Close => {
                if !self.bufs.is_empty() {
                    self.request_close(self.cur);
                }
            }
            Action::CloseOthers => {
                let keep = self.buf().map(|b| b.id);
                let mut i = 0;
                while i < self.bufs.len() {
                    if Some(self.bufs[i].id) != keep && !self.bufs[i].modified() {
                        self.close_now(i);
                    } else {
                        i += 1;
                    }
                }
                if let Some(i) = self.bufs.iter().position(|b| Some(b.id) == keep) {
                    self.switch_to(i);
                }
            }
            Action::Quit => self.request_quit(),
            Action::ForceQuit => self.quit = true,
            Action::SaveQuit => match self.save_all() {
                None => self.quit = true,
                Some(i) if self.bufs[i].path.is_none() => {
                    self.switch_to(i);
                    self.run(Action::SaveAs);
                }
                Some(_) => {}
            },
            Action::Rename => {
                let Some(b) = self.buf() else { return };
                let name = b.path.as_ref().map(|_| b.name()).unwrap_or_default();
                if name.is_empty() {
                    self.run(Action::SaveAs);
                } else {
                    self.open_cmdline(':', &format!("rename {name}"));
                }
            }
            Action::Reload => {
                if let Some(b) = self.buf_mut() {
                    match b.reload() {
                        Ok(()) => self.info("Reloaded from disk"),
                        Err(e) => self.error(format!("Could not reload: {e}")),
                    }
                }
            }
            Action::FindFile => self.open_picker(Source::Files, ""),
            Action::FindText => self.open_picker(Source::Grep, ""),
            Action::FindWord => {
                let word = self.ed.selected_text(self.buf().unwrap_or(&Buffer::empty(0, 4, true))).filter(|t| !t.contains('\n')).or_else(|| self.word_under_cursor().map(|w| w.2)).unwrap_or_default();
                self.open_picker(Source::Grep, &word);
            }
            Action::FindBuffer => self.open_picker(Source::Buffers, ""),
            Action::FindRecent => self.open_picker(Source::Recent, ""),
            Action::CommandLine => self.open_cmdline(':', ""),
            Action::NextBuffer => {
                if !self.bufs.is_empty() {
                    self.switch_to((self.cur + 1) % self.bufs.len());
                }
            }
            Action::PrevBuffer => {
                if !self.bufs.is_empty() {
                    self.switch_to((self.cur + self.bufs.len() - 1) % self.bufs.len());
                }
            }
            Action::GotoBuffer(i) => self.goto_buffer(i),
            Action::LastBuffer => self.goto_buffer(self.bufs.len().saturating_sub(1)),
            Action::MoveBufferLeft => {
                if self.cur > 0 {
                    self.bufs.swap(self.cur, self.cur - 1);
                    self.cur -= 1;
                }
            }
            Action::MoveBufferRight => {
                if self.cur + 1 < self.bufs.len() {
                    self.bufs.swap(self.cur, self.cur + 1);
                    self.cur += 1;
                }
            }
            Action::ToggleSidebar => {
                self.sidebar_was = None;
                self.state.sidebar_open = !self.state.sidebar_open;
                if !self.state.sidebar_open && self.focus != Focus::Editor && !self.bufs.is_empty() {
                    self.focus = Focus::Editor;
                }
                if self.state.sidebar_open && self.lay.size.width < 60 && self.lay.size.width > 0 {
                    self.info("The window is too narrow to show the sidebar");
                }
            }
            Action::CycleFocus => {
                if self.lay.size.width < 60 && self.lay.size.width > 0 {
                    self.info("The window is too narrow to show the sidebar");
                    return;
                }
                self.refresh_outline();
                self.focus = match self.focus {
                    Focus::Editor => {
                        self.state.sidebar_open = true;
                        if self.bufs.is_empty() {
                            self.home = super::Home::Tree;
                        }
                        Focus::Tree
                    }
                    Focus::Tree if !self.outline.is_empty() && !self.bufs.is_empty() => Focus::Outline,
                    Focus::Tree | Focus::Outline if !self.bufs.is_empty() => Focus::Editor,
                    f => f,
                };
            }
            Action::ToggleCua => {
                match self.eb() {
                    Some((ed, b)) => ed.toggle_cua(b),
                    None => {
                        self.ed.cua = !self.ed.cua;
                        self.ed.mode = if self.ed.cua { crate::edit::Mode::Cua } else { crate::edit::Mode::Normal };
                    }
                }
                self.info(if self.ed.cua { "CUA keys: Ctrl+C/V/X/Z, Shift+arrows select" } else { "Vim keys: normal mode" });
            }
            Action::ToggleWrap => {
                self.state.wrap = !self.state.wrap;
                self.info(if self.state.wrap { "Wrapping long lines" } else { "Long lines run off the edge" });
            }
            Action::ToggleSpell => {
                let on = !self.spell_on();
                let prose_list = self.cfg.spell.filetypes.clone();
                if let Some(b) = self.buf_mut() {
                    b.spell = Some(on);
                    if !prose_list.iter().any(|f| *f == b.filetype) {
                        self.state.spell = on;
                    }
                }
                if on {
                    self.ensure_dict();
                }
                self.info(if on { "Spell check on" } else { "Spell check off" });
            }
            Action::ToggleNumber => self.number = !self.number,
            Action::ToggleRelative => self.relative = !self.relative,
            Action::ToggleHidden => {
                self.tree.show_hidden = !self.tree.show_hidden;
                self.state.show_hidden = self.tree.show_hidden;
                self.tree.rebuild();
            }
            Action::Comment => {
                if let Some((ed, b)) = self.eb() {
                    let (open, close) = highlight::comment_marks(&b.filetype);
                    ed.toggle_comment(b, open, close);
                }
            }
            Action::MoveLineUp | Action::MoveLineDown => {
                if let Some((ed, b)) = self.eb() {
                    ed.move_lines(b, a == Action::MoveLineDown);
                }
            }
            Action::Cut => {
                if let Some((ed, b)) = self.eb() {
                    ed.cut(b);
                }
            }
            Action::Copy => {
                if let Some((ed, b)) = self.eb() {
                    ed.copy(b);
                }
            }
            Action::Paste => {
                if let Some((ed, b)) = self.eb() {
                    ed.paste(b);
                }
            }
            Action::Delete => {
                if let Some((ed, b)) = self.eb() {
                    ed.delete_selection(b);
                    b.commit();
                }
            }
            Action::SelectAll => {
                if let Some((ed, b)) = self.eb() {
                    ed.select_all(b);
                }
            }
            Action::Undo | Action::Redo => {
                if let Some((ed, b)) = self.eb() {
                    let done = if a == Action::Undo { b.undo() } else { b.redo() };
                    ed.rest(b);
                    if !done {
                        self.info(if a == Action::Undo { "Nothing to undo" } else { "Nothing to redo" });
                    }
                }
            }
            Action::NextHunk | Action::PrevHunk => {
                self.refresh_signs(true);
                let Some(b) = self.buf_mut() else { return };
                let starts = crate::git::hunk_starts(&b.signs);
                let line = b.cursor.line;
                let target = if a == Action::NextHunk { starts.iter().find(|l| **l > line).or(starts.first()) } else { starts.iter().rev().find(|l| **l < line).or(starts.last()) };
                match target {
                    Some(l) => b.cursor = Pos::new(*l, b.first_nonblank(*l)),
                    None => self.info("No changes against git"),
                }
            }
            Action::SpellNext => self.spell_jump(true),
            Action::SpellPrev => self.spell_jump(false),
            Action::SpellSuggest => {
                self.ensure_dict();
                let items = self.spell_items();
                if items.is_empty() {
                    self.info("No suggestions for the word under the cursor");
                } else {
                    let (x, y) = self.cursor.unwrap_or((2, 2));
                    self.overlay = Some(Overlay::Menu(Menu { x, y: y + 1, items, sel: 0 }));
                }
            }
            Action::SpellAdd => {
                if let (Some((_, _, w)), Some(d)) = (self.word_under_cursor(), self.dict.as_mut()) {
                    d.add(&w);
                    self.info(format!("Added \"{w}\" to the dictionary"));
                }
            }
            Action::Replace(s, e, text) => {
                if let Some(b) = self.buf_mut() {
                    b.commit();
                    b.replace(s, e, &text);
                    b.cursor = b.pos(s);
                    b.commit();
                }
            }
            Action::NoHighlight => self.ed.search.shown = false,
            Action::SearchNext => self.search_step(true),
            Action::SearchPrev => self.search_step(false),
            Action::Help => self.overlay = Some(Overlay::Help(0)),
            Action::Home => {
                self.show_home = true;
                self.focus = Focus::Editor;
            }
            Action::Config => {
                let p = self.config_path.clone();
                self.open_path(&p);
            }
            Action::TreeOpen => {
                let Some(row) = self.tree.selected().cloned() else { return };
                if row.is_dir {
                    self.tree.toggle(&row.path);
                } else {
                    self.open_path(&row.path);
                }
            }
            Action::TreeNewFile => self.prompt("New file", "", PromptKind::NewFile),
            Action::TreeNewDir => self.prompt("New folder", "", PromptKind::NewDir),
            Action::TreeRename => {
                if let Some(row) = self.tree.selected().cloned() {
                    self.prompt("Rename", &row.name, PromptKind::Rename(row.path));
                }
            }
            Action::TreeDelete => {
                let Some(row) = self.tree.selected().cloned() else { return };
                let verb = if crate::tree::has_trash() { "Move to trash" } else { "Delete permanently" };
                self.overlay = Some(Overlay::Confirm(Confirm {
                    title: verb.to_string(),
                    lines: vec![format!("{}{}", row.path.display(), if row.is_dir { "/ and everything in it" } else { "" })],
                    buttons: vec![(verb.split(' ').next().unwrap_or("Delete").to_string(), 'y'), ("Cancel".into(), 'n')],
                    sel: 1,
                    what: Pending::Delete(row.path),
                }));
            }
            Action::TreeCut | Action::TreeCopy => {
                if let Some(row) = self.tree.selected().cloned() {
                    self.info(format!("{} {}: p pastes it into the selected folder", if a == Action::TreeCut { "Cut" } else { "Copied" }, row.name));
                    self.tree.clip = Some((row.path, a == Action::TreeCut));
                }
            }
            Action::TreePaste => match self.tree.paste() {
                Ok(Some((src, dst, cut))) => {
                    if cut {
                        for b in &mut self.bufs {
                            if let Some(rest) = b.path.as_ref().and_then(|p| p.strip_prefix(&src).ok()) {
                                b.path = Some(if rest.as_os_str().is_empty() { dst.clone() } else { dst.join(rest) });
                            }
                        }
                    }
                    self.refresh_git();
                }
                Ok(None) => self.info("Nothing to paste: cut (x) or copy (y) a file first"),
                Err(e) => self.error(format!("Paste failed: {e}")),
            },
            Action::TreeCopyPath(abs) => {
                if let Some(row) = self.tree.selected() {
                    let p = if abs { row.path.display().to_string() } else { row.path.strip_prefix(&self.tree.root).unwrap_or(&row.path).display().to_string() };
                    self.ed.clip.set(p.clone());
                    self.info(format!("Copied {p}"));
                }
            }
            Action::TreeRefresh => {
                self.tree.rebuild();
                self.refresh_git();
            }
            Action::TreeRoot => {
                if let Some(row) = self.tree.selected().cloned() {
                    self.tree.set_root(if row.is_dir { row.path } else { row.path.parent().map(Path::to_path_buf).unwrap_or(row.path) });
                    self.refresh_git();
                }
            }
            Action::TreeUp => {
                if let Some(parent) = self.tree.root.parent().map(Path::to_path_buf) {
                    let old = self.tree.root.clone();
                    self.tree.set_root(parent);
                    self.tree.reveal(&old);
                    self.refresh_git();
                }
            }
        }
    }

    pub fn prompt_done(&mut self, kind: PromptKind, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        match kind {
            PromptKind::NewFile | PromptKind::NewDir => match self.tree.create(text, kind == PromptKind::NewDir) {
                Ok(path) if path.is_file() => {
                    self.open_path(&path);
                }
                Ok(_) => {}
                Err(e) => self.error(format!("Could not create: {e}")),
            },
            PromptKind::Rename(from) => match self.tree.rename(&from, text) {
                Ok(to) => {
                    for b in &mut self.bufs {
                        if let Some(rest) = b.path.as_ref().and_then(|p| p.strip_prefix(&from).ok()) {
                            b.path = Some(if rest.as_os_str().is_empty() { to.clone() } else { to.join(rest) });
                        }
                    }
                    for i in 0..self.bufs.len() {
                        self.detect_type(i);
                    }
                    self.refresh_git();
                }
                Err(e) => self.error(format!("Could not rename: {e}")),
            },
        }
    }

    pub fn confirm_done(&mut self, what: Pending, button: usize) {
        match (what, button) {
            (Pending::Close(id), 0 | 1) => {
                let Some(i) = self.bufs.iter().position(|b| b.id == id) else { return };
                if button == 1 || self.save(i) {
                    self.close_now(i);
                }
            }
            (Pending::Quit, 0) => match self.save_all() {
                None => self.quit = true,
                Some(i) if self.bufs[i].path.is_none() => {
                    self.switch_to(i);
                    self.run(Action::SaveAs);
                    self.info("Name this file, then quit again");
                }
                Some(_) => {}
            },
            (Pending::Quit, 1) => self.quit = true,
            (Pending::Delete(path), 0) => match crate::tree::remove(&path) {
                Ok(()) => {
                    self.tree.rebuild();
                    self.refresh_git();
                }
                Err(e) => self.error(format!("Could not delete: {e}")),
            },
            (Pending::Overwrite(id, path), 0) => {
                if let Some(i) = self.bufs.iter().position(|b| b.id == id) {
                    self.save_as(i, &path, true);
                }
            }
            _ => {}
        }
    }

    fn resolve_range(&self, r: &Range) -> Option<(usize, usize)> {
        let b = self.buf()?;
        let at = |a: &(Addr, isize)| -> usize {
            let base = match a.0 {
                Addr::Line(n) => n.saturating_sub(1),
                Addr::Current => b.cursor.line,
                Addr::Last => b.last_line(),
                Addr::VisualStart => self.ed.last_visual.0,
                Addr::VisualEnd => self.ed.last_visual.1,
            };
            (base as isize + a.1).clamp(0, b.last_line() as isize) as usize
        };
        Some(match r {
            Range::None => (b.cursor.line, b.cursor.line),
            Range::All => (0, b.last_line()),
            Range::One(a, off) => {
                let l = at(&(*a, *off));
                (l, l)
            }
            Range::Span(a, c) => {
                let (x, y) = (at(a), at(c));
                (x.min(y), x.max(y))
            }
        })
    }

    fn set_option(&mut self, opt: &str) -> Result<(), String> {
        let (name, value) = opt.split_once('=').map(|(n, v)| (n, Some(v))).unwrap_or((opt, None));
        let (name, on) = match name.strip_prefix("no") {
            Some(rest) if value.is_none() && !matches!(name, "number" | "nu") => (rest, false),
            _ => (name, true),
        };
        match (name, value) {
            ("wrap", None) => self.state.wrap = on,
            ("spell", None) => {
                if self.spell_on() != on {
                    self.run(Action::ToggleSpell);
                }
            }
            ("number" | "nu", None) => self.number = on,
            ("relativenumber" | "rnu", None) => self.relative = on,
            ("list", None) => self.cfg.editor.show_whitespace = on,
            ("hidden", None) => {
                if self.tree.show_hidden != on {
                    self.run(Action::ToggleHidden);
                }
            }
            ("et" | "expandtab", None) => {
                if let Some(b) = self.buf_mut() {
                    b.expand_tab = on;
                }
            }
            ("ts" | "sw" | "tabstop" | "shiftwidth", Some(v)) => {
                let n: usize = v.parse().ok().filter(|n| (1..=16).contains(n)).ok_or_else(|| format!("{name} needs a number from 1 to 16"))?;
                if let Some(b) = self.buf_mut() {
                    b.tab_width = n;
                }
            }
            ("ft" | "filetype", Some(v)) => {
                let syn = self.syn.clone().ok_or("Grammars are still loading")?;
                let (idx, ft) = syn.by_token(v).ok_or_else(|| format!("No file type called '{v}'"))?;
                if let Some(b) = self.buf_mut() {
                    b.hl.set_syntax(idx);
                    b.filetype = ft;
                }
            }
            _ => return Err(format!("Unknown option: {opt}")),
        }
        Ok(())
    }

    /// Run a command line (without the leading colon).
    pub fn exec(&mut self, line: &str) {
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        if self.cmd_history.last().map(String::as_str) != Some(line) {
            self.cmd_history.push(line.to_string());
        }
        self.dirty = true;
        let p = command::parse(line);
        let range = self.resolve_range(&p.range);
        if p.name.is_empty() {
            match (range, &p.range) {
                (Some((_, l)), Range::One(..) | Range::Span(..)) if p.args.is_empty() => {
                    if let Some(b) = self.buf_mut() {
                        b.cursor = Pos::new(l, b.first_nonblank(l));
                    }
                }
                _ => self.error(format!("Not a command: {line}")),
            }
            return;
        }
        let (name, bang) = match command::resolve(&p.name) {
            Some(c) => (c.name, false),
            None => match p.name.strip_suffix('!').and_then(command::resolve) {
                Some(c) => (c.name, true),
                None => {
                    self.error(format!("Not a command: {}", p.name));
                    return;
                }
            },
        };
        let args = p.args.as_str();
        let path_arg = || command::expand_home(args);
        let need = |app: &mut App, what: &str| {
            app.error(format!(":{name} needs {what}"));
        };
        match name {
            "w" if args.is_empty() => self.run(Action::Save),
            "w" | "saveas" => {
                if args.is_empty() {
                    return need(self, "a file name");
                }
                if !self.bufs.is_empty() {
                    self.save_as(self.cur, &path_arg(), bang);
                }
            }
            "W" => self.run(Action::SudoSave),
            "wa" => self.run(Action::SaveAll),
            "q" => self.run(if bang { Action::ForceQuit } else { Action::Quit }),
            "q!" => self.run(Action::ForceQuit),
            "wq" => self.run(Action::SaveQuit),
            "e" if args.is_empty() => need(self, "a file name"),
            "e" => {
                self.open_path(&path_arg());
            }
            "e!" => self.run(Action::Reload),
            "new" => self.run(Action::NewFile),
            "bd" if bang => self.close_now(self.cur),
            "bd" => self.run(Action::Close),
            "bn" => self.run(Action::NextBuffer),
            "bp" => self.run(Action::PrevBuffer),
            "b" => match args.parse::<usize>() {
                Ok(n) if n >= 1 && n <= self.bufs.len() => self.switch_to(n - 1),
                _ => need(self, "the number of an open file"),
            },
            "rename" if args.is_empty() => need(self, "a new name"),
            "rename" => self.rename_current(args),
            "s" => {
                let Some((pat, rep, flags)) = command::split_substitute(args) else {
                    return need(self, "/old/new/");
                };
                let pat = if pat.is_empty() { self.ed.search.text.clone() } else { pat };
                if pat.is_empty() {
                    return need(self, "something to search for");
                }
                let Some((l1, l2)) = range else { return };
                let Some(b) = self.buf_mut() else { return };
                b.commit();
                let n = search::substitute(b, l1, l2, &pat, &rep, flags.contains('g'), flags.contains('i'));
                b.cursor = b.clamp(b.cursor, true);
                b.commit();
                self.ed.search.set(&pat, true);
                self.ed.search.shown = false;
                if n == 0 {
                    self.error(format!("Not found: {pat}"));
                } else {
                    self.info(format!("{n} replacement{}", if n == 1 { "" } else { "s" }));
                }
            }
            "noh" => self.run(Action::NoHighlight),
            "d" => {
                let Some((l1, l2)) = range else { return };
                if let Some((ed, b)) = self.eb() {
                    b.commit();
                    let (s, e) = (b.line_start(l1), b.idx(Pos::new(l2, usize::MAX)));
                    ed.clip.set(format!("{}\n", b.text(s, e)));
                    if l2 < b.last_line() {
                        b.remove(s, e + 1);
                    } else if l1 > 0 {
                        b.remove(s - 1, e);
                    } else {
                        b.remove(s, e);
                    }
                    let l = l1.min(b.last_line());
                    b.cursor = Pos::new(l, b.first_nonblank(l));
                    b.commit();
                }
            }
            "sort" => {
                let whole = matches!(p.range, Range::None);
                let Some(b) = self.buf_mut() else { return };
                let (l1, l2) = if whole { (0, b.last_line()) } else { range.unwrap_or((0, 0)) };
                let mut lines: Vec<String> = (l1..=l2).map(|l| b.line(l)).collect();
                lines.sort();
                let (s, e) = (b.line_start(l1), b.idx(Pos::new(l2, usize::MAX)));
                b.commit();
                b.replace(s, e, &lines.join("\n"));
                b.commit();
            }
            "undo" => self.run(Action::Undo),
            "redo" => self.run(Action::Redo),
            "set" => {
                if args.is_empty() {
                    return need(self, "an option, e.g. :set wrap");
                }
                for opt in args.split_whitespace() {
                    if let Err(e) = self.set_option(opt) {
                        self.error(e);
                        return;
                    }
                }
            }
            "find" => self.run(Action::FindFile),
            "grep" => self.open_picker(Source::Grep, args),
            "buffers" => self.run(Action::FindBuffer),
            "recent" => self.run(Action::FindRecent),
            "tree" => self.run(Action::ToggleSidebar),
            "cd" if args.is_empty() => need(self, "a folder"),
            "cd" => {
                let dir = path_arg();
                let dir = if dir.is_absolute() { dir } else { self.tree.root.join(dir) };
                match dir.canonicalize() {
                    Ok(d) if d.is_dir() => {
                        self.tree.set_root(d);
                        self.state.sidebar_open = true;
                        self.refresh_git();
                    }
                    _ => self.error(format!("Not a folder: {}", dir.display())),
                }
            }
            "fold" | "unfold" => {
                if let Some(b) = self.buf_mut() {
                    fold::set_all(b, name == "fold");
                }
            }
            "cua" => self.run(Action::ToggleCua),
            "config" => self.run(Action::Config),
            "help" => self.run(Action::Help),
            "home" => self.run(Action::Home),
            other => self.error(format!("Not a command: {other}")),
        }
    }
}

/// A path with the home directory shortened to `~`.
pub fn tilde(p: &Path) -> String {
    match dirs::home_dir().and_then(|h| p.strip_prefix(&h).ok().map(Path::to_path_buf)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Some(rest) => format!("~/{}", rest.display()),
        None => p.display().to_string(),
    }
}
