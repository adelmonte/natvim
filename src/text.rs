//! Display geometry for a line of text: cell widths, tab stops and soft wrapping.

use unicode_width::UnicodeWidthChar;

/// Cells `c` takes when drawn at cell `x` of its line.
pub fn char_width(c: char, x: usize, tabw: usize) -> usize {
    if c == '\t' { tabw - (x % tabw) } else { c.width().unwrap_or(1).max(1) }
}

/// Cell offset of char column `col`.
pub fn x_of(line: &str, col: usize, tabw: usize) -> usize {
    let mut x = 0;
    for c in line.chars().take(col) {
        x += char_width(c, x, tabw);
    }
    x
}

/// Char column whose cell range contains `x` (clamped to the line length).
pub fn col_at_x(line: &str, x: usize, tabw: usize) -> usize {
    let mut cx = 0;
    for (i, c) in line.chars().enumerate() {
        let w = char_width(c, cx, tabw);
        if x < cx + w {
            return i;
        }
        cx += w;
    }
    line.chars().count()
}

pub fn width(line: &str, tabw: usize) -> usize {
    x_of(line, usize::MAX, tabw)
}

/// Leading whitespace of a line, as (chars, cells).
pub fn indent_of(line: &str, tabw: usize) -> (usize, usize) {
    let n = line.chars().take_while(|c| *c == ' ' || *c == '\t').count();
    (n, x_of(line, n, tabw))
}

/// One display row of a wrapped line: chars `start..end`, drawn `indent` cells in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seg {
    pub start: usize,
    pub end: usize,
    pub indent: usize,
}

/// Break a line into rows of at most `width` cells, preferring to break after
/// whitespace, with continuation rows indented like the line itself.
pub fn wrap(line: &str, width: usize, tabw: usize) -> Vec<Seg> {
    let width = width.max(4);
    let (_, ind) = indent_of(line, tabw);
    let indent = if ind * 2 > width { 0 } else { ind };
    let mut segs = Vec::new();
    let mut start = 0;
    let mut row_x = 0; // cells used on the current row
    let mut abs_x = 0; // cell position from the line start, for tab stops
    let mut last_break: Option<(usize, usize)> = None; // (col after the space, row_x there)
    let mut first = true;
    let mut seen_text = false;
    for (i, c) in line.chars().enumerate() {
        let w = char_width(c, abs_x, tabw);
        let avail = if first { width } else { width - indent };
        if row_x + w > avail && i > start {
            let (brk, used) = match last_break {
                Some((b, bx)) if b > start => (b, bx),
                _ => (i, row_x),
            };
            segs.push(Seg { start, end: brk, indent: if first { 0 } else { indent } });
            first = false;
            start = brk;
            row_x -= used;
            last_break = None;
            seen_text = brk < i;
        }
        row_x += w;
        abs_x += w;
        if c != ' ' && c != '\t' {
            seen_text = true;
        } else if seen_text {
            last_break = Some((i + 1, row_x));
        }
    }
    segs.push(Seg { start, end: line.chars().count(), indent: if first { 0 } else { indent } });
    segs
}

/// Which row of `segs` holds char column `col`.
pub fn row_of(segs: &[Seg], col: usize) -> usize {
    segs.iter().rposition(|s| s.start <= col).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_advance_to_stops() {
        assert_eq!(x_of("\tab", 1, 4), 4);
        assert_eq!(x_of("a\tb", 2, 4), 4);
        assert_eq!(col_at_x("a\tb", 2, 4), 1);
        assert_eq!(col_at_x("abc", 99, 4), 3);
    }

    #[test]
    fn wraps_at_spaces() {
        let s = wrap("hello world foo", 8, 4);
        assert_eq!(s, vec![Seg { start: 0, end: 6, indent: 0 }, Seg { start: 6, end: 12, indent: 0 }, Seg { start: 12, end: 15, indent: 0 }]);
    }

    #[test]
    fn hard_breaks_long_words_and_keeps_indent() {
        let s = wrap("  abcdefghijkl", 8, 4);
        assert_eq!(s[0], Seg { start: 0, end: 8, indent: 0 });
        assert_eq!(s[1], Seg { start: 8, end: 14, indent: 2 });
        assert_eq!(row_of(&s, 9), 1);
        assert_eq!(wrap("", 8, 4).len(), 1);
    }
}
