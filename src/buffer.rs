//! A text buffer: the rope, cursor, grouped undo history and file IO.

use std::collections::{BTreeSet, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ropey::Rope;

use crate::highlight::HlCache;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    pub line: usize,
    pub col: usize,
}

impl Pos {
    pub const fn new(line: usize, col: usize) -> Self {
        Self { line, col }
    }
}

#[derive(Clone, Debug)]
struct Edit {
    at: usize,
    removed: String,
    inserted: String,
}

#[derive(Clone, Debug)]
struct Group {
    id: u64,
    edits: Vec<Edit>,
    before: Pos,
    after: Pos,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Added,
    Changed,
    Deleted,
}

fn roman(mut n: usize) -> String {
    let mut out = String::new();
    for (v, s) in [(1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"), (50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")] {
        while n >= v {
            out.push_str(s);
            n -= v;
        }
    }
    out
}

pub struct Buffer {
    /// Stable identity while the buffer is open.
    pub id: u64,
    pub rope: Rope,
    pub path: Option<PathBuf>,
    /// Number shown for a buffer with no file: [New 1], [New 2], ...
    pub untitled: usize,
    pub cursor: Pos,
    /// Cell column the cursor wants to return to when moving vertically.
    pub want_x: Option<usize>,
    pub anchor: Option<Pos>,
    pub top: usize,
    pub top_sub: usize,
    pub left: usize,
    /// Bumped on every text change; caches compare against it.
    pub version: u64,
    pub filetype: String,
    pub tab_width: usize,
    pub expand_tab: bool,
    pub eol: bool,
    pub crlf: bool,
    pub readonly: bool,
    pub mtime: Option<SystemTime>,
    pub hl: HlCache,
    /// Foldable line ranges (first, last), refreshed by `fold::refresh`.
    pub folds: Vec<(usize, usize)>,
    pub folds_version: u64,
    pub closed_folds: BTreeSet<usize>,
    pub signs: HashMap<usize, Sign>,
    /// Text version the signs were computed for.
    pub signs_version: u64,
    pub spell: Option<bool>,
    undo: Vec<Group>,
    redo: Vec<Group>,
    open: Option<Group>,
    seq: u64,
    saved_id: u64,
}

impl Buffer {
    pub fn empty(untitled: usize, tab_width: usize, expand_tab: bool) -> Self {
        Self {
            id: 0,
            rope: Rope::new(),
            path: None,
            untitled,
            cursor: Pos::default(),
            want_x: None,
            anchor: None,
            top: 0,
            top_sub: 0,
            left: 0,
            version: 0,
            filetype: "text".into(),
            tab_width: tab_width.max(1),
            expand_tab,
            eol: true,
            crlf: false,
            readonly: false,
            mtime: None,
            hl: HlCache::default(),
            folds: Vec::new(),
            folds_version: u64::MAX,
            closed_folds: BTreeSet::new(),
            signs: HashMap::new(),
            signs_version: u64::MAX,
            spell: None,
            undo: Vec::new(),
            redo: Vec::new(),
            open: None,
            seq: 0,
            saved_id: 0,
        }
    }

    #[cfg(test)]
    pub fn from_text(text: &str) -> Self {
        let mut b = Self::empty(1, 4, true);
        b.set_text(text);
        b
    }

    fn set_text(&mut self, text: &str) {
        self.crlf = text.contains("\r\n");
        let norm = if self.crlf { text.replace("\r\n", "\n") } else { text.to_string() };
        self.eol = norm.ends_with('\n') || norm.is_empty();
        let body = norm.strip_suffix('\n').unwrap_or(&norm);
        self.rope = Rope::from_str(body);
        self.version += 1;
        self.hl.invalidate(0);
    }

    pub fn from_file(path: &Path, tab_width: usize, expand_tab: bool) -> io::Result<Self> {
        let mut b = Self::empty(0, tab_width, expand_tab);
        b.path = Some(path.to_path_buf());
        match std::fs::read(path) {
            Ok(bytes) => {
                let text = match String::from_utf8(bytes) {
                    Ok(t) => t,
                    Err(e) => {
                        // Not text: show it, but never write a lossy copy back.
                        b.readonly = true;
                        String::from_utf8_lossy(e.as_bytes()).into_owned()
                    }
                };
                b.set_text(&text);
                b.mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
                if let Ok(m) = std::fs::metadata(path) {
                    b.readonly |= m.permissions().readonly();
                }
                b.detect_indent();
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        b.version = 0;
        Ok(b)
    }

    /// Replace the text with what is on disk, keeping the cursor where it was.
    pub fn reload(&mut self) -> io::Result<()> {
        let Some(path) = self.path.clone() else { return Ok(()) };
        let text = String::from_utf8_lossy(&std::fs::read(&path)?).into_owned();
        self.set_text(&text);
        self.mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        self.undo.clear();
        self.redo.clear();
        self.open = None;
        self.saved_id = 0;
        self.cursor = self.clamp(self.cursor, false);
        self.anchor = None;
        Ok(())
    }

    pub fn changed_on_disk(&self) -> bool {
        let Some(path) = &self.path else { return false };
        match (std::fs::metadata(path).and_then(|m| m.modified()).ok(), self.mtime) {
            (Some(now), Some(then)) => now != then,
            _ => false,
        }
    }

    fn detect_indent(&mut self) {
        let mut smallest = usize::MAX;
        for line in self.rope.lines().take(400) {
            let mut n = 0;
            for c in line.chars() {
                match c {
                    '\t' if n == 0 => {
                        self.expand_tab = false;
                        return;
                    }
                    ' ' => n += 1,
                    _ => break,
                }
            }
            if n >= 2 && n < line.len_chars().saturating_sub(1) {
                smallest = smallest.min(n);
            }
        }
        if matches!(smallest, 2 | 3 | 4 | 8) {
            self.tab_width = smallest;
        }
    }

    pub fn contents(&self) -> String {
        let mut s = self.rope.to_string();
        if self.eol {
            s.push('\n');
        }
        if self.crlf { s.replace('\n', "\r\n") } else { s }
    }

    pub fn save(&mut self) -> io::Result<()> {
        let path = self.path.clone().ok_or_else(|| io::Error::other("no file name"))?;
        if let Some(dir) = path.parent()
            && !dir.as_os_str().is_empty()
        {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&path, self.contents())?;
        self.mark_saved();
        Ok(())
    }

    pub fn mark_saved(&mut self) {
        self.commit();
        self.saved_id = self.state_id();
        self.mtime = self.path.as_ref().and_then(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
    }

    fn state_id(&self) -> u64 {
        self.undo.last().map(|g| g.id).unwrap_or(0)
    }

    pub fn modified(&self) -> bool {
        self.open.as_ref().is_some_and(|g| !g.edits.is_empty()) || self.state_id() != self.saved_id
    }

    pub fn name(&self) -> String {
        match &self.path {
            Some(p) => p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string()),
            None => format!("[New {}]", roman(self.untitled)),
        }
    }

    // ------------------------------------------------------------- geometry

    pub fn line_count(&self) -> usize {
        self.rope.len_lines()
    }

    pub fn last_line(&self) -> usize {
        self.line_count() - 1
    }

    /// Chars in a line, not counting its newline.
    pub fn line_len(&self, line: usize) -> usize {
        if line >= self.line_count() {
            return 0;
        }
        let l = self.rope.line(line);
        let n = l.len_chars();
        if n > 0 && l.char(n - 1) == '\n' { n - 1 } else { n }
    }

    pub fn line(&self, line: usize) -> String {
        if line >= self.line_count() {
            return String::new();
        }
        let mut s: String = self.rope.line(line).chunks().collect();
        if s.ends_with('\n') {
            s.pop();
        }
        s
    }

    pub fn idx(&self, p: Pos) -> usize {
        let line = p.line.min(self.last_line());
        self.rope.line_to_char(line) + p.col.min(self.line_len(line))
    }

    pub fn pos(&self, idx: usize) -> Pos {
        let idx = idx.min(self.rope.len_chars());
        let line = self.rope.char_to_line(idx);
        Pos::new(line, idx - self.rope.line_to_char(line))
    }

    pub fn char_at(&self, p: Pos) -> Option<char> {
        if p.line >= self.line_count() || p.col >= self.line_len(p.line) {
            return None;
        }
        Some(self.rope.char(self.idx(p)))
    }

    /// Clamp to the text. `on_char` keeps the column on a character
    /// (normal mode), otherwise one past the end is allowed.
    pub fn clamp(&self, p: Pos, on_char: bool) -> Pos {
        let line = p.line.min(self.last_line());
        let len = self.line_len(line);
        let max = if on_char { len.saturating_sub(1) } else { len };
        Pos::new(line, p.col.min(max))
    }

    pub fn end(&self) -> Pos {
        Pos::new(self.last_line(), self.line_len(self.last_line()))
    }

    pub fn line_start(&self, line: usize) -> usize {
        self.rope.line_to_char(line.min(self.last_line()))
    }

    /// Column of the first non-blank character of a line.
    pub fn first_nonblank(&self, line: usize) -> usize {
        let s = self.line(line);
        let n = s.chars().take_while(|c| *c == ' ' || *c == '\t').count();
        if n == s.chars().count() { 0 } else { n }
    }

    /// One step of indentation.
    pub fn indent_unit(&self) -> String {
        if self.expand_tab { " ".repeat(self.tab_width) } else { "\t".to_string() }
    }

    pub fn text(&self, a: usize, b: usize) -> String {
        self.rope.slice(a.min(self.rope.len_chars())..b.min(self.rope.len_chars())).chunks().collect()
    }

    // ---------------------------------------------------------------- folds

    /// The closed fold hiding `line`, if any, as (first, last).
    pub fn fold_at(&self, line: usize) -> Option<(usize, usize)> {
        if self.closed_folds.is_empty() {
            return None;
        }
        self.folds.iter().copied().find(|(s, e)| *s <= line && line <= *e && self.closed_folds.contains(s))
    }

    /// First line of the fold covering `line`, or `line` itself.
    pub fn snap(&self, line: usize) -> usize {
        self.fold_at(line).map(|(s, _)| s).unwrap_or(line)
    }

    pub fn next_visible(&self, line: usize) -> Option<usize> {
        let next = self.fold_at(line).map(|(_, e)| e).unwrap_or(line) + 1;
        (next < self.line_count()).then_some(next)
    }

    pub fn prev_visible(&self, line: usize) -> Option<usize> {
        let line = self.snap(line);
        (line > 0).then(|| self.snap(line - 1))
    }

    // ---------------------------------------------------------------- edits

    fn record(&mut self, e: Edit) {
        if self.open.is_none() {
            self.seq += 1;
            self.open = Some(Group { id: self.seq, edits: Vec::new(), before: self.cursor, after: self.cursor });
        }
        self.open.as_mut().expect("group").edits.push(e);
        self.redo.clear();
    }

    fn touched(&mut self, idx: usize) {
        self.version += 1;
        let line = self.rope.char_to_line(idx.min(self.rope.len_chars()));
        self.hl.invalidate(line);
    }

    pub fn insert(&mut self, at: usize, text: &str) {
        if text.is_empty() {
            return;
        }
        let at = at.min(self.rope.len_chars());
        let nl = text.matches('\n').count();
        if nl > 0 && !self.closed_folds.is_empty() {
            let line = self.rope.char_to_line(at);
            self.closed_folds = self.closed_folds.iter().map(|l| if *l > line { l + nl } else { *l }).collect();
        }
        self.rope.insert(at, text);
        self.record(Edit { at, removed: String::new(), inserted: text.to_string() });
        self.touched(at);
    }

    pub fn remove(&mut self, a: usize, b: usize) -> String {
        let (a, b) = (a.min(b), a.max(b).min(self.rope.len_chars()));
        if a >= b {
            return String::new();
        }
        let removed = self.text(a, b);
        let nl = removed.matches('\n').count();
        if nl > 0 && !self.closed_folds.is_empty() {
            let line = self.rope.char_to_line(a);
            self.closed_folds = self.closed_folds.iter().filter(|l| **l <= line || **l > line + nl).map(|l| if *l > line { l - nl } else { *l }).collect();
        }
        self.rope.remove(a..b);
        self.record(Edit { at: a, removed: removed.clone(), inserted: String::new() });
        self.touched(a);
        removed
    }

    pub fn replace(&mut self, a: usize, b: usize, text: &str) {
        self.remove(a, b);
        self.insert(a.min(b), text);
    }

    /// Close the current undo step.
    pub fn commit(&mut self) {
        if let Some(mut g) = self.open.take()
            && !g.edits.is_empty()
        {
            g.after = self.cursor;
            self.undo.push(g);
        }
    }

    pub fn undo(&mut self) -> bool {
        self.commit();
        let Some(g) = self.undo.pop() else { return false };
        for e in g.edits.iter().rev() {
            let n = e.inserted.chars().count();
            self.rope.remove(e.at..e.at + n);
            self.rope.insert(e.at, &e.removed);
            self.touched(e.at);
        }
        self.cursor = self.clamp(g.before, false);
        self.anchor = None;
        self.redo.push(g);
        true
    }

    pub fn redo(&mut self) -> bool {
        self.commit();
        let Some(g) = self.redo.pop() else { return false };
        for e in &g.edits {
            let n = e.removed.chars().count();
            self.rope.remove(e.at..e.at + n);
            self.rope.insert(e.at, &e.inserted);
            self.touched(e.at);
        }
        self.cursor = self.clamp(g.after, false);
        self.anchor = None;
        self.undo.push(g);
        true
    }

    // ------------------------------------------------------ undo persistence

    fn undo_file(dir: &Path, path: &Path) -> PathBuf {
        dir.join(format!("{:016x}", fnv(path.to_string_lossy().as_bytes())))
    }

    /// Store the undo history next to a hash of the saved text, so it is only
    /// picked up again if the file still has exactly that content.
    pub fn save_undo(&self, dir: &Path) {
        let Some(path) = &self.path else { return };
        let file = Self::undo_file(dir, path);
        if self.undo.is_empty() {
            let _ = std::fs::remove_file(file);
            return;
        }
        let mut out = Vec::new();
        let put = |out: &mut Vec<u8>, n: u64| out.extend_from_slice(&n.to_le_bytes());
        put(&mut out, fnv(self.contents().as_bytes()));
        let keep = &self.undo[self.undo.len().saturating_sub(500)..];
        put(&mut out, keep.len() as u64);
        for g in keep {
            for n in [g.before.line, g.before.col, g.after.line, g.after.col, g.edits.len()] {
                put(&mut out, n as u64);
            }
            for e in &g.edits {
                put(&mut out, e.at as u64);
                for s in [&e.removed, &e.inserted] {
                    put(&mut out, s.len() as u64);
                    out.extend_from_slice(s.as_bytes());
                }
            }
            if out.len() > 8_000_000 {
                return;
            }
        }
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(file, out);
    }

    pub fn load_undo(&mut self, dir: &Path) {
        let Some(path) = &self.path else { return };
        let Ok(data) = std::fs::read(Self::undo_file(dir, path)) else { return };
        let mut at = 0usize;
        let num = |at: &mut usize| -> Option<u64> {
            let b = data.get(*at..*at + 8)?;
            *at += 8;
            Some(u64::from_le_bytes(b.try_into().ok()?))
        };
        let mut parse = || -> Option<Vec<Group>> {
            if num(&mut at)? != fnv(self.contents().as_bytes()) {
                return None;
            }
            let mut groups = Vec::new();
            for i in 0..num(&mut at)? {
                let v: Vec<u64> = (0..5).map(|_| num(&mut at)).collect::<Option<_>>()?;
                let mut edits = Vec::new();
                for _ in 0..v[4] {
                    let pos = num(&mut at)? as usize;
                    let mut strs = Vec::new();
                    for _ in 0..2 {
                        let len = num(&mut at)? as usize;
                        strs.push(String::from_utf8(data.get(at..at + len)?.to_vec()).ok()?);
                        at += len;
                    }
                    let inserted = strs.pop()?;
                    edits.push(Edit { at: pos, removed: strs.pop()?, inserted });
                }
                groups.push(Group { id: i + 1, edits, before: Pos::new(v[0] as usize, v[1] as usize), after: Pos::new(v[2] as usize, v[3] as usize) });
            }
            Some(groups)
        };
        if let Some(groups) = parse() {
            self.seq = groups.len() as u64;
            self.undo = groups;
            self.saved_id = self.state_id();
        }
    }
}

pub fn fnv(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_and_positions() {
        let b = Buffer::from_text("ab\ncde\n");
        assert_eq!(b.line_count(), 2);
        assert_eq!(b.line_len(1), 3);
        assert_eq!(b.idx(Pos::new(1, 1)), 4);
        assert_eq!(b.pos(4), Pos::new(1, 1));
        assert_eq!(b.clamp(Pos::new(9, 9), true), Pos::new(1, 2));
        assert_eq!(b.contents(), "ab\ncde\n");
        assert_eq!(Buffer::from_text("x").contents(), "x");
        assert_eq!(Buffer::from_text("a\r\nb\r\n").contents(), "a\r\nb\r\n");
    }

    #[test]
    fn undo_redo_groups() {
        let mut b = Buffer::from_text("hello");
        assert!(!b.modified());
        b.insert(5, " world");
        b.insert(0, ">");
        b.cursor = Pos::new(0, 3);
        b.commit();
        b.remove(0, 1);
        b.commit();
        assert_eq!(b.rope.to_string(), "hello world");
        assert!(b.undo());
        assert_eq!(b.rope.to_string(), ">hello world");
        assert_eq!(b.cursor, Pos::new(0, 3));
        assert!(b.undo());
        assert_eq!(b.rope.to_string(), "hello");
        assert!(!b.modified());
        assert!(!b.undo());
        assert!(b.redo());
        assert!(b.redo());
        assert_eq!(b.rope.to_string(), "hello world");
        assert!(b.modified());
    }

    #[test]
    fn undo_history_survives_a_restart() {
        let dir = std::env::temp_dir().join(format!("natvim-test-{}", std::process::id()));
        let file = dir.join("f.txt");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&file, "one\n").unwrap();
        let mut b = Buffer::from_file(&file, 4, true).unwrap();
        b.insert(3, " two");
        b.save().unwrap();
        b.save_undo(&dir);
        let mut again = Buffer::from_file(&file, 4, true).unwrap();
        again.load_undo(&dir);
        assert!(!again.modified());
        assert!(again.undo());
        assert_eq!(again.contents(), "one\n");
        assert!(again.modified());
        std::fs::write(&file, "different\n").unwrap();
        let mut stale = Buffer::from_file(&file, 4, true).unwrap();
        stale.load_undo(&dir);
        assert!(!stale.undo());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn detects_indent_style() {
        let mut b = Buffer::from_text("fn a() {\n  x;\n}\n");
        b.detect_indent();
        assert_eq!(b.tab_width, 2);
        let mut t = Buffer::from_text("a:\n\tb\n");
        t.detect_indent();
        assert!(!t.expand_tab);
    }
}
