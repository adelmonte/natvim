//! The text area: scrolling, soft wrap, the gutter and every per-character
//! decoration (syntax colours, selection, search matches, spelling).

use std::time::Duration;

use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    Frame,
};

use crate::app::actions::misspelled;
use crate::app::{App, Focus, Hit, RowMap};
use crate::buffer::{Buffer, Pos, Sign};
use crate::edit::motion::matching;
use crate::fold;
use crate::text::{self, Seg};

fn segs_of(b: &Buffer, line: usize, wrap: Option<usize>) -> Vec<Seg> {
    let s = b.line(line);
    match wrap {
        Some(w) if b.fold_at(line).is_none() => text::wrap(&s, w, b.tab_width),
        _ => vec![Seg { start: 0, end: s.chars().count(), indent: 0 }],
    }
}

fn rows_of(b: &Buffer, line: usize, wrap: Option<usize>) -> usize {
    if wrap.is_none() { 1 } else { segs_of(b, line, wrap).len() }
}

fn up(b: &Buffer, at: &mut (usize, usize), wrap: Option<usize>) -> bool {
    if at.1 > 0 {
        at.1 -= 1;
        return true;
    }
    match b.prev_visible(at.0) {
        Some(p) => {
            *at = (p, rows_of(b, p, wrap) - 1);
            true
        }
        None => false,
    }
}

fn down(b: &Buffer, at: &mut (usize, usize), wrap: Option<usize>) -> bool {
    if at.1 + 1 < rows_of(b, at.0, wrap) {
        at.1 += 1;
        return true;
    }
    match b.next_visible(at.0) {
        Some(n) => {
            *at = (n, 0);
            true
        }
        None => false,
    }
}

/// Display rows from the top of the view to the cursor; None if the cursor
/// is above the view or more than `h` lines below it.
fn cursor_row(b: &Buffer, h: usize, wrap: Option<usize>) -> Option<isize> {
    let cl = b.snap(b.cursor.line);
    let cr = if b.fold_at(cl).is_some() { 0 } else { text::row_of(&segs_of(b, cl, wrap), b.cursor.col) };
    if cl < b.top || cl > b.top + h {
        return None;
    }
    let mut acc = -(b.top_sub as isize);
    let mut line = b.top;
    while line != cl {
        acc += rows_of(b, line, wrap) as isize;
        line = b.next_visible(line)?;
        if line > cl {
            return None;
        }
    }
    Some(acc + cr as isize)
}

/// Scroll just enough to show the cursor, keeping `so` rows of context.
pub fn scroll_into_view(b: &mut Buffer, w: usize, h: usize, so: usize, wrap: bool) {
    if h == 0 {
        return;
    }
    let ww = wrap.then_some(w);
    let so = so.min(h.saturating_sub(1) / 2);
    b.top = b.snap(b.top.min(b.last_line()));
    b.top_sub = b.top_sub.min(rows_of(b, b.top, ww) - 1);
    let cl = b.snap(b.cursor.line);
    let cr = if b.fold_at(cl).is_some() { 0 } else { text::row_of(&segs_of(b, cl, ww), b.cursor.col) };
    let mut at = (b.top, b.top_sub);
    match cursor_row(b, h, ww) {
        // A jump far away lands with the cursor in the middle.
        None => {
            at = (cl, cr);
            for _ in 0..h / 2 {
                if !up(b, &mut at, ww) {
                    break;
                }
            }
            // Near the end, show a full window rather than blank space.
            let mut probe = at;
            let below = (1..h).take_while(|_| down(b, &mut probe, ww)).count() + 1;
            for _ in below..h {
                if !up(b, &mut at, ww) {
                    break;
                }
            }
        }
        Some(d) if d < so as isize => {
            for _ in 0..(so as isize - d) {
                if !up(b, &mut at, ww) {
                    break;
                }
            }
        }
        Some(d) if d > (h - 1 - so) as isize => {
            for _ in 0..(d - (h - 1 - so) as isize) {
                if !down(b, &mut at, ww) {
                    break;
                }
            }
        }
        Some(_) => {}
    }
    (b.top, b.top_sub) = at;
    if wrap {
        b.left = 0;
    } else {
        let x = text::x_of(&b.line(b.cursor.line), b.cursor.col, b.tab_width);
        let margin = 5.min(w / 4);
        if x < b.left + margin {
            b.left = x.saturating_sub(margin);
        } else if x + margin + 1 > b.left + w {
            b.left = x + margin + 1 - w;
        }
    }
}

/// Scroll the view by `rows`, dragging the cursor along if it would leave.
pub fn scroll_by(b: &mut Buffer, rows: isize, w: usize, h: usize, so: usize, wrap: bool) {
    if h == 0 {
        return;
    }
    let ww = wrap.then_some(w);
    let so = so.min(h.saturating_sub(1) / 2);
    let mut at = (b.snap(b.top.min(b.last_line())), b.top_sub);
    for _ in 0..rows.unsigned_abs() {
        if !(if rows > 0 { down(b, &mut at, ww) } else { up(b, &mut at, ww) }) {
            break;
        }
    }
    (b.top, b.top_sub) = at;
    let want = match cursor_row(b, h, ww) {
        Some(d) if d < so as isize => so,
        Some(d) if d > (h - 1 - so) as isize => h - 1 - so,
        Some(_) => return,
        None if b.cursor.line < b.top => so,
        None => h - 1 - so,
    };
    for _ in 0..want {
        if !down(b, &mut at, ww) {
            break;
        }
    }
    let seg = segs_of(b, at.0, ww).get(at.1).copied().unwrap_or(Seg { start: 0, end: 0, indent: 0 });
    let col = if b.cursor.line == at.0 && (seg.start..seg.end.max(seg.start + 1)).contains(&b.cursor.col) { b.cursor.col } else { seg.start };
    b.cursor = Pos::new(at.0, col);
    b.anchor = b.anchor.filter(|_| true);
}

/// Indent depth to draw guides for on a blank line: the shallower of its
/// nearest non-blank neighbours.
fn blank_indent(b: &Buffer, line: usize) -> usize {
    let probe = |range: &mut dyn Iterator<Item = usize>| range.take(40).map(|l| b.line(l)).find(|s| !s.trim().is_empty()).map(|s| text::indent_of(&s, b.tab_width).1);
    let above = probe(&mut (0..line).rev());
    let below = probe(&mut (line + 1..b.line_count()));
    above.unwrap_or(0).min(below.unwrap_or(0))
}

pub fn render(app: &mut App, f: &mut Frame, area: Rect) {
    let theme = app.theme;
    let wrap = app.wrap();
    let focused = app.focus == Focus::Editor && app.overlay.is_none();
    let spell_on = app.spell_on();
    if spell_on {
        app.ensure_dict();
    }
    let ed_cfg = app.cfg.editor.clone();
    let (number, relative) = (app.number, app.relative);
    let Some(b) = app.bufs.get_mut(app.cur) else { return };
    fold::refresh(b);

    let numw = if number || relative { b.line_count().to_string().len().max(3) } else { 0 };
    let gutter = (2 + numw + 1) as u16;
    if area.width <= gutter + 4 || area.height == 0 {
        return;
    }
    let text_rect = Rect { x: area.x + gutter, y: area.y, width: area.width - gutter - 1, height: area.height };
    let (w, h) = (text_rect.width as usize, text_rect.height as usize);
    app.ed.page = h;
    app.ed.wrap_width = wrap.then_some(w);
    let ww = wrap.then_some(w);
    scroll_into_view(b, w, h, ed_cfg.scrolloff, wrap);

    // Which buffer text goes on which screen row.
    let mut rows: Vec<(RowMap, bool, Option<usize>)> = Vec::with_capacity(h);
    let (mut line, mut sub) = (b.top, b.top_sub);
    'fill: loop {
        let fold = b.fold_at(line).map(|f| f.1);
        for (i, seg) in segs_of(b, line, ww).into_iter().enumerate().skip(sub) {
            if rows.len() >= h {
                break 'fill;
            }
            rows.push((RowMap { line, start: seg.start, end: seg.end, indent: seg.indent }, i == 0, fold));
        }
        sub = 0;
        match b.next_visible(line) {
            Some(n) => line = n,
            None => break,
        }
    }
    if let (Some(syn), Some(last)) = (&app.syn, rows.last()) {
        if !b.hl.ensure(syn, &b.rope, last.0.line, Duration::from_millis(25)) {
            app.more = true;
        }
    }

    let cursor = b.cursor;
    let sel = app.ed.selection(b);
    let pair = {
        let at = b.idx(cursor);
        matching(b, at).map(|m| (at, m))
    };
    let left = if wrap { 0 } else { b.left };
    let guide_colors = [theme.red, theme.green, theme.yellow, theme.purple];
    let buf = f.buffer_mut();
    let mut cached: Option<(usize, Vec<char>, Vec<Style>)> = None;
    let mut cursor_at = None;

    for (y, (row, first, fold)) in rows.iter().enumerate() {
        let sy = text_rect.y + y as u16;
        let on_cursor_line = row.line == cursor.line;
        let line_bg = if on_cursor_line { theme.surface2 } else { theme.bg };
        buf.set_style(Rect { x: area.x, y: sy, width: area.width - 1, height: 1 }, Style::new().bg(line_bg));

        if cached.as_ref().map(|c| c.0) != Some(row.line) {
            let s = b.line(row.line);
            let chars: Vec<char> = s.chars().collect();
            let mut styles = vec![theme.kind(crate::theme::Kind::Text).bg(line_bg); chars.len()];
            if fold.is_some() {
                // A closed fold is one flat colour, as vim's Folded group is.
                styles.fill(Style::new().fg(theme.red).bg(line_bg).add_modifier(Modifier::ITALIC));
            } else if chars.len() < 5000 {
                for sp in b.hl.spans(row.line) {
                    for st in styles.iter_mut().take(sp.end as usize).skip(sp.start as usize) {
                        *st = theme.kind(sp.kind).bg(line_bg);
                    }
                }
                if spell_on && let Some(dict) = &app.dict {
                    for (s0, e0) in misspelled(dict, b, row.line, &s) {
                        for st in styles.iter_mut().take(e0).skip(s0) {
                            *st = st.fg(theme.red).add_modifier(Modifier::UNDERLINED).underline_color(theme.red);
                        }
                    }
                }
                if app.ed.search.shown {
                    for (s0, e0) in app.ed.search.in_line(&s) {
                        for st in styles.iter_mut().take(e0).skip(s0) {
                            *st = Style::new().fg(theme.bright).bg(theme.navy);
                        }
                    }
                }
            }
            let ls = b.line_start(row.line);
            if let Some((a, m)) = pair {
                for p in [a, m] {
                    if p >= ls && p - ls < styles.len() {
                        styles[p - ls] = Style::new().fg(theme.bright).bg(theme.red).add_modifier(Modifier::BOLD);
                    }
                }
            }
            if let Some((s0, e0)) = sel {
                for i in s0.max(ls)..e0.min(ls + chars.len()) {
                    styles[i - ls] = styles[i - ls].bg(theme.selection);
                }
            }
            cached = Some((row.line, chars, styles));
        }
        let (_, chars, styles) = cached.as_ref().expect("line cache");

        // Gutter: fold marker, git sign, line number.
        if *first {
            let fold_mark = match (fold, b.folds.iter().any(|f| f.0 == row.line)) {
                (Some(_), _) => "▶",
                (None, true) => "▼",
                _ => " ",
            };
            buf.set_string(area.x, sy, fold_mark, Style::new().fg(theme.red).bg(line_bg));
            let (sign, color) = match b.signs.get(&row.line) {
                Some(Sign::Added) => ("│", theme.green),
                Some(Sign::Changed) => ("│", theme.yellow),
                Some(Sign::Deleted) => ("_", theme.red),
                None => (" ", theme.dim),
            };
            buf.set_string(area.x + 1, sy, sign, Style::new().fg(color).bg(line_bg));
            if numw > 0 {
                let n = if relative && !on_cursor_line { row.line.abs_diff(cursor.line) } else { row.line + 1 };
                let style = if on_cursor_line { Style::new().fg(theme.text).bg(line_bg).add_modifier(Modifier::BOLD) } else { Style::new().fg(theme.dim).bg(line_bg) };
                buf.set_string(area.x + 2, sy, format!("{n:>numw$}"), style);
            }
        }

        // Text.
        let line_str: String = chars.iter().collect();
        let (indent_chars, indent_cells) = text::indent_of(&line_str, b.tab_width);
        let guides_to = if !ed_cfg.indent_guides {
            0
        } else if chars.iter().all(|c| c.is_whitespace()) {
            blank_indent(b, row.line)
        } else {
            indent_cells
        };
        let mut abs_x = text::x_of(&line_str, row.start, b.tab_width);
        let base_x = abs_x;
        let cell_of = |abs: usize| (row.indent + abs - base_x) as isize - left as isize;
        let put = |buf: &mut ratatui::buffer::Buffer, cx: isize, sym: &str, style: Style| {
            if cx >= 0 && (cx as usize) < w {
                buf.set_stringn(text_rect.x + cx as u16, sy, sym, w - cx as usize, style);
            }
        };
        for i in row.start..row.end.min(chars.len()) {
            let c = chars[i];
            let cw = text::char_width(c, abs_x, b.tab_width);
            let cx = cell_of(abs_x);
            let st = styles[i];
            let faint = Style::new().fg(theme.dim).bg(st.bg.unwrap_or(line_bg));
            let guide = i < indent_chars && abs_x < guides_to && abs_x % b.tab_width == 0;
            if guide {
                put(buf, cx, "▏", faint.fg(guide_colors[(abs_x / b.tab_width) % guide_colors.len()]));
                for k in 1..cw {
                    put(buf, cx + k as isize, " ", faint);
                }
            } else if c == '\t' {
                put(buf, cx, if ed_cfg.show_whitespace { "→" } else { " " }, faint);
                for k in 1..cw {
                    put(buf, cx + k as isize, " ", faint);
                }
            } else if c == ' ' {
                put(buf, cx, if ed_cfg.show_whitespace { "·" } else { " " }, faint);
            } else if c.is_control() {
                put(buf, cx, "?", faint);
            } else {
                let mut tmp = [0u8; 4];
                put(buf, cx, c.encode_utf8(&mut tmp), st);
            }
            abs_x += cw;
        }
        // Guides continue through blank lines of an indented block.
        if chars.is_empty() && *first {
            let mut gx = 0;
            while gx < guides_to {
                put(buf, gx as isize - left as isize, "▏", Style::new().fg(guide_colors[(gx / b.tab_width) % guide_colors.len()]).bg(line_bg));
                gx += b.tab_width;
            }
        }
        let end_cx = cell_of(abs_x);
        if let Some(last) = fold {
            let tail = b.line(*last);
            put(buf, end_cx, &format!("...{}", tail.trim()), Style::new().fg(theme.red).bg(line_bg).add_modifier(Modifier::ITALIC));
        } else if row.end >= chars.len()
            && let Some((s0, e0)) = sel
        {
            // A selected line break shows as one highlighted cell.
            let nl = b.line_start(row.line) + chars.len();
            if s0 <= nl && nl < e0 {
                put(buf, end_cx, " ", Style::new().bg(theme.selection));
            }
        }

        if on_cursor_line && row.start <= cursor.col && (cursor.col < row.end || rows.get(y + 1).is_none_or(|n| n.0.line != row.line || n.0.start > cursor.col)) {
            let cx = cell_of(text::x_of(&line_str, cursor.col.min(chars.len()), b.tab_width));
            if cx >= 0 && (cx as usize) < w {
                cursor_at = Some((text_rect.x + cx as u16, sy));
            }
        }
    }

    // Scrollbar.
    let total = b.line_count();
    let bar_x = area.right() - 1;
    for y in 0..h {
        buf.set_string(bar_x, text_rect.y + y as u16, " ", Style::new().bg(theme.bg));
    }
    if total > h {
        let size = (h * h / total).max(1);
        let pos = (b.top * h / total).min(h - size);
        for y in pos..pos + size {
            buf.set_string(bar_x, text_rect.y + y as u16, "█", Style::new().fg(theme.dim).bg(theme.bg));
        }
    }

    app.lay.text = text_rect;
    app.lay.rows = rows.into_iter().map(|r| r.0).collect();
    app.lay.hits.add(Rect { x: area.x, y: area.y, width: gutter, height: area.height }, Hit::Gutter);
    app.lay.hits.add(text_rect, Hit::Text);
    app.lay.hits.add(Rect { x: bar_x, y: area.y, width: 1, height: area.height }, Hit::Scrollbar);
    if focused {
        app.cursor = cursor_at;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbered(n: usize) -> Buffer {
        Buffer::from_text(&(0..n).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n"))
    }

    #[test]
    fn follows_the_cursor_with_context() {
        let mut b = numbered(100);
        scroll_into_view(&mut b, 40, 10, 3, false);
        assert_eq!(b.top, 0);
        b.cursor.line = 8;
        scroll_into_view(&mut b, 40, 10, 3, false);
        assert_eq!(b.top, 2);
        b.cursor.line = 3;
        scroll_into_view(&mut b, 40, 10, 3, false);
        assert_eq!(b.top, 0);
        b.cursor.line = 60;
        scroll_into_view(&mut b, 40, 10, 3, false);
        assert_eq!(b.top, 55);
        b.cursor.line = 99;
        scroll_into_view(&mut b, 40, 10, 3, false);
        assert_eq!(b.top, 90);
    }

    #[test]
    fn wrapped_lines_count_as_several_rows() {
        let mut b = Buffer::from_text(&format!("{}\nshort\nend", "word ".repeat(30)));
        b.cursor = Pos::new(2, 0);
        scroll_into_view(&mut b, 20, 5, 0, true);
        assert_eq!((b.top, b.top_sub), (0, 5));
        b.cursor = Pos::new(0, 0);
        scroll_into_view(&mut b, 20, 5, 0, true);
        assert_eq!((b.top, b.top_sub), (0, 0));
    }

    #[test]
    fn wheel_scroll_drags_the_cursor() {
        let mut b = numbered(100);
        scroll_by(&mut b, 3, 40, 10, 2, false);
        assert_eq!(b.top, 3);
        assert_eq!(b.cursor.line, 5);
        scroll_into_view(&mut b, 40, 10, 2, false);
        assert_eq!(b.top, 3);
        b.cursor.line = 12;
        scroll_by(&mut b, -3, 40, 10, 2, false);
        assert_eq!(b.top, 0);
        assert_eq!(b.cursor.line, 7);
    }

    #[test]
    fn horizontal_scroll_without_wrap() {
        let mut b = Buffer::from_text(&"x".repeat(200));
        b.cursor.col = 100;
        scroll_into_view(&mut b, 40, 5, 0, false);
        assert_eq!(b.left, 66);
        b.cursor.col = 0;
        scroll_into_view(&mut b, 40, 5, 0, false);
        assert_eq!(b.left, 0);
    }
}
