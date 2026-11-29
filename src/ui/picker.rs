//! The fuzzy picker: files, open buffers, recent files and text search all
//! share one list with a filter line and a preview.

use std::io::Read;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crossterm::event::KeyCode;
use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    widgets::{Block, BorderType, Borders, Clear},
    Frame,
};

use super::input::TextInput;
use crate::app::{App, Hit};
use crate::core::keys::KeyCombo;
use crate::text;
use crate::theme::Theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Files,
    Buffers,
    Recent,
    Grep,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub text: String,
    pub path: PathBuf,
    /// 1-based line of a text match, 0 for a plain file.
    pub line: usize,
    pub col: usize,
}

pub enum PickerOutcome {
    Close,
    Open(Item),
    Stay,
}

pub struct Picker {
    pub source: Source,
    pub input: TextInput,
    pub root: PathBuf,
    pub generation: u64,
    pub loading: bool,
    pub sel: usize,
    scroll: usize,
    items: Vec<Item>,
    /// Indices into `items` that match the filter, best first.
    shown: Vec<(usize, usize)>,
    typed: Option<Instant>,
    preview: Option<(PathBuf, usize, Vec<String>)>,
}

/// Subsequence match score: lower is better; None if no match. Matches in
/// the file name beat matches in the folders leading to it.
pub fn fuzzy_score(needle: &str, hay: &str) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    let hay_l = hay.to_lowercase();
    let needle = needle.to_lowercase();
    let name_at = hay_l.rfind('/').map(|i| i + 1).unwrap_or(0);
    if let Some(pos) = hay_l[name_at..].find(&needle) {
        return Some(pos + hay_l.len() / 8);
    }
    if let Some(pos) = hay_l.find(&needle) {
        return Some(200 + pos);
    }
    let mut score = 1000;
    let mut last = 0usize;
    let mut hs = hay_l.char_indices();
    for n in needle.chars().filter(|c| !c.is_whitespace()) {
        loop {
            let (i, h) = hs.next()?;
            if h == n {
                score += i.saturating_sub(last);
                last = i;
                break;
            }
        }
    }
    Some(score)
}

impl Picker {
    pub fn new(source: Source, root: PathBuf, query: &str) -> Self {
        Self { source, input: TextInput::new(query), root, generation: 0, loading: false, sel: 0, scroll: 0, items: Vec::new(), shown: Vec::new(), typed: None, preview: None }
    }

    pub fn title(&self) -> &'static str {
        match self.source {
            Source::Files => "Find file",
            Source::Buffers => "Open buffers",
            Source::Recent => "Recent files",
            Source::Grep => "Find text",
        }
    }

    fn prompt(&self) -> &'static str {
        match self.source {
            Source::Files => "Files",
            Source::Buffers => "Buffers",
            Source::Recent => "History",
            Source::Grep => "Live Grep",
        }
    }

    fn score(&self, i: usize) -> Option<usize> {
        if self.source == Source::Grep { Some(i) } else { fuzzy_score(&self.input.text, &self.items[i].text).map(|s| s * 4096 + self.items[i].text.len().min(4095)) }
    }

    pub fn add(&mut self, items: Vec<Item>) {
        let from = self.items.len();
        self.items.extend(items);
        let fresh: Vec<(usize, usize)> = (from..self.items.len()).filter_map(|i| self.score(i).map(|s| (s, i))).collect();
        self.shown.extend(fresh);
        if self.source != Source::Grep && !self.input.text.is_empty() {
            self.shown.sort_unstable();
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.shown.clear();
        self.sel = 0;
        self.scroll = 0;
    }

    fn refilter(&mut self) {
        self.shown = (0..self.items.len()).filter_map(|i| self.score(i).map(|s| (s, i))).collect();
        if !self.input.text.is_empty() {
            self.shown.sort_unstable();
        }
        self.sel = 0;
        self.scroll = 0;
    }

    fn changed(&mut self) {
        if self.source == Source::Grep {
            self.typed = Some(Instant::now());
        } else {
            self.refilter();
        }
    }

    /// A text search waits for a pause in typing; true when it should start.
    pub fn due(&mut self) -> bool {
        if self.typed.is_some_and(|t| t.elapsed() >= Duration::from_millis(160)) {
            self.typed = None;
            return true;
        }
        false
    }

    pub fn waiting(&self) -> bool {
        self.typed.is_some()
    }

    pub fn len(&self) -> usize {
        self.shown.len()
    }

    pub fn selected(&self) -> Option<&Item> {
        self.shown.get(self.sel).map(|s| &self.items[s.1])
    }

    pub fn step(&mut self, d: isize, rows: usize) {
        let last = self.shown.len().saturating_sub(1) as isize;
        self.sel = (self.sel as isize + d).clamp(0, last.max(0)) as usize;
        if self.sel < self.scroll {
            self.scroll = self.sel;
        } else if self.sel >= self.scroll + rows {
            self.scroll = self.sel + 1 - rows;
        }
    }

    pub fn paste(&mut self, s: &str) {
        self.input.insert(s.lines().next().unwrap_or(""));
        self.changed();
    }

    pub fn key(&mut self, k: KeyCombo, rows: usize) -> PickerOutcome {
        let ctrl = k.is_ctrl();
        let page = rows.max(2) as isize - 1;
        match k.code {
            KeyCode::Esc => return PickerOutcome::Close,
            KeyCode::Char('c') if ctrl => return PickerOutcome::Close,
            KeyCode::Enter => {
                return match self.selected() {
                    Some(i) => PickerOutcome::Open(i.clone()),
                    None => PickerOutcome::Stay,
                };
            }
            KeyCode::Down | KeyCode::Tab => self.step(1, rows),
            KeyCode::Up | KeyCode::BackTab => self.step(-1, rows),
            KeyCode::Char('n' | 'j') if ctrl => self.step(1, rows),
            KeyCode::Char('p' | 'k') if ctrl => self.step(-1, rows),
            KeyCode::PageDown => self.step(page, rows),
            KeyCode::PageUp => self.step(-page, rows),
            _ => {
                let before = self.input.text.clone();
                if self.input.key(k) && self.input.text != before {
                    self.changed();
                }
            }
        }
        PickerOutcome::Stay
    }

    /// Lines of the selected file around the match, read once per selection.
    fn preview_lines(&mut self, rows: usize) -> (usize, &[String]) {
        let Some(item) = self.selected().cloned() else { return (0, &[]) };
        let first = item.line.saturating_sub(rows / 2).max(1);
        if !matches!(&self.preview, Some((p, f, _)) if *p == item.path && *f == first) {
            let mut lines = Vec::new();
            let mut raw = Vec::new();
            if let Ok(f) = std::fs::File::open(&item.path) {
                let _ = f.take(if item.line == 0 { 64 * 1024 } else { 4 * 1024 * 1024 }).read_to_end(&mut raw);
            }
            if raw.contains(&0) {
                lines.push("(binary file)".to_string());
            } else {
                lines.extend(String::from_utf8_lossy(&raw).lines().skip(first - 1).take(200).map(|l| l.trim_end_matches('\r').to_string()));
            }
            self.preview = Some((item.path.clone(), first, lines));
        }
        match &self.preview {
            Some((_, f, l)) => (*f, l),
            None => (0, &[]),
        }
    }
}

fn clip(s: &str, x: usize, w: usize, tab: usize) -> String {
    let mut out = String::new();
    let mut at = 0;
    for c in s.chars() {
        let cw = text::char_width(c, at, tab);
        if at >= x && at + cw <= x + w {
            if c == '\t' { out.push_str(&" ".repeat(cw)) } else { out.push(c) }
        }
        at += cw;
        if at >= x + w {
            break;
        }
    }
    out
}

pub fn render(app: &mut App, f: &mut Frame, area: Rect) {
    let theme: Theme = app.theme;
    // The finder takes the whole window.
    let rect = area;
    app.lay.hits.modal_barrier();
    app.lay.hits.add(area, Hit::Backdrop);
    app.lay.hits.add(rect, Hit::Status);
    let Some(crate::app::Overlay::Picker(p)) = &mut app.overlay else { return };

    f.render_widget(Clear, rect);
    let count = if p.loading { format!(" {} … ", p.len()) } else { format!(" {} ", p.len()) };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme.border(true))
        .style(theme.base())
        .title(ratatui::text::Span::styled(format!(" {} ", p.title()), theme.title()))
        .title_bottom(ratatui::text::Line::styled(count, theme.muted()).right_aligned());
    let inner = block.inner(rect);
    f.render_widget(block, rect);
    if inner.width < 10 || inner.height < 3 {
        return;
    }
    let buf = f.buffer_mut();

    // Filter line.
    let prompt = format!(" {}❯ ", p.prompt());
    let pw = text::width(&prompt, 1) as u16;
    let (shown, cx) = p.input.view((inner.width.saturating_sub(pw)) as usize);
    buf.set_string(inner.x, inner.y, &prompt, Style::new().fg(theme.sky).bg(theme.bg).add_modifier(Modifier::BOLD));
    buf.set_string(inner.x + pw, inner.y, &shown, theme.base());
    app.cursor = Some((inner.x + pw + cx as u16, inner.y));
    buf.set_string(inner.x, inner.y + 1, "─".repeat(inner.width as usize), theme.dim());

    let body = Rect { x: inner.x, y: inner.y + 2, width: inner.width, height: inner.height - 2 };
    let rows = body.height as usize;
    app.lay.picker_rows = rows;
    let split = body.width >= 90;
    let list_w = if split { body.width * 9 / 20 } else { body.width };
    p.step(0, rows.max(1));

    if p.len() == 0 {
        let hint = match p.source {
            Source::Grep if p.input.text.chars().count() < 2 => "Type at least two characters to search",
            _ if p.loading || p.waiting() => "Searching…",
            _ => "Nothing matches",
        };
        buf.set_stringn(body.x + 2, body.y, hint, list_w as usize - 2, theme.muted());
    }
    for y in 0..rows {
        let i = p.scroll + y;
        let Some(item) = p.shown.get(i).map(|s| &p.items[s.1]) else { break };
        let sy = body.y + y as u16;
        let sel = i == p.sel;
        let style = if sel { theme.selected() } else { theme.base() };
        buf.set_style(Rect { x: body.x, y: sy, width: list_w, height: 1 }, style);
        buf.set_string(body.x, sy, if sel { "▌" } else { " " }, Style::new().fg(theme.sky).bg(style.bg.unwrap_or(theme.bg)));
        let room = list_w as usize - 2;
        // Long paths keep their tail, which is the part that tells them apart.
        let width = text::width(&item.text, 4);
        let shown = if width > room && p.source != Source::Grep { format!("…{}", clip(&item.text, width - room + 1, room - 1, 4)) } else { clip(&item.text, 0, room, 4) };
        buf.set_string(body.x + 2, sy, &shown, style);
        if p.source != Source::Grep
            && let Some(cut) = shown.rfind('/')
        {
            let dir_w = text::width(&shown[..=cut], 4) as u16;
            buf.set_style(Rect { x: body.x + 2, y: sy, width: dir_w, height: 1 }, Style::new().fg(theme.navy));
        }
        app.lay.hits.add(Rect { x: body.x, y: sy, width: list_w, height: 1 }, Hit::PickerRow(i));
    }

    if split {
        let px = body.x + list_w;
        for y in 0..body.height {
            buf.set_string(px, body.y + y, "│", theme.dim());
        }
        let pw = (body.width - list_w - 1) as usize;
        let target = p.selected().map(|i| i.line).unwrap_or(0);
        let (first, lines) = p.preview_lines(rows);
        let numw = (first + rows).to_string().len();
        for (y, line) in lines.iter().take(rows).enumerate() {
            let n = first + y;
            let sy = body.y + y as u16;
            let hit = n == target;
            let bg = if hit { theme.surface2 } else { theme.bg };
            buf.set_style(Rect { x: px + 1, y: sy, width: pw as u16, height: 1 }, Style::new().bg(bg));
            buf.set_string(px + 1, sy, format!(" {n:>numw$} "), Style::new().fg(if hit { theme.yellow } else { theme.dim }).bg(bg));
            if pw > numw + 3 {
                buf.set_string(px + 3 + numw as u16, sy, clip(line, 0, pw - numw - 3, 4), Style::new().fg(if hit { theme.bright } else { theme.text }).bg(bg));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(t: &str) -> Item {
        Item { text: t.to_string(), path: PathBuf::from(t), line: 0, col: 0 }
    }

    #[test]
    fn file_name_matches_rank_above_folder_matches() {
        let mut p = Picker::new(Source::Files, PathBuf::from("/"), "");
        p.add(vec![item("main/other.rs"), item("src/main.rs"), item("docs/readme.md")]);
        assert_eq!(p.len(), 3);
        for c in "main".chars() {
            p.key(KeyCombo::ch(c), 10);
        }
        assert_eq!(p.len(), 2);
        assert_eq!(p.selected().unwrap().text, "src/main.rs");
        p.add(vec![item("main.c")]);
        assert_eq!(p.selected().unwrap().text, "main.c");
    }

    #[test]
    fn subsequences_match() {
        assert!(fuzzy_score("smr", "src/main.rs").is_some());
        assert!(fuzzy_score("xyz", "src/main.rs").is_none());
        assert_eq!(fuzzy_score("", "anything"), Some(0));
    }

    #[test]
    fn selection_stays_in_range_and_scrolls() {
        let mut p = Picker::new(Source::Recent, PathBuf::from("/"), "");
        p.add((0..30).map(|i| item(&format!("file{i}"))).collect());
        p.step(100, 10);
        assert_eq!((p.sel, p.scroll), (29, 20));
        p.step(-100, 10);
        assert_eq!((p.sel, p.scroll), (0, 0));
        assert!(matches!(p.key(KeyCombo::parse_seq("<Esc>")[0], 10), PickerOutcome::Close));
    }

    #[test]
    fn text_search_waits_for_a_pause() {
        let mut p = Picker::new(Source::Grep, PathBuf::from("/"), "");
        p.key(KeyCombo::ch('a'), 10);
        assert!(p.waiting());
        assert!(!p.due());
        p.typed = Some(Instant::now() - Duration::from_secs(1));
        assert!(p.due());
        assert!(!p.waiting());
    }
}
