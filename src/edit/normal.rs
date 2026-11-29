//! Normal and visual mode: counts, operators, and the commands built on them.

use crossterm::event::{KeyCode, KeyModifiers};

use super::motion::{run_end, text_object, word_end, Mv, MvKind};
use super::{Editor, Mode, Outcome};
use crate::buffer::{Buffer, Pos};
use crate::core::keys::KeyCombo;
use crate::fold;

fn flip_case(c: char, how: char) -> String {
    match how {
        'u' => c.to_lowercase().collect(),
        'U' => c.to_uppercase().collect(),
        _ if c.is_uppercase() => c.to_lowercase().collect(),
        _ => c.to_uppercase().collect(),
    }
}

impl Editor {
    fn n(&self) -> usize {
        self.count.unwrap_or(1) * self.op_count.unwrap_or(1)
    }

    fn counted(&self) -> bool {
        self.count.is_some() || self.op_count.is_some()
    }

    fn digit(&mut self, k: KeyCombo) -> bool {
        let Some(c) = k.text().filter(char::is_ascii_digit) else { return false };
        let slot = if self.op.is_some() { &mut self.op_count } else { &mut self.count };
        if c == '0' && slot.is_none() {
            return false;
        }
        *slot = Some((slot.unwrap_or(0) * 10 + c.to_digit(10).unwrap_or(0) as usize).min(99_999));
        true
    }

    fn go(&mut self, b: &mut Buffer, mv: Mv) {
        match self.op {
            Some(op) => self.apply_op(b, op, mv),
            None => {
                let line = if mv.kind == MvKind::Line { b.snap(mv.to.line) } else { mv.to.line };
                b.cursor = b.clamp(Pos::new(line, mv.to.col), true);
            }
        }
        self.reset();
    }

    fn apply_op(&mut self, b: &mut Buffer, op: char, mv: Mv) {
        let (lo, hi) = (b.cursor.min(mv.to), b.cursor.max(mv.to));
        if mv.kind == MvKind::Line {
            return self.op_lines(b, op, lo.line, hi.line);
        }
        let s = b.idx(lo);
        let mut e = b.idx(hi);
        if mv.kind == MvKind::Incl && hi.col < b.line_len(hi.line) {
            e += 1;
        }
        // A motion that stops at the start of a later line leaves that line alone.
        if mv.kind == MvKind::Excl && hi.col == 0 && hi.line > lo.line {
            e = b.idx(Pos::new(hi.line - 1, usize::MAX));
        }
        self.op_range(b, op, s, e.max(s));
    }

    fn op_range(&mut self, b: &mut Buffer, op: char, s: usize, e: usize) {
        match op {
            'd' | 'c' => {
                if e > s {
                    let cut = b.remove(s, e);
                    self.clip.set(cut);
                }
                b.cursor = b.pos(s);
                if op == 'c' {
                    self.mode = Mode::Insert;
                }
            }
            'y' => {
                self.clip.set(b.text(s, e));
                b.cursor = b.pos(s);
            }
            '>' | '<' => {
                let (l1, l2) = (b.pos(s).line, b.pos(e.saturating_sub(1).max(s)).line);
                self.indent_lines(b, l1, l2, op == '<', 1);
                b.cursor = Pos::new(l1, b.first_nonblank(l1));
            }
            '~' | 'u' | 'U' => {
                let new: String = b.text(s, e).chars().map(|c| flip_case(c, op)).collect();
                b.replace(s, e, &new);
                b.cursor = b.pos(s);
            }
            _ => {}
        }
    }

    fn op_lines(&mut self, b: &mut Buffer, op: char, l1: usize, l2: usize) {
        let l1 = b.snap(l1);
        let l2 = b.fold_at(l2).map(|f| f.1).unwrap_or(l2).min(b.last_line());
        let s = b.line_start(l1);
        let e = b.idx(Pos::new(l2, usize::MAX));
        match op {
            'y' => {
                self.clip.set(format!("{}\n", b.text(s, e)));
                b.cursor = b.clamp(Pos::new(l1, b.cursor.col), true);
            }
            'd' => {
                self.clip.set(format!("{}\n", b.text(s, e)));
                if l2 < b.last_line() {
                    b.remove(s, e + 1);
                } else if l1 > 0 {
                    b.remove(s - 1, e);
                } else {
                    b.remove(s, e);
                }
                let l = l1.min(b.last_line());
                b.cursor = Pos::new(l, b.first_nonblank(l));
            }
            'c' => {
                self.clip.set(format!("{}\n", b.text(s, e)));
                let indent = b.line(l1).chars().take_while(|c| *c == ' ' || *c == '\t').count();
                b.remove(s + indent, e);
                b.cursor = Pos::new(l1, indent);
                self.mode = Mode::Insert;
            }
            '>' | '<' => {
                self.indent_lines(b, l1, l2, op == '<', 1);
                b.cursor = Pos::new(l1, b.first_nonblank(l1));
            }
            '~' | 'u' | 'U' => self.op_range(b, op, s, e),
            _ => {}
        }
    }

    /// Paste `text` after (or before) the cursor, `n` times.
    pub(super) fn put(&mut self, b: &mut Buffer, text: &str, before: bool, n: usize) {
        if text.is_empty() {
            return;
        }
        let cur = b.cursor;
        if let Some(body) = text.strip_suffix('\n') {
            let lines = vec![body; n].join("\n");
            if before {
                let line = b.snap(cur.line);
                b.insert(b.line_start(line), &format!("{lines}\n"));
                b.cursor = Pos::new(line, b.first_nonblank(line));
            } else {
                let line = b.fold_at(cur.line).map(|f| f.1).unwrap_or(cur.line);
                b.insert(b.idx(Pos::new(line, usize::MAX)), &format!("\n{lines}"));
                b.cursor = Pos::new(line + 1, b.first_nonblank(line + 1));
            }
        } else {
            let t = text.repeat(n);
            let at = b.idx(cur) + usize::from(!before && b.line_len(cur.line) > 0);
            b.insert(at, &t);
            b.cursor = b.pos(at + t.chars().count() - 1);
        }
    }

    fn join(&mut self, b: &mut Buffer, line: usize) {
        if line >= b.last_line() {
            return;
        }
        let e = b.idx(Pos::new(line, usize::MAX));
        let next = b.line(line + 1);
        let ws = next.chars().take_while(|c| c.is_whitespace()).count();
        b.remove(e, e + 1 + ws);
        let cur = b.line(line);
        let rest = next.trim_start();
        if !cur.is_empty() && !cur.ends_with(' ') && !rest.is_empty() && !rest.starts_with(')') {
            b.insert(e, " ");
        }
        b.cursor = b.pos(e);
    }

    fn open_line(&mut self, b: &mut Buffer, above: bool) {
        let cur = b.cursor;
        let line = b.line(cur.line);
        let mut indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        if above {
            let at = b.line_start(b.snap(cur.line));
            b.insert(at, &format!("{indent}\n"));
            b.cursor = Pos::new(b.pos(at).line, indent.chars().count());
        } else {
            if line.trim_end().ends_with(['{', '[', '(']) {
                indent.push_str(&b.indent_unit());
            }
            let l = b.fold_at(cur.line).map(|f| f.1).unwrap_or(cur.line);
            b.insert(b.idx(Pos::new(l, usize::MAX)), &format!("\n{indent}"));
            b.cursor = Pos::new(l + 1, indent.chars().count());
        }
        self.mode = Mode::Insert;
    }

    fn scroll_cmd(&mut self, b: &mut Buffer, c: char) {
        let line = b.cursor.line;
        match c {
            'z' => b.top = line.saturating_sub(self.page / 2),
            't' => b.top = line,
            'b' => b.top = (line + 1).saturating_sub(self.page),
            'a' => {
                fold::toggle(b, line);
            }
            'o' => {
                let s = b.snap(line);
                b.closed_folds.remove(&s);
            }
            'c' => {
                if b.fold_at(line).is_none() {
                    fold::toggle(b, line);
                }
            }
            'R' => fold::set_all(b, false),
            'M' => fold::set_all(b, true),
            _ => return,
        }
        b.top_sub = 0;
    }

    pub(super) fn normal(&mut self, b: &mut Buffer, k: KeyCombo) -> Outcome {
        let n = self.n();
        let cur = b.cursor;

        if let Some(p) = self.prefix.take() {
            let Some(c) = k.text() else {
                self.reset();
                return Outcome::None;
            };
            match p {
                'f' | 't' | 'F' | 'T' => {
                    self.last_find = Some((p, c));
                    match self.find_char(b, p, c, n) {
                        Some(mv) => self.go(b, mv),
                        None => self.reset(),
                    }
                }
                'r' => {
                    if cur.col + n <= b.line_len(cur.line) {
                        let at = b.idx(cur);
                        b.replace(at, at + n, &c.to_string().repeat(n));
                        b.cursor = Pos::new(cur.line, cur.col + n - 1);
                    }
                    self.reset();
                }
                'g' => match c {
                    'g' => {
                        let l = if self.counted() { (n - 1).min(b.last_line()) } else { 0 };
                        self.go(b, Mv { to: Pos::new(l, b.first_nonblank(l)), kind: MvKind::Line });
                    }
                    'j' | 'k' => {
                        let to = self.display_vertical(b, c == 'j');
                        self.go(b, Mv { to, kind: MvKind::Excl });
                    }
                    _ => self.reset(),
                },
                'z' => {
                    self.scroll_cmd(b, c);
                    self.reset();
                }
                'Z' => {
                    self.reset();
                    return match c {
                        'Z' => Outcome::Ex("x".into()),
                        'Q' => Outcome::Ex("q!".into()),
                        _ => Outcome::None,
                    };
                }
                'i' | 'a' => {
                    if let (Some(op), Some(o)) = (self.op, text_object(b, p == 'a', c)) {
                        if o.lines {
                            let (l1, l2) = (b.pos(o.start).line, b.pos(o.end).line);
                            self.op_lines(b, op, l1, l2);
                        } else {
                            // Deleting the inside of a block takes its lines away whole.
                            let end = if o.block && op == 'd' { o.end + 1 } else { o.end };
                            self.op_range(b, op, o.start, end);
                        }
                    }
                    self.reset();
                }
                _ => self.reset(),
            }
            return Outcome::None;
        }

        if k.code == KeyCode::Esc {
            self.reset();
            self.search.shown = false;
            return Outcome::None;
        }
        if self.digit(k) {
            return Outcome::None;
        }

        if let Some(op) = self.op {
            match k.text() {
                Some(c) if c == op => {
                    let to = Pos::new((cur.line + n - 1).min(b.last_line()), cur.col);
                    self.go(b, Mv { to, kind: MvKind::Line });
                }
                Some(c @ ('i' | 'a')) => self.prefix = Some(c),
                Some(c @ ('f' | 't' | 'F' | 'T' | 'g')) => self.prefix = Some(c),
                // cw changes to the end of the word, not up to the next one.
                Some(c @ ('w' | 'W')) if op == 'c' && b.char_at(cur).is_some_and(|ch| !ch.is_whitespace()) => {
                    let big = c == 'W';
                    let mut i = run_end(b, b.idx(cur), big);
                    for _ in 1..n {
                        i = word_end(b, i, big);
                    }
                    self.go(b, Mv { to: b.pos(i), kind: MvKind::Incl });
                }
                _ => match self.motion(b, k, n, self.counted()) {
                    Some(mv) => self.go(b, mv),
                    None => self.reset(),
                },
            }
            return Outcome::None;
        }

        let ctrl = k.mods == KeyModifiers::CONTROL;
        if ctrl && k.code == KeyCode::Char('r') {
            for _ in 0..n {
                b.redo();
            }
            self.skip_dot = true;
            self.reset();
            return Outcome::None;
        }

        let Some(c) = k.text() else {
            return match self.motion(b, k, n, self.counted()) {
                Some(mv) => {
                    self.go(b, mv);
                    Outcome::None
                }
                None => {
                    self.reset();
                    Outcome::Unhandled
                }
            };
        };
        if c == self.leader {
            self.reset();
            return Outcome::Leader;
        }
        // Shorthands for an operator plus a motion.
        let alias = |me: &mut Self, b: &mut Buffer, op: char, key: char| {
            me.op = Some(op);
            if key == op {
                let to = Pos::new((b.cursor.line + n - 1).min(b.last_line()), b.cursor.col);
                me.go(b, Mv { to, kind: MvKind::Line });
            } else {
                match me.motion(b, KeyCombo::ch(key), n, me.counted()) {
                    Some(mv) => me.go(b, mv),
                    None => me.reset(),
                }
            }
        };
        match c {
            'd' | 'c' | 'y' | '>' | '<' => self.op = Some(c),
            'f' | 't' | 'F' | 'T' | 'r' | 'g' | 'z' | 'Z' => self.prefix = Some(c),
            'x' => alias(self, b, 'd', 'l'),
            'X' => alias(self, b, 'd', 'h'),
            'D' => alias(self, b, 'd', '$'),
            'C' => alias(self, b, 'c', '$'),
            's' => alias(self, b, 'c', 'l'),
            'S' => alias(self, b, 'c', 'c'),
            'Y' => alias(self, b, 'y', 'y'),
            ':' => {
                let range = if self.count.is_some() { format!(":.,.+{}", n - 1) } else { ":".to_string() };
                self.reset();
                return Outcome::Cmdline(range);
            }
            '/' | '?' => {
                self.reset();
                return Outcome::Search(c == '/');
            }
            'i' => self.mode = Mode::Insert,
            'a' => {
                b.cursor.col = (cur.col + 1).min(b.line_len(cur.line));
                self.mode = Mode::Insert;
            }
            'I' => {
                b.cursor.col = b.first_nonblank(cur.line);
                self.mode = Mode::Insert;
            }
            'A' => {
                b.cursor.col = b.line_len(cur.line);
                self.mode = Mode::Insert;
            }
            'o' => self.open_line(b, false),
            'O' => self.open_line(b, true),
            'J' => {
                for _ in 0..n.max(2) - 1 {
                    self.join(b, b.cursor.line);
                }
            }
            'p' | 'P' => {
                let text = self.clip.get();
                self.put(b, &text, c == 'P', n);
            }
            'u' => {
                for _ in 0..n {
                    b.undo();
                }
                self.skip_dot = true;
            }
            '.' => self.repeat_last(b),
            '~' => {
                let len = b.line_len(cur.line);
                let e = (cur.col + n).min(len);
                if e > cur.col {
                    let at = b.idx(cur);
                    self.op_range(b, '~', at, at + e - cur.col);
                    b.cursor = Pos::new(cur.line, e.min(len.saturating_sub(1)));
                }
            }
            'v' | 'V' => {
                b.anchor = Some(cur);
                self.mode = if c == 'v' { Mode::Visual } else { Mode::VisualLine };
            }
            '\\' => {
                fold::toggle(b, cur.line);
            }
            _ => {
                return match self.motion(b, k, n, self.counted()) {
                    Some(mv) => {
                        self.go(b, mv);
                        Outcome::None
                    }
                    None => {
                        self.reset();
                        Outcome::Unhandled
                    }
                };
            }
        }
        if !matches!(c, 'd' | 'c' | 'y' | '>' | '<' | 'f' | 't' | 'F' | 'T' | 'r' | 'g' | 'z' | 'Z') {
            self.count = None;
            self.op_count = None;
        }
        Outcome::None
    }

    pub(super) fn visual(&mut self, b: &mut Buffer, k: KeyCombo) -> Outcome {
        let n = self.n();
        let Some(anchor) = b.anchor else {
            self.rest(b);
            return Outcome::None;
        };
        let (lo, hi) = (anchor.min(b.cursor), anchor.max(b.cursor));
        let linewise = self.mode == Mode::VisualLine;

        if let Some(p) = self.prefix.take() {
            let Some(c) = k.text() else {
                self.reset();
                return Outcome::None;
            };
            match p {
                'f' | 't' | 'F' | 'T' => {
                    self.last_find = Some((p, c));
                    if let Some(mv) = self.find_char(b, p, c, n) {
                        b.cursor = b.clamp(mv.to, true);
                    }
                }
                'g' if c == 'g' => b.cursor = Pos::new(0, 0),
                'z' => self.scroll_cmd(b, c),
                'i' | 'a' => {
                    if let Some(o) = text_object(b, p == 'a', c) {
                        b.anchor = Some(b.pos(o.start));
                        b.cursor = b.pos(o.end.saturating_sub(1).max(o.start));
                        if o.lines {
                            self.mode = Mode::VisualLine;
                        }
                    }
                }
                'r' => {
                    if let Some((s, e)) = self.selection(b) {
                        let new: String = b.text(s, e).chars().map(|ch| if ch == '\n' { ch } else { c }).collect();
                        b.replace(s, e, &new);
                        b.cursor = b.pos(s);
                        self.rest(b);
                    }
                }
                _ => {}
            }
            self.reset();
            return Outcome::None;
        }

        if k.code == KeyCode::Esc {
            self.rest(b);
            return Outcome::None;
        }
        if self.digit(k) {
            return Outcome::None;
        }
        let Some(c) = k.text() else {
            return match self.motion(b, k, n, self.counted()) {
                Some(mv) => {
                    b.cursor = b.clamp(Pos::new(if mv.kind == MvKind::Line { b.snap(mv.to.line) } else { mv.to.line }, mv.to.col), true);
                    self.reset();
                    Outcome::None
                }
                None => Outcome::Unhandled,
            };
        };
        if c == self.leader {
            return Outcome::Leader;
        }
        let op = match c {
            'd' | 'x' => Some(('d', linewise)),
            'D' | 'X' => Some(('d', true)),
            'c' | 's' => Some(('c', linewise)),
            'C' | 'S' => Some(('c', true)),
            'y' => Some(('y', linewise)),
            'Y' => Some(('y', true)),
            '>' | '<' | '~' | 'u' | 'U' => Some((c, linewise)),
            _ => None,
        };
        if let Some((op, lines)) = op {
            let (s, e) = self.selection(b).unwrap_or((0, 0));
            self.last_visual = (lo.line, hi.line);
            self.mode = Mode::Normal;
            b.anchor = None;
            b.cursor = lo;
            if lines {
                self.op_lines(b, op, lo.line, hi.line);
            } else {
                self.op_range(b, op, s, e);
            }
            self.reset();
            return Outcome::None;
        }
        match c {
            'v' | 'V' => {
                let target = if c == 'v' { Mode::Visual } else { Mode::VisualLine };
                if self.mode == target {
                    self.rest(b);
                } else {
                    self.mode = target;
                }
            }
            'o' => {
                b.anchor = Some(b.cursor);
                b.cursor = anchor;
            }
            'f' | 't' | 'F' | 'T' | 'g' | 'z' | 'i' | 'a' | 'r' => {
                self.prefix = Some(c);
                return Outcome::None;
            }
            'J' => {
                self.rest(b);
                b.cursor = lo;
                for _ in 0..(hi.line - lo.line).max(1) {
                    self.join(b, lo.line);
                }
            }
            'p' | 'P' => {
                let text = self.clip.get();
                if let Some((s, e)) = self.selection(b) {
                    let e = if linewise && e > s && b.text(e - 1, e) == "\n" { e - 1 } else { e };
                    b.replace(s, e, text.strip_suffix('\n').unwrap_or(&text));
                    b.cursor = b.pos(s);
                }
                self.rest(b);
            }
            ':' => {
                self.last_visual = (lo.line, hi.line);
                self.rest(b);
                return Outcome::Cmdline(":'<,'>".into());
            }
            '/' | '?' => return Outcome::Search(c == '/'),
            _ => {
                return match self.motion(b, k, n, self.counted()) {
                    Some(mv) => {
                        b.cursor = b.clamp(Pos::new(if mv.kind == MvKind::Line { b.snap(mv.to.line) } else { mv.to.line }, mv.to.col), true);
                        self.reset();
                        Outcome::None
                    }
                    None => {
                        self.reset();
                        Outcome::Unhandled
                    }
                };
            }
        }
        self.reset();
        Outcome::None
    }
}
