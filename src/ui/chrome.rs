//! Everything around the text: tab line, sidebar (file tree over outline),
//! status line and the dashboard shown when no file is open.

use ratatui::{
    buffer::Buffer as Cells,
    layout::Rect,
    style::{Color, Modifier, Style},
    Frame,
};

use crate::app::actions::tilde;
use crate::app::{App, Focus, Hit, Overlay, Side};
use crate::edit::Mode;
use crate::outline;
use crate::text;
use crate::theme::Theme;
use crate::tree;

/// `s` cut to `w` cells, with an ellipsis if something was lost.
pub fn fit(s: &str, w: usize) -> String {
    if text::width(s, 1) <= w {
        return s.to_string();
    }
    let mut out = String::new();
    let mut at = 0;
    for c in s.chars() {
        let cw = text::char_width(c, at, 1);
        if at + cw + 1 > w {
            break;
        }
        out.push(c);
        at += cw;
    }
    if w > 0 {
        out.push('…');
    }
    out
}

/// Draw `s` at `x` if it fits before `end`; returns the next free column.
fn put(buf: &mut Cells, x: u16, y: u16, end: u16, s: &str, style: Style) -> u16 {
    let w = text::width(s, 1) as u16;
    if x >= end {
        return x;
    }
    buf.set_stringn(x, y, s, (end - x) as usize, style);
    (x + w).min(end)
}

/// Colour of a file's icon, by what kind of file it is.
fn icon_color(theme: &Theme, name: &str) -> Color {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        // Yellow is kept for folders.
        "rs" | "html" | "htm" | "svg" | "xml" => theme.orange,
        "lua" | "c" | "h" | "cpp" | "hpp" | "cc" | "css" | "scss" | "ts" | "tsx" | "py" => theme.blue,
        "go" | "md" | "markdown" | "txt" | "js" | "mjs" | "jsx" => theme.sky,
        "sh" | "bash" | "fish" | "zsh" => theme.green,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "pdf" => theme.purple,
        "toml" | "yaml" | "yml" | "ini" | "conf" | "cfg" | "kdl" | "json" | "jsonc" | "lock" | "log" => theme.navy,
        _ if name.starts_with(".git") => theme.red,
        _ => theme.text,
    }
}

fn git_color(theme: &Theme, status: Option<char>) -> Option<Color> {
    Some(match status? {
        'M' => theme.yellow,
        'A' => theme.green,
        '?' => theme.orange,
        _ => theme.red,
    })
}

fn git_mark(status: char) -> &'static str {
    match status {
        'M' => "\u{f0131}",
        'A' => "\u{f046}",
        '?' => "\u{f128}",
        'D' => "✖",
        _ => "\u{e727}",
    }
}

/// The tab line. `offset` columns on the left sit over the sidebar and carry
/// its title, so tabs line up with the text they belong to.
pub fn tabs(app: &mut App, f: &mut Frame, area: Rect, offset: u16) {
    let theme = app.theme;
    let icons = app.cfg.editor.icons;
    let buf = f.buffer_mut();
    let fill = Style::new().fg(theme.text).bg(theme.surface);
    buf.set_style(area, fill);
    if offset > 0 {
        let title = "File Tree & Outline";
        let style = Style::new().fg(theme.text).bg(theme.bg).add_modifier(Modifier::BOLD);
        buf.set_style(Rect { width: offset, ..area }, style);
        let tw = title.len() as u16;
        if offset > tw {
            buf.set_string(area.x + (offset - tw) / 2, area.y, title, style);
        }
    }
    let start = area.x + offset;
    let end = area.right();
    let room = (end - start) as usize;
    let labels: Vec<String> = app.bufs.iter().map(|b| fit(&b.name(), 30)).collect();
    // Padding shrinks when the tabs would not otherwise fit.
    let total = |pad: usize| labels.iter().map(|l| text::width(l, 1) + 2 * pad + if icons { 6 } else { 4 }).sum::<usize>();
    let pad = (1..=5).rev().find(|p| total(*p) <= room).unwrap_or(1);
    let widths: Vec<usize> = labels.iter().map(|l| text::width(l, 1) + 2 * pad + if icons { 6 } else { 4 }).collect();
    let mut first = 0;
    while first < app.cur && widths[first..=app.cur].iter().sum::<usize>() > room {
        first += 1;
    }
    let mut x = start;
    for i in first..app.bufs.len() {
        let w = widths[i] as u16;
        if x + w > end && i != app.cur {
            break;
        }
        let cur = i == app.cur;
        let modified = app.bufs[i].modified();
        let bg = if cur { theme.surface2 } else { theme.surface };
        let mut style = Style::new().fg(if modified { theme.yellow } else if cur { theme.bright } else { theme.text }).bg(bg);
        if cur {
            style = style.add_modifier(Modifier::BOLD);
        }
        let edge = Style::new().fg(bg).bg(theme.surface);
        let x0 = x;
        x = put(buf, x, area.y, end, "\u{e0ba}", edge);
        x = put(buf, x, area.y, end, &" ".repeat(pad), style);
        if icons {
            x = put(buf, x, area.y, end, tree::icon(&labels[i], false, false), Style::new().fg(theme.bright).bg(bg));
            x = put(buf, x, area.y, end, " ", style);
        }
        x = put(buf, x, area.y, end, &labels[i], style);
        x = put(buf, x, area.y, end, &" ".repeat(pad), style);
        let button = match (modified, cur) {
            (true, _) => "\u{f0deb}",
            (false, true) => "\u{f00d}",
            (false, false) => "×",
        };
        let bx = x;
        x = put(buf, x, area.y, end, button, Style::new().fg(if modified { theme.yellow } else if cur { theme.text } else { theme.dim }).bg(bg));
        x = put(buf, x, area.y, end, " ", style);
        x = put(buf, x, area.y, end, "\u{e0bc}", edge);
        app.lay.hits.add(Rect { x: x0, y: area.y, width: x - x0, height: 1 }, Hit::Tab(i));
        if bx < end {
            app.lay.hits.add(Rect { x: bx.saturating_sub(1), y: area.y, width: 3.min(end - bx + 1), height: 1 }, Hit::TabClose(i));
        }
        if x >= end {
            break;
        }
    }
}

/// Whether the row at `i`, or its ancestor at `level`, is the last child.
fn last_at(rows: &[tree::Row], i: usize, level: usize) -> bool {
    rows[i + 1..].iter().find(|r| r.depth <= level).is_none_or(|r| r.depth < level)
}

fn tree_rows(app: &mut App, buf: &mut Cells, tr: Rect) {
    let theme = app.theme;
    let icons = app.cfg.editor.icons;
    let w = tr.width;
    app.tree.follow(tr.height as usize);
    let marker = Style::new().fg(theme.dim);
    for y in 0..tr.height as usize {
        let i = app.tree.scroll + y;
        let Some(row) = app.tree.rows.get(i) else { break };
        let sy = tr.y + y as u16;
        let bg = if i == app.tree.sel { theme.surface2 } else { theme.bg };
        buf.set_style(Rect { x: tr.x, y: sy, width: w, height: 1 }, Style::new().bg(bg));
        let end = tr.right();
        if i == app.tree.sel {
            buf.set_string(tr.x, sy, "▎", Style::new().fg(if app.focus == Focus::Tree { theme.sky } else { theme.navy }).bg(bg));
        }
        let mut x = tr.x + 1;
        // Guide lines: one two-cell step per level, as neo-tree draws them.
        for level in 0..=row.depth {
            let cell = if level < row.depth {
                if level > 0 && !last_at(&app.tree.rows, i, level) { "│ " } else { "  " }
            } else if row.is_dir {
                if row.open { "▼ " } else { "▶ " }
            } else if last_at(&app.tree.rows, i, level) {
                "└ "
            } else {
                "│ "
            };
            let style = if level == row.depth && row.is_dir { Style::new().fg(theme.blue) } else { marker };
            x = put(buf, x, sy, end, cell, style.bg(bg));
        }
        let status = app.repo.as_ref().and_then(|r| r.status.get(&row.path)).copied();
        let cut = app.tree.clip.as_ref().is_some_and(|c| c.1 && c.0 == row.path);
        if icons {
            let fg = if row.is_dir { theme.yellow } else { icon_color(&theme, &row.name) };
            x = put(buf, x, sy, end, tree::icon(&row.name, row.is_dir, row.open), Style::new().fg(fg).bg(bg));
            x = put(buf, x, sy, end, " ", Style::new().bg(bg));
        }
        let mut name = Style::new().fg(git_color(&theme, status).unwrap_or(if row.is_dir { theme.green } else { theme.text })).bg(bg);
        if row.is_dir || status == Some('U') {
            name = name.add_modifier(Modifier::BOLD);
        }
        if cut {
            name = name.fg(theme.dim);
        } else if status.is_none() && row.name.starts_with('.') {
            name = name.fg(theme.navy);
        }
        let unsaved = !row.is_dir && app.bufs.iter().any(|b| b.path.as_ref() == Some(&row.path) && b.modified());
        let tail = if unsaved { 5 } else { 0 } + if status.is_some() && !row.is_dir { 3 } else { 0 };
        let room = (end.saturating_sub(x) as usize).saturating_sub(tail + 1);
        x = put(buf, x, sy, end, &fit(&row.name, room), name);
        if unsaved {
            x = put(buf, x, sy, end, " [+]", Style::new().fg(theme.yellow).bg(bg));
        }
        if let Some(s) = status.filter(|_| !row.is_dir) {
            put(buf, x + 1, sy, end, git_mark(s), Style::new().fg(git_color(&theme, status).unwrap_or(theme.text)).bg(bg));
        }
        app.lay.hits.add(Rect { x: tr.x, y: sy, width: w, height: 1 }, Hit::TreeRow(i));
    }
}

fn list_rows(app: &mut App, buf: &mut Cells, tr: Rect) {
    let theme = app.theme;
    let icons = app.cfg.editor.icons;
    let items = app.side_items();
    app.side_sel = app.side_sel.min(items.len().saturating_sub(1));
    let h = tr.height as usize;
    let scroll = (app.side_sel + 1).saturating_sub(h);
    if items.is_empty() {
        let what = if app.side == Side::Git { if app.repo.is_some() { "(no changes)" } else { "(not a git repository)" } } else { "(no open files)" };
        buf.set_stringn(tr.x + 2, tr.y, what, tr.width as usize - 2, theme.muted());
    }
    for y in 0..h {
        let i = scroll + y;
        let Some((path, label, status)) = items.get(i) else { break };
        let sy = tr.y + y as u16;
        let bg = if i == app.side_sel { theme.surface2 } else { theme.bg };
        buf.set_style(Rect { x: tr.x, y: sy, width: tr.width, height: 1 }, Style::new().bg(bg));
        if i == app.side_sel {
            buf.set_string(tr.x, sy, "▎", Style::new().fg(if app.focus == Focus::Tree { theme.sky } else { theme.navy }).bg(bg));
        }
        let end = tr.right();
        let mut x = tr.x + 2;
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| label.clone());
        if icons {
            x = put(buf, x, sy, end, tree::icon(&name, false, false), Style::new().fg(icon_color(&theme, &name)).bg(bg));
            x = put(buf, x, sy, end, " ", Style::new().bg(bg));
        }
        let room = (end.saturating_sub(x) as usize).saturating_sub(4);
        // A long path keeps its file name.
        let shown = if text::width(label, 1) > room { format!("…{}", label.chars().rev().take(room.saturating_sub(1)).collect::<Vec<_>>().into_iter().rev().collect::<String>()) } else { label.clone() };
        x = put(buf, x, sy, end, &shown, Style::new().fg(git_color(&theme, *status).unwrap_or(theme.text)).bg(bg));
        if let Some(s) = status {
            put(buf, x + 1, sy, end, git_mark(*s), Style::new().fg(git_color(&theme, *status).unwrap_or(theme.text)).bg(bg));
        }
        app.lay.hits.add(Rect { x: tr.x, y: sy, width: tr.width, height: 1 }, Hit::ListRow(i));
    }
}

fn outline_rows(app: &mut App, buf: &mut Cells, or: Rect) {
    let theme = app.theme;
    let w = or.width;
    let h = or.height as usize;
    if app.outline_seen != app.outline_sel {
        app.outline_seen = app.outline_sel;
        if app.outline_sel < app.outline_scroll {
            app.outline_scroll = app.outline_sel;
        } else if h > 0 && app.outline_sel >= app.outline_scroll + h {
            app.outline_scroll = app.outline_sel + 1 - h;
        }
    }
    app.outline_scroll = app.outline_scroll.min(app.outline.len().saturating_sub(h));
    if app.outline.is_empty() && h > 0 {
        buf.set_stringn(or.x + 2, or.y, "(no symbols)", w as usize - 2, theme.muted());
    }
    let cursor_line = app.bufs.get(app.cur).map(|b| b.cursor.line).unwrap_or(0);
    let here = outline::current(&app.outline, cursor_line);
    let markdown = app.bufs.get(app.cur).is_some_and(|b| b.filetype == "markdown");
    for y in 0..h {
        let i = app.outline_scroll + y;
        let Some(s) = app.outline.get(i) else { break };
        let sy = or.y + y as u16;
        let bg = if app.focus == Focus::Outline && i == app.outline_sel { theme.surface2 } else { theme.bg };
        buf.set_style(Rect { x: or.x, y: sy, width: w, height: 1 }, Style::new().bg(bg));
        let end = or.right();
        let mut x = (or.x + 1 + s.depth as u16 * 2).min(or.x + w / 2);
        let parent = app.outline.get(i + 1).is_some_and(|n| n.depth > s.depth);
        // The symbol the cursor is in stands out, as Tagbar highlights it.
        let name = if here == Some(i) { Style::new().fg(theme.bright).bg(theme.dim).add_modifier(Modifier::BOLD) } else { Style::new().fg(theme.text).bg(bg) };
        if s.kind == outline::GROUP {
            x = put(buf, x, sy, end, "▼ ", Style::new().fg(theme.blue).bg(bg));
            put(buf, x, sy, end, &s.name, Style::new().fg(theme.sky).bg(bg).add_modifier(Modifier::BOLD));
        } else if parent && !markdown {
            x = put(buf, x, sy, end, "▼ ", Style::new().fg(theme.blue).bg(bg));
            let room = (end.saturating_sub(x) as usize).saturating_sub(s.kind.len() + 4);
            x = put(buf, x, sy, end, &fit(&s.name, room), if here == Some(i) { name } else { Style::new().fg(theme.blue).bg(bg).add_modifier(Modifier::BOLD) });
            put(buf, x, sy, end, &format!(" : {}", s.kind), Style::new().fg(theme.sky).bg(bg));
        } else {
            if !markdown {
                x = put(buf, x, sy, end, &format!("[{}] ", s.line + 1), Style::new().fg(theme.navy).bg(bg));
            }
            let room = (end.saturating_sub(x) as usize).saturating_sub(1);
            put(buf, x, sy, end, &fit(&s.name, room), name);
        }
        app.lay.hits.add(Rect { x: or.x, y: sy, width: w, height: 1 }, Hit::OutlineRow(i));
    }
}

pub fn sidebar(app: &mut App, f: &mut Frame, area: Rect) {
    let theme = app.theme;
    let w = area.width - 1;
    let side = Rect { width: w, ..area };
    app.lay.side = side;
    let buf = f.buffer_mut();
    for y in area.y..area.bottom() {
        buf.set_string(area.right() - 1, y, "│", theme.dim());
    }
    app.lay.hits.add(Rect { x: area.right() - 1, width: 1, ..area }, Hit::SideBorder);
    if side.height < 8 || w < 12 {
        return;
    }

    // Source tabs: each as wide as its label needs, spare room shared out.
    // Icons get two cells, since terminals draw these glyphs wide.
    let sources = [(Side::Files, "\u{f0219}", "Files"), (Side::Buffers, "\u{f021a}", "Buffers"), (Side::Git, "\u{f02a2}", "Git")];
    let icons = app.cfg.editor.icons && w >= 30;
    let natural: Vec<u16> = sources.iter().map(|s| s.2.len() as u16 + 2 + if icons { 3 } else { 0 }).collect();
    let spare = w.saturating_sub(natural.iter().sum());
    let mut x = side.x;
    for (i, (src, icon, label)) in sources.iter().enumerate() {
        let tw = if i == 2 { side.right().saturating_sub(x) } else { (natural[i] + spare / 3).min(side.right().saturating_sub(x)) };
        let on = *src == app.side;
        let style = if on { Style::new().fg(theme.bg).bg(theme.sky).add_modifier(Modifier::BOLD) } else { Style::new().fg(theme.text).bg(theme.surface) };
        let rect = Rect { x, y: side.y, width: tw, height: 1 };
        buf.set_style(rect, style);
        let lw = label.len() as u16 + if icons { 3 } else { 0 };
        let mut lx = x + tw.saturating_sub(lw) / 2;
        if icons {
            buf.set_stringn(lx, side.y, icon, 1, if on { style } else { style.fg(theme.sky) });
            lx += 3;
        }
        buf.set_stringn(lx, side.y, label, rect.right().saturating_sub(lx) as usize, style);
        app.lay.hits.add(rect, Hit::SideTab(i));
        x += tw;
    }

    // One empty row under the tabs keeps the list from crowding them.
    let show_outline = !app.bufs.is_empty();
    let below = side.height - 2;
    let top_h = if show_outline { ((below as f32 - 1.0) * app.state.sidebar_ratio.clamp(0.2, 0.9)) as u16 } else { below }.max(3);
    let top = Rect { x: side.x, y: side.y + 2, width: w, height: top_h };
    if app.side == Side::Files {
        // The root folder heads the tree.
        let mut rx = top.x + 1;
        if app.cfg.editor.icons {
            buf.set_string(rx, top.y, "\u{f07c}", Style::new().fg(theme.yellow).bg(theme.bg));
            rx += 3;
        }
        buf.set_string(rx, top.y, fit(&tilde(&app.tree.root), side.right().saturating_sub(rx + 1) as usize), Style::new().fg(theme.blue).bg(theme.bg).add_modifier(Modifier::BOLD));
        let tr = Rect { y: top.y + 1, height: top.height - 1, ..top };
        app.lay.tree = tr;
        if app.tree.rows.is_empty() {
            buf.set_stringn(tr.x + 3, tr.y, "(empty folder)", w as usize - 3, theme.muted());
        }
        tree_rows(app, buf, tr);
    } else {
        app.lay.tree = top;
        list_rows(app, buf, top);
    }

    if !show_outline {
        app.lay.outline = Rect::default();
        return;
    }
    let oy = top.bottom();
    buf.set_string(side.x, oy, "─".repeat(w as usize), theme.dim());
    buf.set_string(area.right() - 1, oy, "┤", theme.dim());
    app.lay.hits.add(Rect { x: side.x, y: oy, width: w, height: 1 }, Hit::SideSplit);
    let or = Rect { x: side.x, y: oy + 1, width: w, height: side.bottom().saturating_sub(oy + 1) };
    app.lay.outline = or;
    outline_rows(app, buf, or);
}

pub fn status(app: &mut App, f: &mut Frame, area: Rect) {
    let theme = app.theme;
    let icons = app.cfg.editor.icons;
    let bar = theme.bar();
    let buf = f.buffer_mut();
    buf.set_style(area, bar);
    app.lay.hits.add(area, Hit::Status);
    let end = area.right();

    let selecting = app.bufs.get(app.cur).is_some_and(|b| app.ed.selection(b).is_some());
    let (label, block) = match app.ed.mode {
        Mode::Cua if selecting => ("CUA-MODE (selecting)", Style::new().fg(theme.dim).bg(theme.yellow)),
        Mode::Cua => ("CUA-MODE", Style::new().fg(theme.dim).bg(theme.yellow)),
        _ if matches!(app.overlay, Some(Overlay::Cmdline(_))) => ("COMMAND", Style::new().fg(theme.bright).bg(theme.blue)),
        Mode::Normal => ("NORMAL", Style::new().fg(theme.bright).bg(theme.navy)),
        Mode::Insert => ("INSERT", Style::new().fg(theme.bright).bg(theme.purple)),
        Mode::Visual => ("VISUAL", Style::new().fg(theme.bright).bg(theme.green)),
        Mode::VisualLine => ("V-LINE", Style::new().fg(theme.bright).bg(theme.green)),
    };
    let block = block.add_modifier(Modifier::BOLD);
    let mut x = put(buf, area.x, area.y, end, &format!(" {}{label} ", if icons { "\u{e7c5} " } else { "" }), block);

    // Right side first; the left uses what remains.
    let mut right: Vec<(String, Color)> = Vec::new();
    let (wrap, spell, pending) = (app.wrap(), app.spell_on(), app.ed.pending());
    let mut position = String::new();
    if let Some(b) = app.bufs.get(app.cur) {
        if !pending.is_empty() {
            right.push((pending, theme.yellow));
        }
        if let Some((n, total)) = app.ed.search.count(b) {
            right.push((format!("[{n}/{total}]"), theme.sky));
        }
        if wrap {
            right.push(("↩ WRAP".into(), theme.green));
        }
        if spell {
            right.push((format!("{}SPELL", if icons { "\u{f04c6} " } else { "" }), theme.yellow));
        }
        if b.crlf {
            right.push(("CRLF".into(), theme.text));
        }
        right.push((if b.expand_tab { format!("Spaces: {}", b.tab_width) } else { format!("Tab: {}", b.tab_width) }, theme.text));
        right.push((format!("{}{}", b.filetype, if icons { format!(" {}", tree::icon(&b.name(), false, false)) } else { String::new() }), theme.text));
        position = format!(" Ln {}, Col {} ", b.cursor.line + 1, text::x_of(&b.line(b.cursor.line), b.cursor.col, b.tab_width) + 1);
    }
    let pos_w = text::width(&position, 1);
    let right_w: usize = right.iter().map(|r| text::width(&r.0, 1) + 2).sum::<usize>() + pos_w;
    let mut limit = end;
    if (area.width as usize) > right_w + 30 {
        limit = end - right_w as u16;
        let mut rx = limit;
        for (s, c) in &right {
            rx = put(buf, rx + 1, area.y, end, s, Style::new().fg(*c).bg(theme.surface)) + 1;
        }
        put(buf, end - pos_w as u16, area.y, end, &position, block);
    } else if (area.width as usize) > pos_w + 24 {
        limit = end - pos_w as u16;
        put(buf, limit, area.y, end, &position, block);
    }

    let room = |x: u16| limit.saturating_sub(x) as usize;
    x += 1;
    if let Some(b) = app.bufs.get(app.cur) {
        let name = b.path.as_ref().map(|p| tilde(p)).unwrap_or_else(|| b.name());
        let max = room(x).saturating_sub(6);
        // A long path keeps its file name.
        let shown = if text::width(&name, 1) > max { format!("…{}", name.chars().rev().take(max.saturating_sub(1)).collect::<Vec<_>>().into_iter().rev().collect::<String>()) } else { name };
        x = put(buf, x, area.y, limit, &shown, bar);
        if b.modified() {
            x = put(buf, x, area.y, limit, " ●", bar);
        }
        if b.readonly {
            x = put(buf, x, area.y, limit, if icons { " \u{f033e}" } else { " [RO]" }, bar);
        }
        x += 2;
    }
    if let Some(r) = &app.repo
        && !r.branch.is_empty()
        && room(x) > r.branch.len() + 4
    {
        x = put(buf, x, area.y, limit, &format!("· {}", r.branch), bar) + 2;
    }
    if !matches!(app.overlay, Some(Overlay::Cmdline(_)))
        && let Some((m, err, _)) = &app.msg
        && room(x) > 4
    {
        put(buf, x, area.y, limit, &fit(m, room(x) - 1), Style::new().fg(if *err { theme.red } else { theme.green }).bg(theme.surface));
    }
}

/// The start screen: logo, a column of actions with their keys on the right,
/// and a short reminder of the main shortcuts.
const LOGO: &[&str] = &[
    "███╗   ██╗  █████╗  ████████╗ ██╗   ██╗ ██╗ ███╗   ███╗",
    "████╗  ██║ ██╔══██╗ ╚══██╔══╝ ██║   ██║ ██║ ████╗ ████║",
    "██╔██╗ ██║ ███████║    ██║    ██║   ██║ ██║ ██╔████╔██║",
    "██║╚██╗██║ ██╔══██║    ██║    ╚██╗ ██╔╝ ██║ ██║╚██╔╝██║",
    "██║ ╚████║ ██║  ██║    ██║     ╚████╔╝  ██║ ██║ ╚═╝ ██║",
    "╚═╝  ╚═══╝ ╚═╝  ╚═╝    ╚═╝      ╚═══╝   ╚═╝ ╚═╝     ╚═╝",
];

const QUICK_HELP: &[&str] = &["  ,        - Commands menu", "  Ctrl+P   - Find file", "  Ctrl+B   - Toggle sidebar", "  Ctrl+E   - Cycle focus", "  Ctrl+T   - New file", "  F1       - Key reference", "  Alt+C    - Toggle CUA mode"];

pub fn dashboard(app: &mut App, f: &mut Frame, area: Rect) {
    let theme = app.theme;
    let buttons = app.dashboard_buttons();
    let buf = f.buffer_mut();
    let bw = 50u16.min(area.width.saturating_sub(4));
    // A short window drops the reminder first, then the logo.
    let logo = area.width as usize >= text::width(LOGO[0], 1) + 2 && area.height >= 21;
    let footer = area.height >= 36;
    let need = if logo { LOGO.len() as u16 + 3 } else { 2 } + buttons.len() as u16 * 2 + if footer { QUICK_HELP.len() as u16 + 6 } else { 0 };
    let mut y = area.y + area.height.saturating_sub(need) / 2;
    let center = |buf: &mut Cells, y: u16, s: &str, style: Style| {
        let sw = text::width(s, 1) as u16;
        if y < area.bottom() && sw <= area.width {
            buf.set_string(area.x + (area.width - sw) / 2, y, s, style);
        }
    };
    if logo {
        for l in LOGO {
            center(buf, y, l, theme.base());
            y += 1;
        }
        y += 3;
    } else {
        center(buf, y, "natvim", theme.title());
        y += 2;
    }
    let x = area.x + (area.width - bw) / 2;
    for (i, (key, label, _)) in buttons.iter().enumerate() {
        if y >= area.bottom() {
            return;
        }
        let label = if app.cfg.editor.icons { label.to_string() } else { label.split_once("  ").map(|l| l.1.to_string()).unwrap_or_default() };
        buf.set_stringn(x, y, &label, bw as usize - 2, theme.base());
        buf.set_string(x + bw - 1, y, key.to_string(), theme.base());
        app.lay.hits.add(Rect { x, y, width: bw, height: 1 }, Hit::DashButton(i));
        y += 2;
    }
    if !footer {
        return;
    }
    y += 1;
    let hw = QUICK_HELP.iter().map(|l| l.len()).max().unwrap_or(0) as u16;
    let hx = area.x + area.width.saturating_sub(hw) / 2;
    center(buf, y, "Quick Help", theme.base());
    y += 2;
    for l in QUICK_HELP {
        if y < area.bottom() {
            buf.set_stringn(hx, y, l, area.width.saturating_sub(hx - area.x) as usize, theme.base());
        }
        y += 1;
    }
    if !app.date.is_empty() {
        center(buf, y + 1, &format!("{}{}", if app.cfg.editor.icons { "\u{f00f0} " } else { "" }, app.date), theme.base());
    }
}
