//! Things drawn over the main window: the command line and its labelled
//! completions, right-click menus, dialogs, the leader menu and the help page.

use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::Span,
    widgets::{Block, BorderType, Borders, Clear},
    Frame,
};

use super::chrome::fit;
use crate::app::{App, Hit, Overlay};
use crate::command::COMMANDS;
use crate::text;

const COMPLETION_ROWS: usize = 10;

fn boxed(app: &mut App, f: &mut Frame, rect: Rect, title: &str) -> Rect {
    let theme = app.theme;
    f.render_widget(Clear, rect);
    let mut block = Block::default().borders(Borders::ALL).border_type(BorderType::Rounded).border_style(theme.border(true)).style(theme.base());
    if !title.is_empty() {
        block = block.title(Span::styled(format!(" {title} "), theme.title()));
    }
    let inner = block.inner(rect);
    f.render_widget(block, rect);
    inner
}

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let (w, h) = (w.min(area.width), h.min(area.height));
    Rect { x: area.x + (area.width - w) / 2, y: area.y + (area.height - h) / 2, width: w, height: h }
}

pub fn cmdline(app: &mut App, f: &mut Frame, row: Rect) {
    let theme = app.theme;
    let Some(Overlay::Cmdline(c)) = &app.overlay else { return };
    let buf = f.buffer_mut();
    buf.set_style(row, theme.base());
    buf.set_string(row.x, row.y, " ".repeat(row.width as usize), theme.base());
    buf.set_string(row.x, row.y, c.kind.to_string(), Style::new().fg(theme.sky).bg(theme.bg).add_modifier(Modifier::BOLD));
    let (shown, cx) = c.input.view(row.width as usize - 2);
    buf.set_string(row.x + 1, row.y, &shown, theme.base());
    app.cursor = Some((row.x + 1 + cx as u16, row.y));
    if c.kind != ':' && c.input.text.is_empty() {
        buf.set_stringn(row.x + 2, row.y, "search (regex)   Enter find   Esc cancel", row.width as usize - 2, theme.dim());
    }

    let n = c.items.len().min(COMPLETION_ROWS);
    if n == 0 || row.y < n as u16 + 3 {
        return;
    }
    let label_w = c.items.iter().map(|i| text::width(&i.label, 1)).max().unwrap_or(0).min(30);
    let w = (c.items.iter().map(|i| text::width(&i.desc, 1)).max().unwrap_or(0) + label_w + 7).clamp(30, row.width as usize) as u16;
    let rect = Rect { x: row.x, y: row.y - n as u16 - 2, width: w, height: n as u16 + 2 };
    let (items, sel, scroll, total) = (c.items.clone(), c.sel, c.scroll, c.items.len());
    let inner = boxed(app, f, rect, "");
    app.lay.hits.modal_barrier();
    app.lay.hits.add(app.lay.size, Hit::Backdrop);
    let buf = f.buffer_mut();
    for y in 0..n {
        let i = scroll + y;
        let Some(item) = items.get(i) else { break };
        let sy = inner.y + y as u16;
        let on = sel == Some(i);
        let bg = if on { theme.surface2 } else { theme.bg };
        buf.set_style(Rect { x: inner.x, y: sy, width: inner.width, height: 1 }, Style::new().bg(bg));
        let mut label = Style::new().fg(if on { theme.bright } else { theme.text }).bg(bg);
        if on {
            label = label.add_modifier(Modifier::BOLD);
        }
        buf.set_stringn(inner.x + 1, sy, fit(&item.label, label_w), label_w, label);
        let dx = label_w + 3;
        if (inner.width as usize) > dx + 1 {
            buf.set_string(inner.x + dx as u16, sy, fit(&item.desc, inner.width as usize - dx - 1), Style::new().fg(theme.blue).bg(bg).add_modifier(Modifier::ITALIC));
        }
        app.lay.hits.add(Rect { x: inner.x, y: sy, width: inner.width, height: 1 }, Hit::Completion(i));
    }
    // Scrollbar on the border when the list is longer than the box.
    if total > n {
        let size = (n * n / total).max(1);
        let pos = (scroll * n / total).min(n - size);
        for y in pos..pos + size {
            buf.set_string(rect.right() - 1, inner.y + y as u16, "█", theme.dim());
        }
    }
}

pub fn menu(app: &mut App, f: &mut Frame, area: Rect) {
    let theme = app.theme;
    let Some(Overlay::Menu(m)) = &app.overlay else { return };
    let label_w = m.items.iter().map(|i| text::width(&i.label, 1)).max().unwrap_or(0);
    let hint_w = m.items.iter().map(|i| text::width(&i.hint, 1)).max().unwrap_or(0);
    let w = ((label_w + hint_w + 2 + if hint_w > 0 { 2 } else { 0 }) as u16).min(area.width);
    let h = (m.items.len() as u16).min(area.height);
    let inner = Rect { x: m.x.min(area.right().saturating_sub(w)), y: if m.y + h > area.bottom() { m.y.saturating_sub(h).max(area.y) } else { m.y }, width: w, height: h };
    let rows: Vec<(String, String, bool)> = m.items.iter().map(|i| (i.label.clone(), i.hint.clone(), i.action.is_some())).collect();
    let sel = m.sel;
    app.lay.hits.modal_barrier();
    app.lay.hits.add(area, Hit::Backdrop);
    app.lay.hits.add(inner, Hit::Status);
    let buf = f.buffer_mut();
    let plain = Style::new().fg(theme.text).bg(theme.surface);
    for (i, (label, hint, active)) in rows.iter().enumerate().take(inner.height as usize) {
        let sy = inner.y + i as u16;
        buf.set_string(inner.x, sy, " ".repeat(inner.width as usize), plain);
        if !active {
            buf.set_string(inner.x, sy, "─".repeat(inner.width as usize), Style::new().fg(theme.dim).bg(theme.surface));
            continue;
        }
        let style = if i == sel { Style::new().fg(theme.bright).bg(theme.surface2) } else { plain };
        buf.set_style(Rect { x: inner.x, y: sy, width: inner.width, height: 1 }, style);
        buf.set_stringn(inner.x + 1, sy, label, inner.width as usize - 1, style);
        let hw = text::width(hint, 1) as u16;
        if hw > 0 && inner.width > hw + 2 {
            buf.set_string(inner.right() - hw - 1, sy, hint, style);
        }
        app.lay.hits.add(Rect { x: inner.x, y: sy, width: inner.width, height: 1 }, Hit::MenuItem(i));
    }
}

pub fn confirm(app: &mut App, f: &mut Frame, area: Rect) {
    let theme = app.theme;
    let Some(Overlay::Confirm(c)) = &app.overlay else { return };
    let (title, lines, buttons, sel) = (c.title.clone(), c.lines.clone(), c.buttons.clone(), c.sel);
    let buttons_w: usize = buttons.iter().map(|b| text::width(&b.0, 1) + 4).sum::<usize>() + buttons.len().saturating_sub(1) * 2;
    let w = lines.iter().map(|l| text::width(l, 1)).max().unwrap_or(0).max(buttons_w).max(text::width(&title, 1) + 2) as u16 + 6;
    let rect = centered(area, w, lines.len() as u16 + 5);
    let inner = boxed(app, f, rect, &title);
    app.lay.hits.modal_barrier();
    app.lay.hits.add(area, Hit::Backdrop);
    let buf = f.buffer_mut();
    for (i, l) in lines.iter().enumerate() {
        if (i as u16) < inner.height {
            buf.set_stringn(inner.x + 2, inner.y + 1 + i as u16, l, inner.width.saturating_sub(3) as usize, theme.base());
        }
    }
    let by = inner.bottom().saturating_sub(1);
    let mut x = inner.x + inner.width.saturating_sub(buttons_w as u16) / 2;
    for (i, (label, key)) in buttons.iter().enumerate() {
        let s = format!("  {label}  ");
        let bw = text::width(&s, 1) as u16;
        let style = if i == sel { Style::new().fg(theme.bg).bg(theme.blue).add_modifier(Modifier::BOLD) } else { Style::new().fg(theme.text).bg(theme.surface2) };
        buf.set_stringn(x, by, &s, inner.right().saturating_sub(x) as usize, style);
        // The letter that answers the dialog.
        if let Some(at) = label.to_lowercase().chars().position(|ch| ch == *key) {
            let cx = x + 2 + at as u16;
            if cx < inner.right() {
                buf.set_style(Rect { x: cx, y: by, width: 1, height: 1 }, style.add_modifier(Modifier::UNDERLINED));
            }
        }
        app.lay.hits.add(Rect { x, y: by, width: bw, height: 1 }, Hit::Button(i));
        x += bw + 2;
    }
}

pub fn prompt(app: &mut App, f: &mut Frame, area: Rect) {
    let theme = app.theme;
    let Some(Overlay::Prompt(p)) = &app.overlay else { return };
    let title = p.title.clone();
    let rect = centered(Rect { height: area.height * 2 / 3, ..area }, 60.min(area.width.saturating_sub(4)).max(20), 3);
    let (shown, cx) = p.input.view(rect.width.saturating_sub(4) as usize);
    let inner = boxed(app, f, rect, &title);
    app.lay.hits.modal_barrier();
    app.lay.hits.add(area, Hit::Backdrop);
    f.buffer_mut().set_string(inner.x + 1, inner.y, &shown, theme.base());
    app.cursor = Some((inner.x + 1 + cx as u16, inner.y));
}

pub fn hints(app: &mut App, f: &mut Frame, area: Rect) {
    let theme = app.theme;
    let Some(Overlay::Hints(path)) = &app.overlay else { return };
    let path = path.clone();
    let items = app.leader_items(&path);
    let mut title = app.ed.leader.to_string();
    for k in &path {
        title.push_str(" » ");
        title.push(*k);
    }
    let icons = app.cfg.editor.icons;
    let col_w = items.iter().map(|i| text::width(i.label, 1)).max().unwrap_or(0) + if icons { 10 } else { 8 };
    let cols = ((area.width as usize).saturating_sub(6) / col_w.max(1)).max(1);
    let rows = items.len().div_ceil(cols).max(1);
    let h = (rows as u16 + 4).min(area.height);
    let rect = Rect { x: area.x, y: area.bottom() - h, width: area.width, height: h };
    let inner = boxed(app, f, rect, &title);
    app.lay.hits.modal_barrier();
    app.lay.hits.add(area, Hit::Backdrop);
    let buf = f.buffer_mut();
    for (i, item) in items.iter().enumerate() {
        let (col, row) = (i / rows, i % rows);
        let (x, sy) = (inner.x + 2 + (col * col_w) as u16, inner.y + 1 + row as u16);
        if sy + 1 >= inner.bottom() + 1 || x + 6 >= inner.right() {
            continue;
        }
        let group = item.action.is_none();
        buf.set_string(x, sy, item.key.to_string(), Style::new().fg(theme.sky).bg(theme.bg).add_modifier(Modifier::BOLD));
        buf.set_string(x + 2, sy, "➜", Style::new().fg(theme.red).bg(theme.bg));
        let mut lx = x + 4;
        if icons {
            buf.set_string(lx, sy, item.icon, Style::new().fg(theme.blue).bg(theme.bg));
            lx += 2;
        }
        let label = if group { format!("+{}", item.label) } else { item.label.to_string() };
        let mut style = Style::new().fg(if group { theme.blue } else { theme.text }).bg(theme.bg);
        if group {
            style = style.add_modifier(Modifier::BOLD);
        }
        buf.set_stringn(lx, sy, label, inner.right().saturating_sub(lx) as usize, style);
    }
}

const KEYS: &[(&str, &[(&str, &str)])] = &[
    (
        "Everywhere",
        &[
            ("Ctrl+S", "Save"),
            ("Ctrl+T", "New file"),
            ("Ctrl+W / Ctrl+Q", "Close the file (asks if unsaved)"),
            ("F2", "Rename the file"),
            ("Ctrl+P", "Find a file by name"),
            ("Ctrl+B", "Show or hide the sidebar"),
            ("Ctrl+E", "Move between files, outline and text"),
            ("Alt+1..9, Alt+[ / ]", "Switch between open files"),
            ("Ctrl+/", "Comment or uncomment"),
            ("Alt+Up / Alt+Down", "Move the line or selection"),
            ("F3 / Shift+F3", "Next / previous search match"),
            ("Alt+C", "Switch between CUA and vi keys"),
            ("Right click", "Menu for what is under the pointer"),
        ],
    ),
    (
        "CUA mode (plain editing)",
        &[
            ("Shift+arrows", "Select"),
            ("Ctrl+C / X / V", "Copy / cut / paste"),
            ("Ctrl+Z, Ctrl+Y", "Undo, redo"),
            ("Ctrl+A", "Select everything"),
            ("Ctrl+F", "Find"),
            ("Ctrl+Backspace / Delete", "Delete a word"),
            ("Tab / Shift+Tab", "Indent / outdent the selection"),
        ],
    ),
    (
        "Vi keys: moving",
        &[
            ("h j k l", "Left, down, up, right"),
            ("w b e", "Next word, previous word, end of word"),
            ("0 ^ $", "Start of line, first text, end of line"),
            ("gg G  5G", "First line, last line, line 5"),
            ("{ }", "Previous / next blank line"),
            ("%", "Matching bracket"),
            ("f x  t x  ; ,", "Jump to a character on the line, repeat"),
            ("Ctrl+D / Ctrl+U", "Half a page down / up"),
            ("/ ?  n N  *", "Search, next, previous, word under cursor"),
            ("zz zt zb", "Put the cursor line in the middle, top, bottom"),
        ],
    ),
    (
        "Vi keys: changing",
        &[
            ("i a I A o O", "Start typing: before, after, line start, line end, new line"),
            ("Esc or jj", "Stop typing"),
            ("d c y + motion", "Delete, change, copy (dw, c$, yy, dd)"),
            ("iw i\" i( i{ ip", "Inside a word, quotes, brackets, paragraph (ciw, di\")"),
            ("x r J ~", "Delete a character, replace it, join lines, swap case"),
            ("p P", "Paste after / before"),
            ("u  Ctrl+R  .", "Undo, redo, repeat the last change"),
            ("v V", "Select characters / lines, then d c y > <"),
            ("> <", "Indent / outdent"),
            ("\\ or za", "Open or close the fold here"),
            (":", "Command line (commands are listed below)"),
        ],
    ),
    (
        "File tree",
        &[
            ("Enter, l, double click", "Open"),
            ("a / A", "New file / new folder"),
            ("r, d", "Rename, delete (to the trash when possible)"),
            ("x y p", "Cut, copy, paste"),
            (".", "Show or hide hidden files"),
            ("-  C", "Go up a folder, make the selected folder the root"),
            ("R  z", "Reload, collapse everything"),
        ],
    ),
];

fn help_lines(app: &App) -> Vec<(String, String, bool)> {
    let mut out = Vec::new();
    for (title, keys) in KEYS {
        out.push((title.to_string(), String::new(), true));
        out.extend(keys.iter().map(|(k, d)| (k.to_string(), d.to_string(), false)));
        out.push((String::new(), String::new(), false));
    }
    let leader = app.ed.leader;
    out.push((format!("Leader menu ({leader})"), String::new(), true));
    for item in crate::action::leader_menu() {
        if item.sub.is_empty() {
            out.push((format!("{leader}{}", item.key), item.label.to_string(), false));
        }
        for sub in &item.sub {
            out.push((format!("{leader}{}{}", item.key, sub.key), format!("{}: {}", item.label, sub.label), false));
        }
    }
    out.push((String::new(), String::new(), false));
    out.push(("Commands (type : then a name or part of a description)".to_string(), String::new(), true));
    for c in COMMANDS {
        let mut name = format!(":{}", c.name);
        if !c.args.is_empty() {
            name.push(' ');
            name.push_str(c.args);
        }
        out.push((name, c.desc.to_string(), false));
    }
    out
}

pub fn help(app: &mut App, f: &mut Frame, area: Rect) {
    let theme = app.theme;
    let Some(Overlay::Help(scroll)) = app.overlay else { return };
    let lines = help_lines(app);
    let rect = centered(area, 96.min(area.width.saturating_sub(2)), area.height.saturating_sub(2));
    let inner = boxed(app, f, rect, "Key reference");
    app.lay.hits.modal_barrier();
    app.lay.hits.add(area, Hit::Backdrop);
    app.lay.hits.add(rect, Hit::Status);
    let h = inner.height.saturating_sub(1) as usize;
    let scroll = scroll.min(lines.len().saturating_sub(h));
    app.overlay = Some(Overlay::Help(scroll));
    let buf = f.buffer_mut();
    let key_w = 28.min(inner.width as usize / 2);
    for (y, (k, d, head)) in lines.iter().skip(scroll).take(h).enumerate() {
        let sy = inner.y + y as u16;
        if *head {
            buf.set_stringn(inner.x + 1, sy, k, inner.width as usize - 1, theme.title());
        } else {
            buf.set_string(inner.x + 2, sy, fit(k, key_w), Style::new().fg(theme.orange).bg(theme.bg));
            let dx = key_w + 4;
            if (inner.width as usize) > dx {
                buf.set_string(inner.x + dx as u16, sy, fit(d, inner.width as usize - dx), theme.base());
            }
        }
    }
    let foot = format!(" ↑↓ scroll   Esc close   {}–{} of {} ", scroll + 1, (scroll + h).min(lines.len()), lines.len());
    buf.set_stringn(inner.x + 1, inner.bottom().saturating_sub(1), foot, inner.width as usize - 1, theme.muted());
}
