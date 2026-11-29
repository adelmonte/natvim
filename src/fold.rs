//! Indent-based folding, top level only: a line at column 0 followed by
//! indented lines folds down to the last of them (plus a closing bracket line).

use crate::buffer::Buffer;

pub fn compute(lines: &[String]) -> Vec<(usize, usize)> {
    let blank = |s: &str| s.trim().is_empty();
    let indented = |s: &str| s.starts_with(' ') || s.starts_with('\t');
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if blank(&lines[i]) || indented(&lines[i]) {
            i += 1;
            continue;
        }
        let mut last = i;
        let mut j = i + 1;
        while j < lines.len() && (blank(&lines[j]) || indented(&lines[j])) {
            if !blank(&lines[j]) {
                last = j;
            }
            j += 1;
        }
        if last > i {
            if let Some(next) = lines.get(last + 1) {
                let t = next.trim_start();
                if !indented(next) && (t.starts_with(['}', ')', ']']) || t == "end" || t.starts_with("end ")) {
                    last += 1;
                }
            }
            out.push((i, last));
            i = last + 1;
        } else {
            i += 1;
        }
    }
    out
}

/// Bring `buf.folds` up to date with the text.
pub fn refresh(buf: &mut Buffer) {
    if buf.folds_version == buf.version {
        return;
    }
    buf.folds_version = buf.version;
    if buf.line_count() > 50_000 {
        buf.folds.clear();
        buf.closed_folds.clear();
        return;
    }
    let lines: Vec<String> = (0..buf.line_count()).map(|l| buf.line(l)).collect();
    buf.folds = compute(&lines);
    let starts: std::collections::BTreeSet<usize> = buf.folds.iter().map(|f| f.0).collect();
    buf.closed_folds.retain(|l| starts.contains(l));
}

pub fn toggle(buf: &mut Buffer, line: usize) -> bool {
    refresh(buf);
    let Some((start, _)) = buf.folds.iter().copied().find(|(s, e)| *s <= line && line <= *e) else { return false };
    if !buf.closed_folds.remove(&start) {
        buf.closed_folds.insert(start);
        buf.cursor.line = start;
    }
    true
}

pub fn set_all(buf: &mut Buffer, closed: bool) {
    refresh(buf);
    buf.closed_folds.clear();
    if closed {
        buf.closed_folds = buf.folds.iter().map(|f| f.0).collect();
        buf.cursor.line = buf.snap(buf.cursor.line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_top_level_blocks() {
        let src = "fn a() {\n    x;\n\n    y;\n}\n\nconst Z: u8 = 1;\ndef f():\n    pass\n";
        let lines: Vec<String> = src.lines().map(String::from).collect();
        assert_eq!(compute(&lines), vec![(0, 4), (7, 8)]);
    }

    #[test]
    fn closed_folds_hide_lines_and_follow_edits() {
        let mut b = Buffer::from_text("a\nfn x() {\n    1\n}\nb\n");
        b.cursor.line = 2;
        assert!(toggle(&mut b, 2));
        assert_eq!(b.cursor.line, 1);
        assert_eq!(b.next_visible(1), Some(4));
        assert_eq!(b.prev_visible(4), Some(1));
        b.insert(0, "new\n");
        refresh(&mut b);
        assert_eq!(b.fold_at(3), Some((2, 4)));
    }
}
