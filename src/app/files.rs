//! Opening, saving, closing and switching buffers.

use std::path::{Path, PathBuf};

use super::{App, Confirm, Focus, Home, Overlay, Pending};
use crate::buffer::{Buffer, Pos};
use crate::config::State;

impl App {
    /// Pick the grammar and per-type defaults for a buffer.
    pub fn detect_type(&mut self, idx: usize) {
        let Some(syn) = self.syn.clone() else { return };
        let Some(b) = self.bufs.get_mut(idx) else { return };
        let first = b.line(0);
        let (syntax, ft) = syn.detect(b.path.as_deref(), &first);
        if b.filetype != ft || b.hl.syntax != syntax {
            b.hl.set_syntax(syntax);
            b.filetype = ft;
        }
        if b.spell.is_none() && self.cfg.spell.filetypes.iter().any(|f| *f == b.filetype) {
            b.spell = Some(true);
        }
    }

    pub fn open_path(&mut self, path: &Path) -> Option<usize> {
        let path = if path.is_absolute() { path.to_path_buf() } else { self.tree.root.join(path) };
        let path = path.canonicalize().unwrap_or(path);
        if path.is_dir() {
            self.tree.set_root(path);
            self.state.sidebar_open = true;
            self.focus = Focus::Tree;
            self.refresh_git();
            return None;
        }
        if let Some(i) = self.bufs.iter().position(|b| b.path.as_deref() == Some(path.as_path())) {
            self.switch_to(i);
            return Some(i);
        }
        let mut b = match Buffer::from_file(&path, self.cfg.editor.tab_width, self.cfg.editor.expand_tab) {
            Ok(b) => b,
            Err(e) => {
                self.error(format!("{}: {e}", path.display()));
                return None;
            }
        };
        b.id = self.next_id;
        self.next_id += 1;
        b.load_undo(&State::dir().join("undo"));
        if let Some((line, col)) = self.state.pos_for(&path) {
            b.cursor = b.clamp(Pos::new(line, col), true);
        }
        let lossy = b.readonly && path.exists() && !std::fs::metadata(&path).map(|m| m.permissions().readonly()).unwrap_or(false);
        // A lone empty scratch buffer makes way for the first real file.
        if self.bufs.len() == 1 && self.bufs[0].path.is_none() && !self.bufs[0].modified() && self.bufs[0].rope.len_chars() == 0 {
            self.bufs.clear();
        }
        self.bufs.push(b);
        let idx = self.bufs.len() - 1;
        self.detect_type(idx);
        self.state.touch_recent(&path);
        self.switch_to(idx);
        self.request_base(&path);
        if self.repo.is_none() {
            self.refresh_git();
        }
        if lossy {
            self.error("Not valid UTF-8: opened read-only");
        }
        Some(idx)
    }

    pub fn new_file(&mut self) {
        self.show_home = false;
        // Reuse a buffer that is already blank and untitled.
        if let Some(b) = self.buf()
            && b.path.is_none()
            && b.rope.len_chars() == 0
            && !b.modified()
        {
            self.focus = Focus::Editor;
            return;
        }
        self.untitled = (1..).find(|n| !self.bufs.iter().any(|b| b.path.is_none() && b.untitled == *n)).unwrap_or(1);
        let mut b = Buffer::empty(self.untitled, self.cfg.editor.tab_width, self.cfg.editor.expand_tab);
        b.id = self.next_id;
        self.next_id += 1;
        self.bufs.push(b);
        self.switch_to(self.bufs.len() - 1);
    }

    pub fn switch_to(&mut self, idx: usize) {
        if idx >= self.bufs.len() {
            return;
        }
        if idx != self.cur
            && let Some(old) = self.bufs.get_mut(self.cur)
        {
            self.ed.rest(old);
        }
        self.cur = idx;
        self.show_home = false;
        self.focus = Focus::Editor;
        if let Some(p) = self.bufs[idx].path.clone() {
            self.tree.reveal(&p);
        }
        self.dirty = true;
    }

    /// Where a relative file name typed by the user lands.
    pub fn base_dir(&self) -> PathBuf {
        self.buf().and_then(|b| b.path.as_ref()).and_then(|p| p.parent()).map(Path::to_path_buf).unwrap_or_else(|| self.tree.root.clone())
    }

    pub fn save(&mut self, idx: usize) -> bool {
        let Some(b) = self.bufs.get_mut(idx) else { return false };
        let Some(path) = b.path.clone() else {
            self.switch_to(idx);
            self.run(crate::action::Action::SaveAs);
            return false;
        };
        if b.readonly && !path.exists() {
            b.readonly = false;
        }
        if b.readonly && std::fs::metadata(&path).is_ok_and(|m| !m.permissions().readonly()) {
            self.error("This file was not valid text; saving would damage it");
            return false;
        }
        match b.save() {
            Ok(()) => {
                let n = b.line_count();
                b.save_undo(&State::dir().join("undo"));
                self.info(format!("Saved {} ({n} lines)", path.display()));
                self.after_write(&path);
                true
            }
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                self.error("Permission denied. :W saves as root");
                false
            }
            Err(e) => {
                self.error(format!("Could not save: {e}"));
                false
            }
        }
    }

    pub(super) fn after_write(&mut self, path: &Path) {
        self.tree.rebuild();
        self.request_base(path);
        self.refresh_git();
    }

    pub fn save_as(&mut self, idx: usize, path: &Path, force: bool) {
        let path = if path.is_absolute() { path.to_path_buf() } else { self.base_dir().join(path) };
        let Some(b) = self.bufs.get_mut(idx) else { return };
        if path.is_dir() {
            self.error(format!("{} is a folder", path.display()));
            return;
        }
        if path.exists() && b.path.as_deref() != Some(path.as_path()) && !force {
            self.overlay = Some(Overlay::Confirm(Confirm {
                title: "Overwrite?".into(),
                lines: vec![format!("{} already exists.", path.display())],
                buttons: vec![("Overwrite".into(), 'o'), ("Cancel".into(), 'c')],
                sel: 1,
                what: Pending::Overwrite(b.id, path),
            }));
            return;
        }
        b.path = Some(path.clone());
        b.readonly = false;
        b.untitled = 0;
        if self.save(idx) {
            self.detect_type(idx);
            self.state.touch_recent(&path);
            self.tree.reveal(&path);
        }
    }

    pub fn rename_current(&mut self, name: &str) {
        let Some(b) = self.bufs.get_mut(self.cur) else { return };
        let Some(old) = b.path.clone() else {
            self.error("This file has no name yet; use :saveas");
            return;
        };
        let new = if Path::new(name).is_absolute() { PathBuf::from(name) } else { old.parent().unwrap_or(Path::new("/")).join(name) };
        if new.exists() {
            self.error(format!("{} already exists", new.display()));
            return;
        }
        if old.exists()
            && let Err(e) = std::fs::rename(&old, &new)
        {
            self.error(format!("Could not rename: {e}"));
            return;
        }
        b.path = Some(new.clone());
        let idx = self.cur;
        self.detect_type(idx);
        self.tree.rebuild();
        self.tree.reveal(&new);
        self.info(format!("Renamed to {}", new.display()));
    }

    pub fn request_close(&mut self, idx: usize) {
        let Some(b) = self.bufs.get(idx) else { return };
        if b.modified() {
            self.overlay = Some(Overlay::Confirm(Confirm {
                title: "Unsaved changes".into(),
                lines: vec![format!("Save changes to {}?", b.name())],
                buttons: vec![("Save".into(), 's'), ("Don't save".into(), 'd'), ("Cancel".into(), 'c')],
                sel: 0,
                what: Pending::Close(b.id),
            }));
        } else {
            self.close_now(idx);
        }
    }

    pub fn close_now(&mut self, idx: usize) {
        if idx >= self.bufs.len() {
            return;
        }
        let b = self.bufs.remove(idx);
        if let Some(p) = &b.path {
            self.state.remember_pos(p, b.cursor.line, b.cursor.col);
            if self.live {
                b.save_undo(&State::dir().join("undo"));
            }
        }
        if self.cur > idx || self.cur >= self.bufs.len() {
            self.cur = self.cur.saturating_sub(1);
        }
        if self.bufs.is_empty() {
            self.ed.rest(&mut Buffer::empty(0, 4, true));
            self.focus = if self.home == Home::Tree { Focus::Tree } else { Focus::Editor };
        } else {
            self.switch_to(self.cur);
        }
        self.dirty = true;
    }

    pub fn request_quit(&mut self) {
        let unsaved: Vec<String> = self.bufs.iter().filter(|b| b.modified()).map(|b| b.name()).collect();
        if unsaved.is_empty() {
            self.quit = true;
            return;
        }
        let mut lines = vec![format!("{} unsaved file{}:", unsaved.len(), if unsaved.len() == 1 { "" } else { "s" })];
        lines.extend(unsaved.iter().take(8).map(|n| format!("  {n}")));
        self.overlay = Some(Overlay::Confirm(Confirm {
            title: "Quit".into(),
            lines,
            buttons: vec![("Save all".into(), 's'), ("Discard".into(), 'd'), ("Cancel".into(), 'c')],
            sel: 0,
            what: Pending::Quit,
        }));
    }

    /// Save every modified buffer that has a name. Returns the index of the
    /// first one that could not be saved.
    pub fn save_all(&mut self) -> Option<usize> {
        let mut failed = None;
        for i in 0..self.bufs.len() {
            if self.bufs[i].modified() && (self.bufs[i].path.is_none() || !self.save(i)) && failed.is_none() {
                failed = Some(i);
            }
        }
        failed
    }

    /// Remember positions and undo history on the way out.
    pub fn shutdown(&mut self) {
        for b in &self.bufs {
            if let Some(p) = &b.path {
                self.state.remember_pos(p, b.cursor.line, b.cursor.col);
                if self.live && !b.modified() {
                    b.save_undo(&State::dir().join("undo"));
                }
            }
        }
        self.state.sidebar_width = self.state.sidebar_width.clamp(16, 80);
        if let Some(was) = self.sidebar_was {
            self.state.sidebar_open = was;
        }
        self.state.save();
    }

    /// Pick up files that changed on disk while we were away.
    pub fn check_disk(&mut self) {
        let mut note = None;
        for b in &mut self.bufs {
            if !b.changed_on_disk() {
                continue;
            }
            if b.modified() {
                b.mtime = b.path.as_ref().and_then(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
                note = Some((format!("{} changed on disk. :e! reloads it, :w overwrites", b.name()), true));
            } else if b.reload().is_ok() {
                note = Some((format!("{} reloaded: it changed on disk", b.name()), false));
            }
        }
        match note {
            Some((m, true)) => self.error(m),
            Some((m, false)) => self.info(m),
            None => {}
        }
    }
}
