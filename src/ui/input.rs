//! A one-line text field, used by the command line, prompts and pickers.

use crossterm::event::{KeyCode, KeyModifiers};

use crate::core::keys::KeyCombo;

#[derive(Clone, Debug, Default)]
pub struct TextInput {
    pub text: String,
    /// Cursor as a char index.
    pub cursor: usize,
}

impl TextInput {
    pub fn new(text: &str) -> Self {
        Self { text: text.to_string(), cursor: text.chars().count() }
    }

    pub fn set(&mut self, text: &str) {
        *self = Self::new(text);
    }

    fn byte(&self, ci: usize) -> usize {
        self.text.char_indices().nth(ci).map(|(i, _)| i).unwrap_or(self.text.len())
    }

    fn len(&self) -> usize {
        self.text.chars().count()
    }

    pub fn insert(&mut self, s: &str) {
        let s: String = s.chars().filter(|c| *c != '\n' && *c != '\r').collect();
        let at = self.byte(self.cursor);
        self.text.insert_str(at, &s);
        self.cursor += s.chars().count();
    }

    fn word_left(&self) -> usize {
        let cs: Vec<char> = self.text.chars().collect();
        let mut i = self.cursor;
        while i > 0 && !cs[i - 1].is_alphanumeric() {
            i -= 1;
        }
        while i > 0 && cs[i - 1].is_alphanumeric() {
            i -= 1;
        }
        i
    }

    fn word_right(&self) -> usize {
        let cs: Vec<char> = self.text.chars().collect();
        let mut i = self.cursor;
        while i < cs.len() && !cs[i].is_alphanumeric() {
            i += 1;
        }
        while i < cs.len() && cs[i].is_alphanumeric() {
            i += 1;
        }
        i
    }

    fn remove(&mut self, a: usize, b: usize) {
        let (ba, bb) = (self.byte(a), self.byte(b));
        self.text.replace_range(ba..bb, "");
        self.cursor = a;
    }

    /// Handle an editing key. Returns whether the key was used.
    pub fn key(&mut self, k: KeyCombo) -> bool {
        let ctrl = k.mods.contains(KeyModifiers::CONTROL);
        match k.code {
            KeyCode::Char(c) if !ctrl && !k.mods.contains(KeyModifiers::ALT) => self.insert(&c.to_string()),
            KeyCode::Backspace if ctrl => self.remove(self.word_left(), self.cursor),
            KeyCode::Char('w') if ctrl => self.remove(self.word_left(), self.cursor),
            KeyCode::Char('u') if ctrl => self.remove(0, self.cursor),
            KeyCode::Backspace if self.cursor > 0 => self.remove(self.cursor - 1, self.cursor),
            KeyCode::Delete if ctrl => self.remove(self.cursor, self.word_right()),
            KeyCode::Delete if self.cursor < self.len() => self.remove(self.cursor, self.cursor + 1),
            KeyCode::Left if ctrl => self.cursor = self.word_left(),
            KeyCode::Right if ctrl => self.cursor = self.word_right(),
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(self.len()),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.len(),
            KeyCode::Char('a') if ctrl => self.cursor = 0,
            KeyCode::Char('e') if ctrl => self.cursor = self.len(),
            _ => return false,
        }
        true
    }

    /// The part of the text that fits `width` cells, and the cursor's cell in it.
    pub fn view(&self, width: usize) -> (String, usize) {
        use unicode_width::UnicodeWidthChar;
        let cs: Vec<char> = self.text.chars().collect();
        let w = |c: &char| c.width().unwrap_or(1).max(1);
        let before: usize = cs[..self.cursor.min(cs.len())].iter().map(w).sum();
        let mut start = 0;
        let mut skipped = 0;
        while before - skipped >= width.max(1) && start < cs.len() {
            skipped += w(&cs[start]);
            start += 1;
        }
        let mut out = String::new();
        let mut used = 0;
        for c in &cs[start..] {
            if used + w(c) > width {
                break;
            }
            used += w(c);
            out.push(*c);
        }
        (out, before - skipped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_and_scrolls() {
        let mut t = TextInput::new("hello world");
        t.key(KeyCombo::new(KeyCode::Backspace, KeyModifiers::CONTROL));
        assert_eq!(t.text, "hello ");
        t.key(KeyCombo::plain(KeyCode::Home));
        t.key(KeyCombo::ch('>'));
        assert_eq!(t.text, ">hello ");
        t.key(KeyCombo::plain(KeyCode::End));
        assert_eq!(t.view(4), ("lo ".to_string(), 3));
        t.insert("a\nb");
        assert_eq!(t.text, ">hello ab");
    }
}
