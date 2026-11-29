//! Typing: vim's insert mode and the CUA mode share everything here except
//! selection handling and the Ctrl shortcuts.

use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyModifiers};

use super::motion::{next_word, prev_word};
use super::{Editor, Mode, Outcome};
use crate::buffer::{Buffer, Pos};
use crate::core::keys::KeyCombo;
use crate::text;

fn closer(c: char) -> Option<char> {
    match c {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        '"' | '\'' | '`' => Some(c),
        _ => None,
    }
}

impl Editor {
    fn drop_selection(&mut self, b: &mut Buffer) -> bool {
        if self.mode != Mode::Cua {
            return false;
        }
        match self.selection(b) {
            Some((s, e)) => {
                b.remove(s, e);
                b.cursor = b.pos(s);
                b.anchor = None;
                true
            }
            None => {
                b.anchor = None;
                false
            }
        }
    }

    fn leave_insert(&mut self, b: &mut Buffer) {
        b.commit();
        self.mode = Mode::Normal;
        b.cursor.col = b.cursor.col.saturating_sub(1);
    }

    fn type_char(&mut self, b: &mut Buffer, c: char) {
        self.drop_selection(b);
        let cur = b.cursor;
        let at = b.idx(cur);
        let prev = (cur.col > 0).then(|| b.rope.char(at - 1));
        let next = b.char_at(cur);

        if self.mode == Mode::Insert && c == 'j' {
            let quick = self.replaying || self.last_j.is_some_and(|t| t.elapsed() < Duration::from_millis(500));
            if prev == Some('j') && quick && self.last_j.is_some() {
                b.remove(at - 1, at);
                b.cursor.col -= 1;
                self.last_j = None;
                self.leave_insert(b);
                return;
            }
            self.last_j = Some(Instant::now());
        } else {
            self.last_j = None;
        }

        if self.auto_pairs {
            let is_closer = matches!(c, ')' | ']' | '}' | '"' | '\'' | '`');
            if is_closer && next == Some(c) {
                b.cursor.col += 1;
                return;
            }
            let room = next.is_none_or(|n| n.is_whitespace() || matches!(n, ')' | ']' | '}' | ',' | ';'));
            let quote = matches!(c, '"' | '\'' | '`');
            let quote_ok = !prev.is_some_and(|p| p.is_alphanumeric() || p == '\\' || p == c);
            if let Some(cl) = closer(c)
                && room
                && (!quote || quote_ok)
            {
                b.insert(at, &format!("{c}{cl}"));
                b.cursor.col += 1;
                return;
            }
        }

        // A closing bracket typed on an otherwise blank line steps the indent back.
        let mut at = at;
        if matches!(c, ')' | ']' | '}') && cur.col > 0 && b.line(cur.line).chars().take(cur.col).all(|ch| ch == ' ' || ch == '\t') && b.line_len(cur.line) == cur.col {
            let n = if prev == Some('\t') { 1 } else { cur.col.min(b.tab_width) };
            b.remove(at - n, at);
            at -= n;
            b.cursor.col -= n;
        }
        b.insert(at, &c.to_string());
        b.cursor.col += 1;
        if self.mode == Mode::Cua && c.is_whitespace() {
            b.commit();
        }
    }

    fn newline(&mut self, b: &mut Buffer) {
        self.drop_selection(b);
        let cur = b.cursor;
        let line = b.line(cur.line);
        let before: String = line.chars().take(cur.col).collect();
        let indent: String = before.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let prev = before.trim_end().chars().last();
        let next = line.chars().nth(cur.col);
        let opens = matches!(prev, Some('{' | '[' | '(')) || (prev == Some(':') && b.filetype == "python");
        let mut at = b.idx(cur);
        if !before.is_empty() && before.trim().is_empty() {
            // Don't leave indentation behind on a line that stays blank.
            let start = b.line_start(cur.line);
            b.remove(start, at);
            at = start;
        }
        let mut ins = format!("\n{indent}");
        if opens {
            ins.push_str(&b.indent_unit());
        }
        let land = at + ins.chars().count();
        if opens && prev.and_then(closer) == next && next.is_some() {
            ins.push_str(&format!("\n{indent}"));
        }
        b.insert(at, &ins);
        b.cursor = b.pos(land);
    }

    fn backspace(&mut self, b: &mut Buffer, word: bool) {
        if self.drop_selection(b) {
            return;
        }
        let cur = b.cursor;
        let at = b.idx(cur);
        if at == 0 {
            return;
        }
        if cur.col == 0 {
            b.remove(at - 1, at);
            b.cursor = b.pos(at - 1);
            return;
        }
        let line: Vec<char> = b.line(cur.line).chars().collect();
        let n = if word {
            at - prev_word(b, at, false).max(b.line_start(cur.line))
        } else if b.expand_tab && line[..cur.col].iter().all(|c| *c == ' ') {
            (cur.col - 1) % b.tab_width + 1
        } else if self.auto_pairs && closer(line[cur.col - 1]).is_some() && line.get(cur.col) == closer(line[cur.col - 1]).as_ref() {
            b.remove(at, at + 1);
            1
        } else {
            1
        };
        b.remove(at - n, at);
        b.cursor.col -= n;
    }

    fn delete(&mut self, b: &mut Buffer, word: bool) {
        if self.drop_selection(b) {
            return;
        }
        let at = b.idx(b.cursor);
        let line_end = b.idx(Pos::new(b.cursor.line, usize::MAX));
        let to = if at == line_end {
            at + 1
        } else if word {
            next_word(b, at, false).min(line_end)
        } else {
            at + 1
        };
        b.remove(at, to);
    }

    fn tab(&mut self, b: &mut Buffer, back: bool) {
        let multi = self.selection(b).is_some();
        if multi || back {
            let (l1, l2) = self.selected_lines(b);
            let (cursor, anchor) = (b.cursor, b.anchor);
            let len_before = b.line_len(cursor.line);
            self.indent_lines(b, l1, l2, back, 1);
            let delta = b.line_len(cursor.line) as isize - len_before as isize;
            let fix = |p: Pos| Pos::new(p.line, if p.col == 0 { 0 } else { (p.col as isize + delta).max(0) as usize });
            b.cursor = b.clamp(fix(cursor), false);
            b.anchor = anchor.map(|a| b.clamp(fix(a), false));
            return;
        }
        let cur = b.cursor;
        let ins = if b.expand_tab {
            let x = text::x_of(&b.line(cur.line), cur.col, b.tab_width);
            " ".repeat(b.tab_width - x % b.tab_width)
        } else {
            "\t".to_string()
        };
        b.insert(b.idx(cur), &ins);
        b.cursor.col += ins.chars().count();
    }

    fn move_key(&mut self, b: &mut Buffer, k: KeyCombo) {
        let cua = self.mode == Mode::Cua;
        let ctrl = k.is_ctrl();
        let extend = cua && k.shift();
        b.commit();
        if extend {
            if b.anchor.is_none() {
                b.anchor = Some(b.cursor);
            }
        } else if let Some(a) = b.anchor.take() {
            // A plain arrow collapses the selection to the matching edge.
            match k.code {
                KeyCode::Left if a != b.cursor => {
                    b.cursor = a.min(b.cursor);
                    return;
                }
                KeyCode::Right if a != b.cursor => {
                    b.cursor = a.max(b.cursor);
                    return;
                }
                _ => {}
            }
        }
        let cur = b.cursor;
        let at = b.idx(cur);
        let page = self.page.max(2) - 1;
        b.cursor = match k.code {
            KeyCode::Left if ctrl => b.pos(prev_word(b, at, false)),
            KeyCode::Right if ctrl => b.pos(next_word(b, at, false)),
            KeyCode::Left => b.pos(at.saturating_sub(1)),
            KeyCode::Right => b.pos(at + 1),
            KeyCode::Up => {
                let p = self.display_vertical(b, false);
                if p == cur { Pos::new(cur.line, 0) } else { p }
            }
            KeyCode::Down => {
                let p = self.display_vertical(b, true);
                if p == cur { Pos::new(cur.line, b.line_len(cur.line)) } else { p }
            }
            KeyCode::Home if ctrl => Pos::new(0, 0),
            KeyCode::End if ctrl => b.end(),
            KeyCode::Home => {
                let first = b.first_nonblank(cur.line);
                Pos::new(cur.line, if cur.col == first { 0 } else { first })
            }
            KeyCode::End => Pos::new(cur.line, b.line_len(cur.line)),
            KeyCode::PageUp => self.vertical(b, page, false),
            KeyCode::PageDown => self.vertical(b, page, true),
            _ => cur,
        };
    }

    pub(super) fn insert(&mut self, b: &mut Buffer, k: KeyCombo) -> Outcome {
        let cua = self.mode == Mode::Cua;
        let ctrl = k.mods.contains(KeyModifiers::CONTROL);
        let alt = k.mods.contains(KeyModifiers::ALT);
        if let KeyCode::Char(c) = k.code
            && !ctrl
            && !alt
        {
            // In CUA mode each run of typing is its own undo step; in insert
            // mode everything up to Esc is one.
            if !self.typing && cua {
                b.commit();
            }
            self.typing = true;
            self.type_char(b, c);
            return Outcome::None;
        }
        self.typing = false;
        if k.code != KeyCode::Char('j') {
            self.last_j = None;
        }
        if alt {
            return Outcome::Unhandled;
        }
        match k.code {
            KeyCode::Esc => {
                if !cua {
                    self.leave_insert(b);
                } else if self.selection(b).is_some() || !self.cua_esc_exits {
                    b.anchor = None;
                    b.commit();
                } else {
                    self.toggle_cua(b);
                }
            }
            KeyCode::Enter => self.newline(b),
            KeyCode::Tab => self.tab(b, false),
            KeyCode::BackTab => self.tab(b, true),
            KeyCode::Backspace => self.backspace(b, ctrl),
            KeyCode::Char('h') if ctrl && !cua => self.backspace(b, false),
            KeyCode::Delete => self.delete(b, ctrl),
            KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down | KeyCode::Home | KeyCode::End | KeyCode::PageUp | KeyCode::PageDown => self.move_key(b, k),
            KeyCode::Char(c) if cua && ctrl => {
                b.commit();
                match (c, k.shift()) {
                    ('c', _) => {
                        self.copy(b);
                    }
                    ('x', _) => {
                        self.cut(b);
                    }
                    ('v', _) => self.paste(b),
                    ('z', false) => {
                        b.undo();
                    }
                    ('y', _) | ('z', true) => {
                        b.redo();
                    }
                    ('a', _) => self.select_all(b),
                    ('f', _) => return Outcome::Search(true),
                    _ => return Outcome::Unhandled,
                }
            }
            _ => return Outcome::Unhandled,
        }
        Outcome::None
    }
}
