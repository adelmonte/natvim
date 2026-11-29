//! Search and substitute. Patterns are regular expressions (Rust `regex`
//! syntax); a pattern that does not compile is searched for literally.

use regex::{Regex, RegexBuilder};

use crate::buffer::{Buffer, Pos};

#[derive(Debug, Default)]
pub struct Search {
    pub regex: Option<Regex>,
    pub text: String,
    pub forward: bool,
    /// Whether matches are currently highlighted.
    pub shown: bool,
    count_cache: Option<(u64, String, Vec<Pos>)>,
}

pub fn build(pat: &str, force_insensitive: bool) -> Regex {
    // Smart case: lower-case patterns ignore case.
    let insensitive = force_insensitive || !pat.chars().any(|c| c.is_uppercase());
    RegexBuilder::new(pat)
        .case_insensitive(insensitive)
        .build()
        .unwrap_or_else(|_| RegexBuilder::new(&regex::escape(pat)).case_insensitive(insensitive).build().expect("escaped pattern"))
}

fn col_of(line: &str, byte: usize) -> usize {
    line[..byte].chars().count()
}

impl Search {
    pub fn set(&mut self, pat: &str, forward: bool) {
        self.forward = forward;
        self.shown = !pat.is_empty();
        if pat.is_empty() {
            return;
        }
        self.text = pat.to_string();
        self.regex = Some(build(pat, false));
        self.count_cache = None;
    }

    /// Matches in one line as char-column ranges.
    pub fn in_line(&self, line: &str) -> Vec<(usize, usize)> {
        let Some(re) = &self.regex else { return Vec::new() };
        re.find_iter(line).filter(|m| m.end() > m.start()).map(|m| (col_of(line, m.start()), col_of(line, m.end()))).collect()
    }

    /// Next match after (or before) `from`, wrapping around the buffer.
    pub fn find(&self, b: &Buffer, from: Pos, forward: bool) -> Option<Pos> {
        self.regex.as_ref()?;
        let n = b.line_count();
        for step in 0..=n {
            let line = if forward { (from.line + step) % n } else { (from.line + n - step % n) % n };
            let ms = self.in_line(&b.line(line));
            let hit = if forward {
                ms.iter().find(|m| step > 0 || m.0 > from.col)
            } else {
                ms.iter().rev().find(|m| step > 0 || m.0 < from.col)
            };
            if let Some(m) = hit {
                return Some(Pos::new(line, m.0));
            }
        }
        None
    }

    /// (index of the match at or before the cursor, total), for the status line.
    pub fn count(&mut self, b: &Buffer) -> Option<(usize, usize)> {
        if !self.shown || self.regex.is_none() || b.line_count() > 20_000 {
            return None;
        }
        let fresh = matches!(&self.count_cache, Some((v, t, _)) if *v == b.version && *t == self.text);
        if !fresh {
            let mut all = Vec::new();
            for l in 0..b.line_count() {
                all.extend(self.in_line(&b.line(l)).into_iter().map(|m| Pos::new(l, m.0)));
            }
            self.count_cache = Some((b.version, self.text.clone(), all));
        }
        let all = &self.count_cache.as_ref()?.2;
        if all.is_empty() {
            return Some((0, 0));
        }
        let at = all.partition_point(|p| *p <= b.cursor);
        Some((at.max(1), all.len()))
    }
}

/// `:s/pat/rep/flags` over lines `l1..=l2`. Returns how many replacements were made.
pub fn substitute(b: &mut Buffer, l1: usize, l2: usize, pat: &str, rep: &str, global: bool, insensitive: bool) -> usize {
    let re = build(pat, insensitive);
    // Accept vim's \1 and & as well as $1.
    let mut r = String::new();
    let mut cs = rep.chars().peekable();
    while let Some(c) = cs.next() {
        match c {
            '\\' => match cs.next() {
                Some(d) if d.is_ascii_digit() => r.push_str(&format!("${{{d}}}")),
                Some('n') => r.push('\n'),
                Some('t') => r.push('\t'),
                Some(o) => r.push(o),
                None => {}
            },
            '&' => r.push_str("${0}"),
            c => r.push(c),
        }
    }
    let mut total = 0;
    for l in (l1..=l2.min(b.last_line())).rev() {
        let line = b.line(l);
        let n = re.find_iter(&line).count();
        if n == 0 {
            continue;
        }
        let new = if global { re.replace_all(&line, r.as_str()) } else { re.replace(&line, r.as_str()) };
        total += if global { n } else { 1 };
        let start = b.line_start(l);
        b.replace(start, start + line.chars().count(), &new);
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_and_wraps() {
        let b = Buffer::from_text("foo bar\nbaz Foo\n");
        let mut s = Search::default();
        s.set("foo", true);
        assert_eq!(s.find(&b, Pos::new(0, 0), true), Some(Pos::new(1, 4)));
        assert_eq!(s.find(&b, Pos::new(1, 4), true), Some(Pos::new(0, 0)));
        assert_eq!(s.find(&b, Pos::new(0, 0), false), Some(Pos::new(1, 4)));
        s.set("Foo", true);
        assert_eq!(s.find(&b, Pos::new(0, 0), true), Some(Pos::new(1, 4)));
        s.set("a(", true);
        assert!(s.find(&b, Pos::new(0, 0), true).is_none());
    }

    #[test]
    fn counts_matches() {
        let mut b = Buffer::from_text("a a\na\n");
        let mut s = Search::default();
        s.set("a", true);
        b.cursor = Pos::new(0, 2);
        assert_eq!(s.count(&b), Some((2, 3)));
    }

    #[test]
    fn substitutes() {
        let mut b = Buffer::from_text("one two one\none\n");
        assert_eq!(substitute(&mut b, 0, 1, "one", "1", true, false), 3);
        assert_eq!(b.contents(), "1 two 1\n1\n");
        assert_eq!(substitute(&mut b, 0, 0, r"(\w+) (\w+)", r"\2 \1", false, false), 1);
        assert_eq!(b.line(0), "two 1 1");
    }
}
