//! The editing engine: modes, pending-command state and key dispatch.
//! It works on one buffer at a time and knows nothing about the screen.

pub mod motion;
pub mod search;

mod insert;
mod normal;
#[cfg(test)]
mod tests;

use std::time::Instant;

use crate::buffer::{Buffer, Pos};
use crate::clipboard::Clipboard;
use crate::core::keys::KeyCombo;
use search::Search;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Insert,
    Visual,
    VisualLine,
    /// Conventional editing: always inserting, shift+arrows select.
    Cua,
}

/// What the caller has to do after a key.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    None,
    /// Open the command line with this text already typed.
    Cmdline(String),
    /// Open the search prompt (forward?).
    Search(bool),
    Leader,
    /// Run an Ex command directly (ZZ).
    Ex(String),
    Message(String),
    /// The key means nothing here.
    Unhandled,
}

pub struct Editor {
    pub mode: Mode,
    /// CUA is the resting mode instead of Normal.
    pub cua: bool,
    pub clip: Clipboard,
    pub search: Search,
    pub auto_pairs: bool,
    pub cua_esc_exits: bool,
    pub leader: char,
    /// Text rows on screen, for page motions. Set by the view.
    pub page: usize,
    /// Text width when soft wrap is on, so j/k can move by display row.
    pub wrap_width: Option<usize>,
    /// Lines of the last visual selection, for `:'<,'>`.
    pub last_visual: (usize, usize),
    count: Option<usize>,
    op: Option<char>,
    op_count: Option<usize>,
    prefix: Option<char>,
    last_find: Option<(char, char)>,
    keep_want: bool,
    rec: Vec<KeyCombo>,
    rec_version: u64,
    dot: Vec<KeyCombo>,
    replaying: bool,
    skip_dot: bool,
    last_j: Option<Instant>,
    typing: bool,
}

impl Editor {
    pub fn new(clip: Clipboard) -> Self {
        Self {
            mode: Mode::Normal,
            cua: false,
            clip,
            search: Search::default(),
            auto_pairs: true,
            cua_esc_exits: false,
            leader: ',',
            page: 20,
            wrap_width: None,
            last_visual: (0, 0),
            count: None,
            op: None,
            op_count: None,
            prefix: None,
            last_find: None,
            keep_want: false,
            rec: Vec::new(),
            rec_version: 0,
            dot: Vec::new(),
            replaying: false,
            skip_dot: false,
            last_j: None,
            typing: false,
        }
    }

    /// Nothing half-typed in normal mode.
    pub fn idle(&self) -> bool {
        self.count.is_none() && self.op.is_none() && self.prefix.is_none()
    }

    /// The half-typed command, for the status line ("2d", "ci").
    pub fn pending(&self) -> String {
        let mut s = String::new();
        if let Some(n) = self.count {
            s.push_str(&n.to_string());
        }
        if let Some(o) = self.op {
            s.push(o);
        }
        if let Some(n) = self.op_count {
            s.push_str(&n.to_string());
        }
        if let Some(p) = self.prefix {
            s.push(p);
        }
        s
    }

    fn reset(&mut self) {
        self.count = None;
        self.op = None;
        self.op_count = None;
        self.prefix = None;
    }

    pub fn inserting(&self) -> bool {
        matches!(self.mode, Mode::Insert | Mode::Cua)
    }

    pub fn toggle_cua(&mut self, b: &mut Buffer) {
        self.reset();
        b.commit();
        b.anchor = None;
        self.cua = !self.cua;
        self.mode = if self.cua { Mode::Cua } else { Mode::Normal };
        if !self.cua {
            b.cursor = b.clamp(b.cursor, true);
        }
    }

    /// Leave whatever is going on and return to the resting mode.
    pub fn rest(&mut self, b: &mut Buffer) {
        self.reset();
        b.commit();
        b.anchor = None;
        self.mode = if self.cua { Mode::Cua } else { Mode::Normal };
        b.cursor = b.clamp(b.cursor, !self.cua);
    }

    pub fn key(&mut self, b: &mut Buffer, k: KeyCombo) -> Outcome {
        self.keep_want = false;
        self.skip_dot = false;
        if self.mode == Mode::Normal && self.idle() && !self.replaying {
            self.rec.clear();
            self.rec_version = b.version;
        }
        if !self.replaying {
            self.rec.push(k);
        }
        let out = match self.mode {
            Mode::Normal => self.normal(b, k),
            Mode::Visual | Mode::VisualLine => self.visual(b, k),
            Mode::Insert | Mode::Cua => self.insert(b, k),
        };
        if !self.keep_want {
            b.want_x = None;
        }
        if self.mode == Mode::Normal && self.idle() {
            b.commit();
            b.cursor = b.clamp(b.cursor, true);
            if !self.replaying && !self.skip_dot && b.version != self.rec_version {
                self.dot = std::mem::take(&mut self.rec);
            }
        }
        out
    }

    fn repeat_last(&mut self, b: &mut Buffer) {
        if self.dot.is_empty() || self.replaying {
            return;
        }
        let keys = self.dot.clone();
        self.replaying = true;
        for k in keys {
            self.key(b, k);
        }
        self.replaying = false;
        self.skip_dot = true;
    }

    /// Feed a vim-style key string ("ciwfoo<Esc>"). Used by tests.
    #[cfg(test)]
    pub fn feed(&mut self, b: &mut Buffer, keys: &str) {
        for k in KeyCombo::parse_seq(keys) {
            self.key(b, k);
        }
    }

    // ------------------------------------------------------------ selection

    /// The selected text as a char range, in any mode.
    pub fn selection(&self, b: &Buffer) -> Option<(usize, usize)> {
        let a = b.anchor?;
        let (lo, hi) = (a.min(b.cursor), a.max(b.cursor));
        match self.mode {
            Mode::Visual => Some((b.idx(lo), (b.idx(hi) + 1).min(b.rope.len_chars()).max(b.idx(lo)))),
            Mode::VisualLine => Some((b.line_start(lo.line), (b.idx(Pos::new(hi.line, usize::MAX)) + 1).min(b.rope.len_chars()))),
            _ if lo == hi => None,
            _ => Some((b.idx(lo), b.idx(hi))),
        }
    }

    pub fn selected_text(&self, b: &Buffer) -> Option<String> {
        self.selection(b).map(|(s, e)| b.text(s, e))
    }

    pub fn select_all(&mut self, b: &mut Buffer) {
        b.commit();
        if self.cua {
            self.mode = Mode::Cua;
            b.anchor = Some(Pos::default());
            b.cursor = b.end();
        } else {
            self.mode = Mode::VisualLine;
            b.anchor = Some(Pos::default());
            b.cursor = Pos::new(b.last_line(), 0);
        }
    }

    pub fn copy(&mut self, b: &mut Buffer) -> bool {
        let Some(text) = self.selected_text(b) else { return false };
        self.clip.set(text);
        if !self.cua {
            self.rest(b);
        }
        true
    }

    pub fn delete_selection(&mut self, b: &mut Buffer) -> bool {
        let Some((s, e)) = self.selection(b) else { return false };
        b.remove(s, e);
        b.cursor = b.pos(s);
        self.rest(b);
        true
    }

    pub fn cut(&mut self, b: &mut Buffer) -> bool {
        let Some(text) = self.selected_text(b) else { return false };
        self.clip.set(text);
        self.delete_selection(b)
    }

    /// Paste over the selection, or at the cursor.
    pub fn paste(&mut self, b: &mut Buffer) {
        let text = self.clip.get();
        self.insert_text(b, &text);
    }

    /// Insert text as if typed (bracketed paste, clipboard paste).
    pub fn insert_text(&mut self, b: &mut Buffer, text: &str) {
        if text.is_empty() {
            return;
        }
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        b.commit();
        if let Some((s, e)) = self.selection(b) {
            b.remove(s, e);
            b.cursor = b.pos(s);
            b.anchor = None;
            if matches!(self.mode, Mode::Visual | Mode::VisualLine) {
                self.mode = Mode::Normal;
            }
        }
        if self.mode == Mode::Normal {
            self.put(b, &text, false, 1);
            b.commit();
            return;
        }
        let at = b.idx(b.cursor);
        b.insert(at, &text);
        b.cursor = b.pos(at + text.chars().count());
        b.commit();
    }

    // -------------------------------------------------------- line commands

    fn selected_lines(&self, b: &Buffer) -> (usize, usize) {
        match b.anchor {
            Some(a) if self.mode != Mode::Normal && self.mode != Mode::Insert => {
                let (lo, hi) = (a.min(b.cursor), a.max(b.cursor));
                // A selection ending at column 0 does not include that line.
                let last = if self.mode == Mode::Cua && hi.col == 0 && hi.line > lo.line { hi.line - 1 } else { hi.line };
                (lo.line, last)
            }
            _ => (b.cursor.line, b.fold_at(b.cursor.line).map(|f| f.1).unwrap_or(b.cursor.line)),
        }
    }

    pub fn indent_lines(&mut self, b: &mut Buffer, l1: usize, l2: usize, out: bool, steps: usize) {
        let unit = b.indent_unit();
        for l in l1..=l2.min(b.last_line()) {
            let start = b.line_start(l);
            let line = b.line(l);
            if line.trim().is_empty() {
                continue;
            }
            for _ in 0..steps {
                if out {
                    let cur = b.line(l);
                    let n = if cur.starts_with('\t') { 1 } else { cur.chars().take(b.tab_width).take_while(|c| *c == ' ').count() };
                    b.remove(start, start + n);
                } else {
                    b.insert(start, &unit);
                }
            }
        }
    }

    /// Toggle the line comment on the current line or the selected lines.
    pub fn toggle_comment(&mut self, b: &mut Buffer, open: &str, close: &str) {
        let (l1, l2) = self.selected_lines(b);
        let lines: Vec<String> = (l1..=l2).map(|l| b.line(l)).collect();
        let live: Vec<&String> = lines.iter().filter(|l| !l.trim().is_empty()).collect();
        if live.is_empty() {
            return;
        }
        let all_commented = live.iter().all(|l| l.trim_start().starts_with(open));
        let indent = live.iter().map(|l| l.chars().take_while(|c| c.is_whitespace()).count()).min().unwrap_or(0);
        let before = b.cursor;
        for (i, line) in lines.iter().enumerate().rev() {
            if line.trim().is_empty() {
                continue;
            }
            let l = l1 + i;
            let start = b.line_start(l);
            if all_commented {
                let ws = line.chars().take_while(|c| c.is_whitespace()).count();
                if !close.is_empty() && line.trim_end().ends_with(close) {
                    let end = line.trim_end().chars().count();
                    let cl = close.chars().count();
                    let extra = usize::from(line.trim_end().chars().rev().nth(cl) == Some(' '));
                    b.remove(start + end - cl - extra, start + end);
                }
                let mut n = open.chars().count();
                if line.chars().nth(ws + n) == Some(' ') {
                    n += 1;
                }
                b.remove(start + ws, start + ws + n);
            } else {
                if !close.is_empty() {
                    let end = line.chars().count();
                    b.insert(start + end, &format!(" {close}"));
                }
                b.insert(start + indent, &format!("{open} "));
            }
        }
        b.cursor = b.clamp(before, false);
        if matches!(self.mode, Mode::Visual | Mode::VisualLine) {
            self.rest(b);
        }
        b.commit();
    }

    /// Move the current line (or selected lines) up or down by one.
    pub fn move_lines(&mut self, b: &mut Buffer, down: bool) {
        let (l1, l2) = self.selected_lines(b);
        if (down && l2 >= b.last_line()) || (!down && l1 == 0) {
            return;
        }
        b.commit();
        let (cursor, anchor) = (b.cursor, b.anchor);
        let shift = |p: Pos| Pos::new(if down { p.line + 1 } else { p.line - 1 }, p.col);
        if down {
            let moved = b.line(l2 + 1);
            let s = b.idx(Pos::new(l2, usize::MAX));
            b.remove(s, s + 1 + moved.chars().count());
            b.insert(b.line_start(l1), &format!("{moved}\n"));
        } else {
            let moved = b.line(l1 - 1);
            let s = b.line_start(l1 - 1);
            b.remove(s, s + moved.chars().count() + 1);
            let end = b.idx(Pos::new(l2 - 1, usize::MAX));
            b.insert(end, &format!("\n{moved}"));
        }
        b.cursor = shift(cursor);
        b.anchor = anchor.map(shift);
        b.commit();
    }

    // ------------------------------------------------------------- mouse

    /// Put the cursor at `p`; with `extend`, select from where it was.
    pub fn click(&mut self, b: &mut Buffer, p: Pos, extend: bool) {
        self.reset();
        b.commit();
        if extend {
            if b.anchor.is_none() {
                b.anchor = Some(b.cursor);
            }
            if !self.cua && self.mode == Mode::Normal {
                self.mode = Mode::Visual;
            }
        } else {
            b.anchor = None;
            if matches!(self.mode, Mode::Visual | Mode::VisualLine) {
                self.mode = Mode::Normal;
            }
        }
        b.cursor = b.clamp(p, !self.inserting());
    }

    pub fn drag(&mut self, b: &mut Buffer, p: Pos) {
        let p = b.clamp(p, !self.inserting());
        if b.anchor.is_none() {
            if p == b.cursor {
                return;
            }
            b.anchor = Some(b.cursor);
            if self.mode == Mode::Normal || self.mode == Mode::Insert {
                self.mode = if self.cua { Mode::Cua } else { Mode::Visual };
            }
        }
        b.cursor = p;
    }

    pub fn select_word(&mut self, b: &mut Buffer, p: Pos) {
        b.cursor = b.clamp(p, true);
        let Some(o) = motion::text_object(b, false, 'w') else { return };
        b.anchor = Some(b.pos(o.start));
        if self.cua {
            b.cursor = b.pos(o.end);
        } else {
            self.mode = Mode::Visual;
            b.cursor = b.pos(o.end.saturating_sub(1).max(o.start));
        }
    }

    pub fn select_line(&mut self, b: &mut Buffer, line: usize) {
        let line = line.min(b.last_line());
        b.anchor = Some(Pos::new(line, 0));
        if self.cua {
            b.cursor = if line < b.last_line() { Pos::new(line + 1, 0) } else { Pos::new(line, b.line_len(line)) };
        } else {
            self.mode = Mode::VisualLine;
            b.cursor = Pos::new(line, 0);
        }
    }
}
