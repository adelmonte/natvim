//! Everything around the text: tab line, sidebar (file tree over outline),
//! status line and the dashboard shown when no file is open.

use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    Frame,
};

use crate::app::actions::tilde;
use crate::app::{App, Focus, Hit, Overlay};
use crate::edit::Mode;
use crate::text;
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

pub fn tabs(app: &mut App, f: &mut Frame, area: Rect) {
    let theme = app.theme;
    let buf = f.buffer_mut();
    buf.set_style(area, Style::new().bg(theme.surface));
    let labels: Vec<String> = app.bufs.iter().map(|b| fit(&b.name(), 28)).collect();
    let widths: Vec<usize> = labels.iter().map(|l| text::width(l, 1) + 6).collect();
    // Start far enough along that the current tab fits.
    let mut first = 0;
    while first < app.cur && widths[first..=app.cur].iter().sum::<usize>() + 2 > area.width as usize {
        first += 1;
    }
    let mut x = area.x;
    if first > 0 {
        buf.set_string(x, area.y, "‹ ", Style::new().fg(theme.comment).bg(theme.surface));
        x += 2;
    }
    for i in first..app.bufs.len() {
        let w = widths[i] as u16;
        if x + w > area.right() {
            buf.set_string(area.right() - 1, area.y, "›", Style::new().fg(theme.comment).bg(theme.surface));
            break;
        }
        let cur = i == app.cur;
        let modified = app.bufs[i].modified();
        let bg = if cur { theme.bg } else { theme.surface };
        let fg = if cur { theme.bright } else { theme.comment };
        let mut style = Style::new().fg(fg).bg(bg);
        if cur {
            style = style.add_modifier(Modifier::BOLD);
        }
        buf.set_style(Rect { x, y: area.y, width: w, height: 1 }, style);
        buf.set_string(x, area.y, if cur { "▎" } else { " " }, Style::new().fg(theme.blue).bg(bg));
        buf.set_string(x + 2, area.y, &labels[i], style);
        let mark_x = x + w - 3;
        buf.set_string(mark_x, area.y, if modified { "●" } else { "×" }, Style::new().fg(if modified { theme.orange } else { theme.dim }).bg(bg));
        app.lay.hits.add(Rect { x, y: area.y, width: w, height: 1 }, Hit::Tab(i));
        app.lay.hits.add(Rect { x: mark_x - 1, y: area.y, width: 3, height: 1 }, Hit::TabClose(i));
        x += w;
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
    if side.height < 6 {
        return;
    }

    let head = |buf: &mut ratatui::buffer::Buffer, y: u16, label: &str, focused: bool| {
        let style = Style::new().fg(if focused { theme.bright } else { theme.sky }).bg(theme.surface).add_modifier(Modifier::BOLD);
        buf.set_style(Rect { x: side.x, y, width: w, height: 1 }, style);
        buf.set_stringn(side.x + 1, y, label, w as usize - 1, style);
    };

    // File tree.
    let show_outline = !app.bufs.is_empty();
    let tree_h = if show_outline { ((side.height as f32 - 2.0) * app.state.sidebar_ratio.clamp(0.2, 0.9)) as u16 } else { side.height - 1 }.max(2);
    let root_name = app.tree.root.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "/".to_string());
    let branch = app.repo.as_ref().map(|r| format!("   {}", r.branch)).unwrap_or_default();
    head(buf, side.y, &fit(&format!("{}{}", root_name.to_uppercase(), branch), w as usize - 1), app.focus == Focus::Tree);
    app.lay.hits.add(Rect { height: 1, ..side }, Hit::SideTitle);
    let tr = Rect { x: side.x, y: side.y + 1, width: w, height: tree_h };
    app.lay.tree = tr;
    app.tree.follow(tr.height as usize);
    let current = app.bufs.get(app.cur).and_then(|b| b.path.clone());
    let icons = app.cfg.editor.icons;
    for y in 0..tr.height as usize {
        let i = app.tree.scroll + y;
        let Some(row) = app.tree.rows.get(i) else { break };
        let sy = tr.y + y as u16;
        let sel = i == app.tree.sel;
        let bg = match (sel, app.focus == Focus::Tree) {
            (true, true) => theme.surface2,
            (true, false) => theme.surface,
            _ => theme.bg,
        };
        let status = app.repo.as_ref().and_then(|r| r.status.get(&row.path)).copied();
        let mut fg = match status {
            Some('?' | 'A') => theme.green,
            Some('M') => theme.yellow,
            Some('D' | 'U') => theme.red,
            _ if row.is_dir => theme.blue,
            _ => theme.text,
        };
        if app.tree.clip.as_ref().is_some_and(|c| c.1 && c.0 == row.path) {
            fg = theme.dim;
        }
        let mut style = Style::new().fg(fg).bg(bg);
        if current.as_ref() == Some(&row.path) {
            style = style.fg(if status.is_some() { fg } else { theme.bright }).add_modifier(Modifier::BOLD);
        }
        buf.set_style(Rect { x: tr.x, y: sy, width: w, height: 1 }, style);
        let arrow = match (row.is_dir, row.open) {
            (true, true) => "▾ ",
            (true, false) => "▸ ",
            _ => "  ",
        };
        let icon = if icons { tree::icon(&row.name, row.is_dir, row.open) } else { "" };
        let label = format!("{}{arrow}{icon}{}", "  ".repeat(row.depth), row.name);
        buf.set_stringn(tr.x + 1, sy, fit(&label, w as usize - 2), w as usize - 1, style);
        if let Some(s) = status.filter(|_| !row.is_dir) {
            buf.set_string(tr.right() - 2, sy, s.to_string(), Style::new().fg(fg).bg(bg));
        }
        app.lay.hits.add(Rect { x: tr.x, y: sy, width: w, height: 1 }, Hit::TreeRow(i));
    }
    if app.tree.rows.is_empty() {
        buf.set_stringn(tr.x + 2, tr.y, "(empty folder)", w as usize - 2, theme.muted());
    }

    if !show_outline {
        app.lay.outline = Rect::default();
        return;
    }
    // Outline.
    let oy = tr.bottom();
    head(buf, oy, "OUTLINE", app.focus == Focus::Outline);
    app.lay.hits.add(Rect { x: side.x, y: oy, width: w, height: 1 }, Hit::SideSplit);
    let or = Rect { x: side.x, y: oy + 1, width: w, height: side.bottom().saturating_sub(oy + 1) };
    app.lay.outline = or;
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
    if app.outline.is_empty() {
        buf.set_stringn(or.x + 2, or.y, "(no symbols)", w as usize - 2, theme.muted());
    }
    let cursor_line = app.bufs.get(app.cur).map(|b| b.cursor.line).unwrap_or(0);
    let here = crate::outline::current(&app.outline, cursor_line);
    for y in 0..h {
        let i = app.outline_scroll + y;
        let Some(s) = app.outline.get(i) else { break };
        let sy = or.y + y as u16;
        let sel = i == app.outline_sel;
        let bg = match (sel, app.focus == Focus::Outline) {
            (true, true) => theme.surface2,
            (true, false) => theme.surface,
            _ => theme.bg,
        };
        buf.set_style(Rect { x: or.x, y: sy, width: w, height: 1 }, Style::new().bg(bg));
        let x = or.x + 1 + (s.depth as u16 * 2).min(w / 2);
        let kind_fg = match s.kind {
            "fn" | "def" | "function" => theme.blue,
            "#" => theme.orange,
            "struct" | "class" | "enum" | "trait" | "type" | "interface" => theme.yellow,
            "impl" | "mod" => theme.purple,
            _ => theme.comment,
        };
        let room = (or.right().saturating_sub(x)) as usize;
        buf.set_stringn(x, sy, s.kind, room, Style::new().fg(kind_fg).bg(bg));
        let kw = text::width(s.kind, 1) + 1;
        if room > kw + 1 {
            let mut style = Style::new().fg(if here == Some(i) { theme.bright } else { theme.text }).bg(bg);
            if here == Some(i) {
                style = style.add_modifier(Modifier::BOLD);
            }
            buf.set_string(x + kw as u16, sy, fit(&s.name, room - kw - 1), style);
        }
        app.lay.hits.add(Rect { x: or.x, y: sy, width: w, height: 1 }, Hit::OutlineRow(i));
    }
}

pub fn status(app: &mut App, f: &mut Frame, area: Rect) {
    let theme = app.theme;
    let bar = theme.bar();
    let buf = f.buffer_mut();
    buf.set_style(area, bar);
    app.lay.hits.add(area, Hit::Status);

    let (label, color) = match (app.focus, app.ed.mode) {
        _ if app.on_dashboard() => ("HOME", theme.navy),
        (Focus::Tree, _) => ("FILES", theme.navy),
        (Focus::Outline, _) => ("OUTLINE", theme.navy),
        (_, Mode::Normal) => ("NORMAL", theme.blue),
        (_, Mode::Insert) => ("INSERT", theme.green),
        (_, Mode::Visual) => ("VISUAL", theme.purple),
        (_, Mode::VisualLine) => ("V-LINE", theme.purple),
        (_, Mode::Cua) => ("CUA-MODE", theme.orange),
    };
    let mode = format!(" {label} ");
    buf.set_string(area.x, area.y, &mode, Style::new().fg(theme.bg).bg(color).add_modifier(Modifier::BOLD));
    let mut x = area.x + mode.chars().count() as u16 + 1;

    // Right side first, so the left can use what is left over.
    let mut right: Vec<(String, ratatui::style::Color)> = Vec::new();
    let wrap = app.wrap();
    let spell = app.spell_on();
    let pending = app.ed.pending();
    if let Some(b) = app.bufs.get(app.cur) {
        if !pending.is_empty() {
            right.push((pending, theme.yellow));
        }
        if let Some((n, total)) = app.ed.search.count(b) {
            right.push((format!("{n}/{total}"), theme.sky));
        }
        if b.readonly {
            right.push(("READ-ONLY".into(), theme.red));
        }
        if wrap {
            right.push(("WRAP".into(), theme.comment));
        }
        if spell {
            right.push(("SPELL".into(), theme.comment));
        }
        if b.crlf {
            right.push(("CRLF".into(), theme.comment));
        }
        right.push((format!("{}:{}", if b.expand_tab { "Spaces" } else { "Tabs" }, b.tab_width), theme.comment));
        right.push((b.filetype.clone(), theme.sky));
        let col = text::x_of(&b.line(b.cursor.line), b.cursor.col, b.tab_width) + 1;
        right.push((format!("Ln {}, Col {col}", b.cursor.line + 1), theme.text));
    }
    let right_w: usize = right.iter().map(|r| text::width(&r.0, 1) + 2).sum::<usize>() + 1;
    let show_right = (area.width as usize) > right_w + 24;
    let limit = if show_right { area.right() - right_w as u16 } else { area.right() };
    if show_right {
        let mut rx = limit + 1;
        for (s, c) in &right {
            buf.set_string(rx, area.y, s, Style::new().fg(*c).bg(theme.surface));
            rx += text::width(s, 1) as u16 + 2;
        }
    }

    let room = |x: u16| limit.saturating_sub(x) as usize;
    if let Some(b) = app.bufs.get(app.cur) {
        let name = b.path.as_ref().map(|p| tilde(p)).unwrap_or_else(|| b.name());
        // A long path keeps its file name.
        let max = room(x).min(60);
        let shown = if text::width(&name, 1) > max { format!("…{}", name.chars().rev().take(max.saturating_sub(1)).collect::<Vec<_>>().into_iter().rev().collect::<String>()) } else { name };
        buf.set_stringn(x, area.y, &shown, room(x), bar);
        x += text::width(&shown, 1) as u16;
        if b.modified() && room(x) > 2 {
            buf.set_string(x, area.y, " ●", Style::new().fg(theme.orange).bg(theme.surface));
            x += 2;
        }
        x += 2;
    } else if !app.on_dashboard() {
        let root = tilde(&app.tree.root);
        buf.set_stringn(x, area.y, &root, room(x), bar);
        x += text::width(&root, 1) as u16 + 2;
    }
    if let Some(r) = &app.repo
        && !r.branch.is_empty()
        && room(x) > r.branch.len() + 4
    {
        let s = format!(" {}", r.branch);
        buf.set_string(x, area.y, &s, Style::new().fg(theme.purple).bg(theme.surface));
        x += text::width(&s, 1) as u16 + 2;
    }
    if !matches!(app.overlay, Some(Overlay::Cmdline(_)))
        && let Some((m, err, _)) = &app.msg
        && room(x) > 4
    {
        buf.set_string(x, area.y, fit(m, room(x) - 1), Style::new().fg(if *err { theme.red } else { theme.green }).bg(theme.surface));
    }
}

pub fn dashboard(app: &mut App, f: &mut Frame, area: Rect) {
    let theme = app.theme;
    let buttons = app.dashboard_buttons();
    let recent: Vec<String> = app.state.recent.iter().filter(|r| std::path::Path::new(r).is_file()).take(5).map(|r| tilde(std::path::Path::new(r))).collect();
    let buf = f.buffer_mut();
    let w = 44u16.min(area.width.saturating_sub(4));
    let need = 5 + buttons.len() as u16 + if recent.is_empty() { 0 } else { recent.len() as u16 + 2 };
    let x = area.x + (area.width - w) / 2;
    let mut y = area.y + area.height.saturating_sub(need) / 2;
    let center = |buf: &mut ratatui::buffer::Buffer, y: u16, s: &str, style: Style| {
        let sw = text::width(s, 1) as u16;
        if y < area.bottom() && sw <= area.width {
            buf.set_string(area.x + (area.width - sw) / 2, y, s, style);
        }
    };
    center(buf, y, "n a t v i m", Style::new().fg(theme.sky).bg(theme.bg).add_modifier(Modifier::BOLD));
    center(buf, y + 1, &if app.date.is_empty() { format!("v{}", env!("CARGO_PKG_VERSION")) } else { app.date.clone() }, theme.muted());
    y += 4;
    for (i, (key, label, _)) in buttons.iter().enumerate() {
        if y >= area.bottom() {
            return;
        }
        buf.set_string(x + 2, y, format!(" {key} "), Style::new().fg(theme.bg).bg(theme.navy).add_modifier(Modifier::BOLD));
        buf.set_stringn(x + 7, y, label, w.saturating_sub(7) as usize, theme.base());
        app.lay.hits.add(Rect { x, y, width: w, height: 1 }, Hit::DashButton(i));
        y += 1;
    }
    if !recent.is_empty() && y + 2 < area.bottom() {
        y += 1;
        buf.set_string(x + 2, y, "Recent", theme.title());
        for r in &recent {
            y += 1;
            if y >= area.bottom() {
                break;
            }
            buf.set_string(x + 2, y, fit(r, w.saturating_sub(2) as usize), theme.muted());
        }
    }
}
