//! Cursor motions and text objects. Everything here only reads the buffer.

use crossterm::event::{KeyCode, KeyModifiers};

use super::Editor;
use crate::buffer::{Buffer, Pos};
use crate::core::keys::KeyCombo;
use crate::text;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MvKind {
    /// Up to but not including the target.
    Excl,
    /// Including the character at the target.
    Incl,
    /// Whole lines.
    Line,
}

#[derive(Clone, Copy, Debug)]
pub struct Mv {
    pub to: Pos,
    pub kind: MvKind,
}

fn class(c: char, big: bool) -> u8 {
    if c.is_whitespace() {
        0
    } else if big || c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
}

pub fn next_word(b: &Buffer, mut i: usize, big: bool) -> usize {
    let n = b.rope.len_chars();
    let ch = |i: usize| b.rope.char(i);
    if i >= n {
        return n;
    }
    let c0 = class(ch(i), big);
    if c0 != 0 {
        while i < n && class(ch(i), big) == c0 {
            i += 1;
        }
    }
    while i < n && class(ch(i), big) == 0 {
        // An empty line counts as a word.
        if ch(i) == '\n' && i + 1 < n && ch(i + 1) == '\n' {
            return i + 1;
        }
        i += 1;
    }
    i
}

pub fn word_end(b: &Buffer, mut i: usize, big: bool) -> usize {
    let n = b.rope.len_chars();
    if n == 0 {
        return 0;
    }
    let ch = |i: usize| b.rope.char(i);
    i = (i + 1).min(n - 1);
    while i < n - 1 && class(ch(i), big) == 0 {
        i += 1;
    }
    let c = class(ch(i), big);
    while i + 1 < n && class(ch(i + 1), big) == c {
        i += 1;
    }
    i
}

/// Last char of the run of same-class chars that `i` is in.
pub fn run_end(b: &Buffer, mut i: usize, big: bool) -> usize {
    let n = b.rope.len_chars();
    if i >= n {
        return i;
    }
    let c = class(b.rope.char(i), big);
    while i + 1 < n && class(b.rope.char(i + 1), big) == c {
        i += 1;
    }
    i
}

pub fn prev_word(b: &Buffer, mut i: usize, big: bool) -> usize {
    let ch = |i: usize| b.rope.char(i);
    if i == 0 {
        return 0;
    }
    i -= 1;
    while i > 0 && class(ch(i), big) == 0 {
        if ch(i) == '\n' && ch(i - 1) == '\n' {
            return i;
        }
        i -= 1;
    }
    let c = class(ch(i), big);
    while i > 0 && class(ch(i - 1), big) == c {
        i -= 1;
    }
    i
}

fn blank(b: &Buffer, line: usize) -> bool {
    b.line(line).trim().is_empty()
}

const PAIRS: [(char, char); 4] = [('(', ')'), ('[', ']'), ('{', '}'), ('<', '>')];

/// Position of the bracket matching the one at `at`.
pub fn matching(b: &Buffer, at: usize) -> Option<usize> {
    let n = b.rope.len_chars();
    if at >= n {
        return None;
    }
    let c = b.rope.char(at);
    let (open, close, forward) = PAIRS.iter().take(3).find_map(|(o, cl)| {
        if c == *o {
            Some((*o, *cl, true))
        } else if c == *cl {
            Some((*o, *cl, false))
        } else {
            None
        }
    })?;
    let mut depth = 0i32;
    let mut i = at;
    for _ in 0..200_000 {
        let ch = b.rope.char(i);
        if ch == open {
            depth += 1;
        } else if ch == close {
            depth -= 1;
        }
        if depth == 0 {
            return Some(i);
        }
        if forward {
            i += 1;
            if i >= n {
                return None;
            }
        } else {
            if i == 0 {
                return None;
            }
            i -= 1;
        }
    }
    None
}

/// The innermost `open`..`close` pair around `at`, as indices of the two brackets.
fn enclosing(b: &Buffer, at: usize, open: char, close: char) -> Option<(usize, usize)> {
    let n = b.rope.len_chars();
    if n == 0 {
        return None;
    }
    let mut i = at.min(n - 1);
    let mut depth = 0i32;
    if b.rope.char(i) == close && i > 0 {
        i -= 1;
        if b.rope.char(at.min(n - 1)) == open {
            i += 1;
        }
    }
    for _ in 0..200_000 {
        let ch = b.rope.char(i);
        if ch == close && open != close {
            depth += 1;
        } else if ch == open {
            if depth == 0 {
                break;
            }
            depth -= 1;
        }
        if i == 0 {
            return None;
        }
        i -= 1;
    }
    let start = i;
    let mut depth = 0i32;
    let mut j = start;
    while j < n {
        let ch = b.rope.char(j);
        if ch == open {
            depth += 1;
        } else if ch == close {
            depth -= 1;
            if depth == 0 {
                return Some((start, j));
            }
        }
        j += 1;
    }
    None
}

/// A text object as a char range. `lines` marks whole-line objects and
/// `block` an inner bracket object that spans its own lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Obj {
    pub start: usize,
    pub end: usize,
    pub lines: bool,
    pub block: bool,
}

pub fn text_object(b: &Buffer, around: bool, what: char) -> Option<Obj> {
    let cur = b.cursor;
    let at = b.idx(cur);
    let obj = |start, end| Some(Obj { start, end, lines: false, block: false });
    match what {
        'w' | 'W' => {
            let big = what == 'W';
            let line: Vec<char> = b.line(cur.line).chars().collect();
            if line.is_empty() {
                return None;
            }
            let col = cur.col.min(line.len() - 1);
            let cl = class(line[col], big);
            let mut s = col;
            while s > 0 && class(line[s - 1], big) == cl {
                s -= 1;
            }
            let mut e = col + 1;
            while e < line.len() && class(line[e], big) == cl {
                e += 1;
            }
            if around {
                let before = e;
                while e < line.len() && line[e].is_whitespace() && cl != 0 {
                    e += 1;
                }
                if e == before {
                    while s > 0 && line[s - 1].is_whitespace() && cl != 0 {
                        s -= 1;
                    }
                }
            }
            let base = b.line_start(cur.line);
            obj(base + s, base + e)
        }
        '"' | '\'' | '`' => {
            let line: Vec<char> = b.line(cur.line).chars().collect();
            let mut quotes = Vec::new();
            let mut i = 0;
            while i < line.len() {
                if line[i] == '\\' {
                    i += 2;
                    continue;
                }
                if line[i] == what {
                    quotes.push(i);
                }
                i += 1;
            }
            let pair = quotes.chunks_exact(2).find(|p| p[1] >= cur.col)?;
            let base = b.line_start(cur.line);
            if around { obj(base + pair[0], base + pair[1] + 1) } else { obj(base + pair[0] + 1, base + pair[1]) }
        }
        '(' | ')' | 'b' | '[' | ']' | '{' | '}' | 'B' | '<' | '>' => {
            let (open, close) = match what {
                '(' | ')' | 'b' => ('(', ')'),
                '[' | ']' => ('[', ']'),
                '{' | '}' | 'B' => ('{', '}'),
                _ => ('<', '>'),
            };
            let (s, e) = enclosing(b, at, open, close)?;
            if around {
                return obj(s, e + 1);
            }
            let (mut is, mut ie) = (s + 1, e);
            let mut block = false;
            if is < ie && b.rope.char(is) == '\n' {
                is += 1;
                let close_pos = b.pos(e);
                if b.line(close_pos.line).chars().take(close_pos.col).all(char::is_whitespace) && close_pos.line > 0 {
                    ie = b.idx(Pos::new(close_pos.line - 1, usize::MAX));
                    block = true;
                }
            }
            Some(Obj { start: is, end: ie.max(is), lines: false, block })
        }
        'p' => {
            let kind = blank(b, cur.line);
            let (mut s, mut e) = (cur.line, cur.line);
            while s > 0 && blank(b, s - 1) == kind {
                s -= 1;
            }
            while e < b.last_line() && blank(b, e + 1) == kind {
                e += 1;
            }
            if around {
                while e < b.last_line() && blank(b, e + 1) != kind {
                    e += 1;
                }
            }
            Some(Obj { start: b.line_start(s), end: b.idx(Pos::new(e, usize::MAX)), lines: true, block: false })
        }
        _ => None,
    }
}

impl Editor {
    /// Cell column of the cursor within its display row.
    fn row_x(&self, b: &Buffer, p: Pos) -> usize {
        let line = b.line(p.line);
        match self.wrap_width {
            Some(w) => {
                let segs = text::wrap(&line, w, b.tab_width);
                let seg = segs[text::row_of(&segs, p.col)];
                seg.indent + text::x_of(&line, p.col, b.tab_width) - text::x_of(&line, seg.start, b.tab_width)
            }
            None => text::x_of(&line, p.col, b.tab_width),
        }
    }

    /// Move `n` buffer lines up or down, keeping the wanted column.
    pub(super) fn vertical(&mut self, b: &mut Buffer, n: usize, down: bool) -> Pos {
        let want = b.want_x.unwrap_or_else(|| text::x_of(&b.line(b.cursor.line), b.cursor.col, b.tab_width));
        b.want_x = Some(want);
        self.keep_want = true;
        let mut line = b.snap(b.cursor.line);
        for _ in 0..n {
            match if down { b.next_visible(line) } else { b.prev_visible(line) } {
                Some(l) => line = l,
                None => break,
            }
        }
        Pos::new(line, text::col_at_x(&b.line(line), want, b.tab_width))
    }

    /// Move one display row (a wrapped line counts as several).
    pub(super) fn display_vertical(&mut self, b: &mut Buffer, down: bool) -> Pos {
        let Some(w) = self.wrap_width else { return self.vertical(b, 1, down) };
        let cur = b.cursor;
        let want = b.want_x.unwrap_or_else(|| self.row_x(b, cur));
        b.want_x = Some(want);
        self.keep_want = true;
        let place = |b: &Buffer, line: usize, last_row: bool, row: Option<usize>| {
            let s = b.line(line);
            let segs = text::wrap(&s, w, b.tab_width);
            let r = row.unwrap_or(if last_row { segs.len() - 1 } else { 0 });
            let seg = segs[r];
            let x = text::x_of(&s, seg.start, b.tab_width) + want.saturating_sub(seg.indent);
            let max = if r + 1 < segs.len() { seg.end.saturating_sub(1) } else { seg.end };
            Pos::new(line, text::col_at_x(&s, x, b.tab_width).clamp(seg.start, max.max(seg.start)))
        };
        let s = b.line(cur.line);
        let segs = text::wrap(&s, w, b.tab_width);
        let r = text::row_of(&segs, cur.col);
        if down {
            if r + 1 < segs.len() && b.fold_at(cur.line).is_none() {
                place(b, cur.line, false, Some(r + 1))
            } else {
                match b.next_visible(cur.line) {
                    Some(l) => place(b, l, false, None),
                    None => cur,
                }
            }
        } else if r > 0 {
            place(b, cur.line, false, Some(r - 1))
        } else {
            match b.prev_visible(cur.line) {
                Some(l) if b.fold_at(l).is_some() => place(b, l, false, None),
                Some(l) => place(b, l, true, None),
                None => cur,
            }
        }
    }

    pub(super) fn find_char(&self, b: &Buffer, kind: char, target: char, n: usize) -> Option<Mv> {
        let line: Vec<char> = b.line(b.cursor.line).chars().collect();
        let mut col = b.cursor.col;
        let forward = kind == 'f' || kind == 't';
        for i in 0..n {
            // Repeating t/T must skip the character it is already next to.
            let skip = if kind == 't' && i == 0 && line.get(col + 1) == Some(&target) { 2 } else { 1 };
            let found = if forward {
                (col + skip..line.len()).find(|c| line[*c] == target)
            } else {
                let skip = if kind == 'T' && i == 0 && col > 0 && line.get(col - 1) == Some(&target) { 2 } else { 1 };
                (0..col.saturating_sub(skip - 1)).rev().find(|c| line[*c] == target)
            };
            col = found?;
        }
        let (col, kind) = match kind {
            'f' => (col, MvKind::Incl),
            't' => (col - 1, MvKind::Incl),
            'F' => (col, MvKind::Excl),
            _ => (col + 1, MvKind::Excl),
        };
        Some(Mv { to: Pos::new(b.cursor.line, col), kind })
    }

    /// Resolve a motion key. `n` is the count, `counted` whether one was typed.
    pub(super) fn motion(&mut self, b: &mut Buffer, k: KeyCombo, n: usize, counted: bool) -> Option<Mv> {
        let cur = b.cursor;
        let at = b.idx(cur);
        let excl = |to| Some(Mv { to, kind: MvKind::Excl });
        let incl = |to| Some(Mv { to, kind: MvKind::Incl });
        let line = |to| Some(Mv { to, kind: MvKind::Line });
        let ctrl = k.mods == KeyModifiers::CONTROL;
        let plain = k.mods.is_empty();
        let first = |b: &Buffer, l: usize| Pos::new(l, b.first_nonblank(l));
        let page = self.page.max(2);
        match k.code {
            KeyCode::Char('h') | KeyCode::Left | KeyCode::Backspace if plain => excl(Pos::new(cur.line, cur.col.saturating_sub(n))),
            KeyCode::Char('l') | KeyCode::Right | KeyCode::Char(' ') if plain => excl(Pos::new(cur.line, (cur.col + n).min(b.line_len(cur.line)))),
            KeyCode::Char('j') | KeyCode::Down if plain => {
                if !counted && self.op.is_none() && self.wrap_width.is_some() {
                    excl(self.display_vertical(b, true))
                } else {
                    line(self.vertical(b, n, true))
                }
            }
            KeyCode::Char('k') | KeyCode::Up if plain => {
                if !counted && self.op.is_none() && self.wrap_width.is_some() {
                    excl(self.display_vertical(b, false))
                } else {
                    line(self.vertical(b, n, false))
                }
            }
            KeyCode::Char('0') | KeyCode::Home if plain => excl(Pos::new(cur.line, 0)),
            KeyCode::Char('^') if plain => excl(first(b, cur.line)),
            KeyCode::Char('$') | KeyCode::End if plain => {
                let l = (cur.line + n - 1).min(b.last_line());
                b.want_x = Some(usize::MAX / 2);
                self.keep_want = true;
                excl(Pos::new(l, b.line_len(l)))
            }
            KeyCode::Char(c @ ('w' | 'W')) if plain => {
                let mut i = at;
                for _ in 0..n {
                    i = next_word(b, i, c == 'W');
                }
                excl(b.pos(i))
            }
            KeyCode::Right if ctrl => excl(b.pos(next_word(b, at, false))),
            KeyCode::Left if ctrl => excl(b.pos(prev_word(b, at, false))),
            KeyCode::Char(c @ ('b' | 'B')) if plain => {
                let mut i = at;
                for _ in 0..n {
                    i = prev_word(b, i, c == 'B');
                }
                excl(b.pos(i))
            }
            KeyCode::Char(c @ ('e' | 'E')) if plain => {
                let mut i = at;
                for _ in 0..n {
                    i = word_end(b, i, c == 'E');
                }
                incl(b.pos(i))
            }
            KeyCode::Char('G') if plain => {
                let l = if counted { (n - 1).min(b.last_line()) } else { b.last_line() };
                line(first(b, b.snap(l)))
            }
            KeyCode::Home if ctrl => line(Pos::new(0, 0)),
            KeyCode::End if ctrl => line(b.end()),
            KeyCode::Enter | KeyCode::Char('+') if plain => {
                let l = self.vertical(b, n, true).line;
                line(first(b, l))
            }
            KeyCode::Char('-') if plain => {
                let l = self.vertical(b, n, false).line;
                line(first(b, l))
            }
            KeyCode::Char('}') if plain => {
                let mut l = cur.line;
                for _ in 0..n {
                    while l < b.last_line() && blank(b, l) {
                        l += 1;
                    }
                    while l < b.last_line() && !blank(b, l) {
                        l += 1;
                    }
                }
                excl(if blank(b, l) { Pos::new(l, 0) } else { Pos::new(l, b.line_len(l)) })
            }
            KeyCode::Char('{') if plain => {
                let mut l = cur.line;
                for _ in 0..n {
                    while l > 0 && blank(b, l) {
                        l -= 1;
                    }
                    while l > 0 && !blank(b, l) {
                        l -= 1;
                    }
                }
                excl(Pos::new(l, 0))
            }
            KeyCode::Char('%') if plain => {
                let s: Vec<char> = b.line(cur.line).chars().collect();
                let col = (cur.col..s.len()).find(|c| "()[]{}".contains(s[*c]))?;
                incl(b.pos(matching(b, b.idx(Pos::new(cur.line, col)))?))
            }
            KeyCode::Char(';') if plain => {
                let (kind, target) = self.last_find?;
                self.find_char(b, kind, target, n)
            }
            KeyCode::Char(c @ ('n' | 'N')) if plain => {
                let forward = (c == 'n') == self.search.forward;
                self.search.shown = true;
                let mut p = cur;
                for _ in 0..n {
                    p = self.search.find(b, p, forward)?;
                }
                excl(p)
            }
            KeyCode::Char(c @ ('*' | '#')) if plain => {
                let o = text_object(b, false, 'w')?;
                let word = b.text(o.start, o.end);
                if !word.chars().all(|c| c.is_alphanumeric() || c == '_') {
                    return None;
                }
                self.search.set(&format!(r"\b{}\b", regex::escape(&word)), c == '*');
                excl(self.search.find(b, b.pos(o.start), c == '*')?)
            }
            KeyCode::Char('d') if ctrl => line(self.vertical(b, page / 2, true)),
            KeyCode::Char('u') if ctrl => line(self.vertical(b, page / 2, false)),
            KeyCode::Char('f') if ctrl => line(self.vertical(b, page - 1, true)),
            KeyCode::PageDown => line(self.vertical(b, page - 1, true)),
            KeyCode::PageUp => line(self.vertical(b, page - 1, false)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obj(text: &str, col: usize, around: bool, what: char) -> Option<String> {
        let mut b = Buffer::from_text(text);
        b.cursor = Pos::new(0, col);
        text_object(&b, around, what).map(|o| b.text(o.start, o.end))
    }

    #[test]
    fn word_motions() {
        let b = Buffer::from_text("foo.bar  baz\n\nqux");
        assert_eq!(next_word(&b, 0, false), 3);
        assert_eq!(next_word(&b, 0, true), 9);
        assert_eq!(next_word(&b, 9, false), 13);
        assert_eq!(next_word(&b, 13, false), 14);
        assert_eq!(word_end(&b, 0, false), 2);
        assert_eq!(word_end(&b, 2, false), 3);
        assert_eq!(prev_word(&b, 9, false), 4);
        assert_eq!(prev_word(&b, 14, false), 13);
    }

    #[test]
    fn text_objects() {
        assert_eq!(obj("foo bar baz", 5, false, 'w').unwrap(), "bar");
        assert_eq!(obj("foo bar baz", 5, true, 'w').unwrap(), "bar ");
        assert_eq!(obj("foo bar", 5, true, 'w').unwrap(), " bar");
        assert_eq!(obj(r#"a "b c" d"#, 4, false, '"').unwrap(), "b c");
        assert_eq!(obj(r#"a "b c" d"#, 0, true, '"').unwrap(), "\"b c\"");
        assert_eq!(obj("f(a, (b))", 3, false, '(').unwrap(), "a, (b)");
        assert_eq!(obj("f(a, (b))", 6, true, ')').unwrap(), "(b)");
        assert_eq!(obj("f(a, (b))", 1, false, 'b').unwrap(), "a, (b)");
        assert_eq!(obj("x[1]", 0, false, '['), None);
    }

    #[test]
    fn matches_brackets() {
        let b = Buffer::from_text("a(b[c]{d})e");
        assert_eq!(matching(&b, 1), Some(9));
        assert_eq!(matching(&b, 9), Some(1));
        assert_eq!(matching(&b, 3), Some(5));
        assert_eq!(matching(&b, 0), None);
    }
}
