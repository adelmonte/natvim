//! Turning key presses, mouse events and pastes into changes.

use std::time::{Duration, Instant};

use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

use super::{App, Cmdline, Drag, Focus, Hit, Home, Overlay, Side};
use crate::action::Action;
use crate::buffer::Pos;
use crate::command;
use crate::core::keys::KeyCombo;
use crate::edit::{Mode, Outcome};
use crate::fold;
use crate::text;
use crate::ui::editor as view;
use crate::ui::picker::PickerOutcome;

const COMPLETION_ROWS: usize = 10;

impl App {
    pub fn on_event(&mut self, ev: Event) {
        self.dirty = true;
        match ev {
            Event::Key(k) if k.kind != KeyEventKind::Release => self.on_key(KeyCombo::from_event(&k)),
            Event::Mouse(m) => self.on_mouse(m),
            Event::Paste(s) => self.on_paste(&s),
            Event::FocusGained => {
                self.check_disk();
                self.refresh_git();
                if let Some(p) = self.buf().and_then(|b| b.path.clone()) {
                    self.request_base(&p);
                }
            }
            _ => {}
        }
    }

    pub fn on_key(&mut self, k: KeyCombo) {
        if self.msg.as_ref().is_some_and(|m| m.2.elapsed() > Duration::from_millis(400)) {
            self.msg = None;
        }
        if self.overlay.is_some() {
            return self.overlay_key(k);
        }
        if let Some(a) = self.keymap.get(&k).cloned() {
            return self.run(a);
        }
        match self.focus {
            _ if self.show_home => self.home_key(k),
            Focus::Editor if self.bufs.is_empty() => self.home_key(k),
            Focus::Editor => self.editor_key(k),
            Focus::Tree => self.tree_key(k),
            Focus::Outline => self.outline_key(k),
        }
    }

    /// Type a vim-style key string. Used by tests.
    #[cfg(test)]
    pub fn feed(&mut self, keys: &str) {
        for k in KeyCombo::parse_seq(keys) {
            self.on_key(k);
        }
    }

    fn editor_key(&mut self, k: KeyCombo) {
        let Some(b) = self.bufs.get_mut(self.cur) else { return };
        match self.ed.key(b, k) {
            Outcome::Cmdline(s) => self.open_cmdline(':', s.trim_start_matches(':')),
            Outcome::Search(forward) => self.open_cmdline(if forward { '/' } else { '?' }, ""),
            Outcome::Leader => self.overlay = Some(Overlay::Hints(Vec::new())),
            Outcome::Ex(s) => self.exec(&s),
            Outcome::None | Outcome::Unhandled => {}
        }
    }

    pub fn dashboard_buttons(&self) -> Vec<(char, &'static str, Action)> {
        vec![
            ('n', "\u{f0214}  New File", Action::NewFile),
            ('r', "\u{f02da}  Recent Files", Action::FindRecent),
            ('f', "\u{f021e}  Find File", Action::FindFile),
            ('g', "\u{f0c7c}  Find Text", Action::FindText),
            ('q', "\u{f0a48}  Quit", Action::Quit),
        ]
    }

    fn home_key(&mut self, k: KeyCombo) {
        if k.code == KeyCode::Esc {
            self.show_home = false;
            return;
        }
        let Some(c) = k.text() else { return };
        if c == ':' {
            self.open_cmdline(':', "");
        } else if c == self.ed.leader {
            self.overlay = Some(Overlay::Hints(Vec::new()));
        } else if let Some((_, _, a)) = self.dashboard_buttons().into_iter().find(|b| b.0 == c) {
            self.run(a);
        }
    }

    /// Open row `i` of the sidebar's Buffers or Git list.
    fn side_open(&mut self, i: usize) {
        let Some((path, _, _)) = self.side_items().into_iter().nth(i) else { return };
        if self.side == Side::Buffers {
            self.switch_to(i);
        } else if path.is_file() {
            self.open_path(&path);
        }
    }

    fn side_switch(&mut self, d: isize) {
        let all = [Side::Files, Side::Buffers, Side::Git];
        let at = all.iter().position(|s| *s == self.side).unwrap_or(0) as isize;
        self.side = all[(at + d).rem_euclid(3) as usize];
        self.side_sel = 0;
    }

    fn tree_key(&mut self, k: KeyCombo) {
        match k.text() {
            Some('>') => return self.side_switch(1),
            Some('<') => return self.side_switch(-1),
            _ => {}
        }
        if self.side != Side::Files {
            let last = self.side_items().len().saturating_sub(1);
            match (k.code, k.text()) {
                (KeyCode::Down, _) | (_, Some('j')) => self.side_sel = (self.side_sel + 1).min(last),
                (KeyCode::Up, _) | (_, Some('k')) => self.side_sel = self.side_sel.saturating_sub(1),
                (KeyCode::Enter, _) | (_, Some('l' | 'o' | ' ')) => self.side_open(self.side_sel),
                (KeyCode::Esc, _) if !self.bufs.is_empty() => self.focus = Focus::Editor,
                (_, Some('q')) => self.run(Action::ToggleSidebar),
                (_, Some(':')) => self.open_cmdline(':', ""),
                (_, Some(c)) if c == self.ed.leader => self.overlay = Some(Overlay::Hints(Vec::new())),
                _ => {}
            }
            return;
        }
        let page = (self.lay.tree.height as isize - 1).max(1);
        match k.code {
            KeyCode::Down => return self.tree.step(1),
            KeyCode::Up => return self.tree.step(-1),
            KeyCode::PageDown => return self.tree.step(page),
            KeyCode::PageUp => return self.tree.step(-page),
            KeyCode::Home => return self.tree.step(isize::MIN / 2),
            KeyCode::End => return self.tree.step(isize::MAX / 2),
            KeyCode::Enter => return self.run(Action::TreeOpen),
            KeyCode::Right => {
                if self.tree.selected().is_some_and(|r| !r.is_dir || !r.open) {
                    self.run(Action::TreeOpen);
                }
                return;
            }
            KeyCode::Left => return self.tree.collapse(),
            KeyCode::Backspace => return self.run(Action::TreeUp),
            KeyCode::Esc => {
                if !self.bufs.is_empty() {
                    self.focus = Focus::Editor;
                }
                return;
            }
            KeyCode::Char('d') if k.is_ctrl() => return self.tree.step(page / 2),
            KeyCode::Char('u') if k.is_ctrl() => return self.tree.step(-page / 2),
            _ => {}
        }
        let Some(c) = k.text() else { return };
        if c == self.ed.leader {
            self.overlay = Some(Overlay::Hints(Vec::new()));
            return;
        }
        match c {
            'j' => self.tree.step(1),
            'k' => self.tree.step(-1),
            'g' => self.tree.step(isize::MIN / 2),
            'G' => self.tree.step(isize::MAX / 2),
            'l' | 'o' => {
                if self.tree.selected().is_some_and(|r| !r.is_dir || !r.open || c == 'o') {
                    self.run(Action::TreeOpen);
                }
            }
            ' ' => self.run(Action::TreeOpen),
            'h' => self.tree.collapse(),
            'z' => self.tree.collapse_all(),
            'a' => self.run(Action::TreeNewFile),
            'A' => self.run(Action::TreeNewDir),
            'r' => self.run(Action::TreeRename),
            'd' => self.run(Action::TreeDelete),
            'x' => self.run(Action::TreeCut),
            'y' => self.run(Action::TreeCopy),
            'p' => self.run(Action::TreePaste),
            '.' => self.run(Action::ToggleHidden),
            'R' => self.run(Action::TreeRefresh),
            'C' => self.run(Action::TreeRoot),
            '-' => self.run(Action::TreeUp),
            'q' => self.run(Action::ToggleSidebar),
            '/' => self.run(Action::FindFile),
            ':' => self.open_cmdline(':', ""),
            '?' => self.run(Action::Help),
            _ => {}
        }
    }

    fn outline_jump(&mut self) {
        let Some(line) = self.outline.get(self.outline_sel).map(|s| s.line).filter(|l| *l != crate::outline::NO_LINE) else { return };
        if let Some(b) = self.buf_mut() {
            b.closed_folds.clear();
            b.cursor = b.clamp(Pos::new(line, b.first_nonblank(line)), true);
            b.top = line.saturating_sub(3);
            b.top_sub = 0;
        }
    }

    fn outline_key(&mut self, k: KeyCombo) {
        let last = self.outline.len().saturating_sub(1);
        match (k.code, k.text()) {
            (KeyCode::Down, _) | (_, Some('j')) => self.outline_sel = (self.outline_sel + 1).min(last),
            (KeyCode::Up, _) | (_, Some('k')) => self.outline_sel = self.outline_sel.saturating_sub(1),
            (KeyCode::Home, _) | (_, Some('g')) => self.outline_sel = 0,
            (KeyCode::End, _) | (_, Some('G')) => self.outline_sel = last,
            (KeyCode::Enter, _) | (_, Some('l' | 'o')) => {
                self.outline_jump();
                self.focus = Focus::Editor;
            }
            (KeyCode::Esc, _) | (_, Some('q')) => self.focus = Focus::Editor,
            (_, Some(':')) => self.open_cmdline(':', ""),
            _ => {}
        }
    }

    // ------------------------------------------------------------ overlays

    fn search_preview(&mut self, c: &Cmdline) {
        let Some(b) = self.bufs.get_mut(self.cur) else { return };
        let forward = c.kind == '/';
        b.cursor = c.origin;
        (b.top, b.top_sub) = c.origin_top;
        if c.input.text.is_empty() {
            self.ed.search.shown = false;
            return;
        }
        self.ed.search.set(&c.input.text, forward);
        if let Some(p) = self.ed.search.find(b, c.origin, forward) {
            b.cursor = p;
        }
    }

    /// Move to the next match of the current search. In CUA mode the match
    /// is selected, so it can be seen and typed over.
    pub fn search_step(&mut self, forward: bool) {
        let Some(b) = self.bufs.get_mut(self.cur) else { return };
        if self.ed.search.regex.is_none() {
            return self.info("Nothing searched for yet");
        }
        self.ed.search.shown = true;
        let dir = forward == self.ed.search.forward;
        let from = match (self.ed.mode, b.anchor) {
            (Mode::Cua, Some(a)) if dir => a.min(b.cursor),
            _ => b.cursor,
        };
        match self.ed.search.find(b, from, dir) {
            Some(p) => {
                b.closed_folds.clear();
                b.cursor = p;
                if self.ed.mode == Mode::Cua {
                    let end = self.ed.search.in_line(&b.line(p.line)).into_iter().find(|m| m.0 == p.col).map(|m| m.1).unwrap_or(p.col);
                    b.anchor = Some(p);
                    b.cursor = Pos::new(p.line, end);
                }
            }
            None => {
                let text = self.ed.search.text.clone();
                self.error(format!("Not found: {text}"));
            }
        }
    }

    fn cmdline_accept(&mut self, mut c: Cmdline) {
        if c.kind != ':' {
            let text = if c.input.text.is_empty() { self.search_history.last().cloned().unwrap_or_default() } else { c.input.text.clone() };
            if text.is_empty() {
                return;
            }
            if self.search_history.last() != Some(&text) {
                self.search_history.push(text.clone());
            }
            if let Some(b) = self.bufs.get_mut(self.cur) {
                b.cursor = c.origin;
            }
            self.ed.search.set(&text, c.kind == '/');
            // search_step honours the search direction itself.
            self.search_step(true);
            return;
        }
        let fill = |app: &mut App, mut c: Cmdline, text: &str| {
            c.input.set(text);
            c.items = command::complete(text, &app.tree.root);
            c.sel = None;
            c.scroll = 0;
            app.overlay = Some(Overlay::Cmdline(c));
        };
        if let Some(comp) = c.sel.and_then(|i| c.items.get(i).cloned()) {
            return if comp.complete { self.exec(&comp.insert) } else { fill(self, c, &comp.insert) };
        }
        let text = c.input.text.clone();
        let p = command::parse(&text);
        let known = command::resolve(&p.name).or_else(|| p.name.strip_suffix('!').and_then(command::resolve));
        match known {
            _ if p.name.is_empty() => self.exec(&text),
            Some(cmd) if p.args.is_empty() && cmd.args.starts_with('<') => fill(self, c, &format!("{} ", text.trim_end())),
            Some(_) => self.exec(&text),
            None => match c.items.first().cloned() {
                Some(comp) if comp.complete => self.exec(&comp.insert),
                Some(comp) => fill(self, c, &comp.insert),
                None => {
                    c.input.set(&text);
                    self.error(format!("Not a command: {text}"));
                }
            },
        }
    }

    fn cmdline_key(&mut self, mut c: Cmdline, k: KeyCombo) {
        let ctrl = k.is_ctrl();
        let n = c.items.len();
        let step = |c: &mut Cmdline, d: isize| {
            if n == 0 {
                return;
            }
            let next = match c.sel {
                None => {
                    if d > 0 { 0 } else { n - 1 }
                }
                Some(i) => (i as isize + d).rem_euclid(n as isize) as usize,
            };
            c.sel = Some(next);
            if next < c.scroll {
                c.scroll = next;
            } else if next >= c.scroll + COMPLETION_ROWS {
                c.scroll = next + 1 - COMPLETION_ROWS;
            }
        };
        let history = if c.kind == ':' { &self.cmd_history } else { &self.search_history };
        match k.code {
            KeyCode::Esc => {
                if c.kind != ':'
                    && let Some(b) = self.bufs.get_mut(self.cur)
                {
                    b.cursor = c.origin;
                    (b.top, b.top_sub) = c.origin_top;
                    self.ed.search.shown = false;
                }
                return;
            }
            KeyCode::Enter => return self.cmdline_accept(c),
            KeyCode::Tab | KeyCode::Down => step(&mut c, 1),
            KeyCode::Char('n') if ctrl => step(&mut c, 1),
            KeyCode::BackTab => step(&mut c, -1),
            KeyCode::Char('p') if ctrl => step(&mut c, -1),
            KeyCode::Up if c.sel.is_some() && c.hist.is_none() => step(&mut c, -1),
            KeyCode::Up => {
                let i = c.hist.map(|i| i.saturating_sub(1)).unwrap_or(history.len().saturating_sub(1));
                if let Some(h) = history.get(i) {
                    c.hist = Some(i);
                    c.input.set(h);
                    c.items = if c.kind == ':' { command::complete(h, &self.tree.root) } else { Vec::new() };
                    c.sel = None;
                }
            }
            KeyCode::Backspace if c.input.text.is_empty() => return,
            _ => {
                let before = c.input.text.clone();
                if c.input.key(k) && c.input.text != before {
                    c.hist = None;
                    c.sel = None;
                    c.scroll = 0;
                    if c.kind == ':' {
                        c.items = command::complete(&c.input.text, &self.tree.root);
                    } else {
                        self.search_preview(&c);
                    }
                }
            }
        }
        self.overlay = Some(Overlay::Cmdline(c));
    }

    fn overlay_key(&mut self, k: KeyCombo) {
        let Some(ov) = self.overlay.take() else { return };
        match ov {
            Overlay::Cmdline(c) => self.cmdline_key(c, k),
            Overlay::Picker(mut p) => match p.key(k, self.lay.picker_rows.max(1)) {
                PickerOutcome::Close => {
                    self.generation.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }
                PickerOutcome::Open(item) => {
                    self.generation.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    self.accept_pick(p.source, item);
                }
                PickerOutcome::Stay => self.overlay = Some(Overlay::Picker(p)),
            },
            Overlay::Menu(mut m) => {
                let n = m.items.len();
                let step = |m: &mut super::Menu, d: isize| {
                    for _ in 0..n {
                        m.sel = (m.sel as isize + d).rem_euclid(n as isize) as usize;
                        if m.items[m.sel].action.is_some() {
                            break;
                        }
                    }
                };
                match (k.code, k.text()) {
                    (KeyCode::Down | KeyCode::Tab, _) | (_, Some('j')) => step(&mut m, 1),
                    (KeyCode::Up | KeyCode::BackTab, _) | (_, Some('k')) => step(&mut m, -1),
                    (KeyCode::Enter, _) | (_, Some(' ')) => {
                        if let Some(a) = m.items.get(m.sel).and_then(|i| i.action.clone()) {
                            self.run(a);
                        }
                        return;
                    }
                    _ => return,
                }
                self.overlay = Some(Overlay::Menu(m));
            }
            Overlay::Confirm(mut c) => {
                let n = c.buttons.len();
                match (k.code, k.text()) {
                    (KeyCode::Esc, _) => return,
                    (KeyCode::Enter, _) => return self.confirm_done(c.what, c.sel),
                    (KeyCode::Right | KeyCode::Tab, _) => c.sel = (c.sel + 1) % n,
                    (KeyCode::Left | KeyCode::BackTab, _) => c.sel = (c.sel + n - 1) % n,
                    (_, Some(ch)) => {
                        if let Some(i) = c.buttons.iter().position(|b| b.1 == ch.to_ascii_lowercase()) {
                            return self.confirm_done(c.what, i);
                        }
                    }
                    _ => {}
                }
                self.overlay = Some(Overlay::Confirm(c));
            }
            Overlay::Prompt(mut p) => match k.code {
                KeyCode::Esc => {}
                KeyCode::Enter => self.prompt_done(p.kind, &p.input.text.clone()),
                _ => {
                    p.input.key(k);
                    self.overlay = Some(Overlay::Prompt(p));
                }
            },
            Overlay::Hints(mut path) => {
                let Some(c) = k.text() else { return };
                let items = self.leader_items(&path);
                match items.into_iter().find(|i| i.key == c) {
                    Some(i) => match i.action {
                        Some(a) => self.run(a),
                        None => {
                            path.push(c);
                            self.overlay = Some(Overlay::Hints(path));
                        }
                    },
                    None => {}
                }
            }
            Overlay::Help(scroll) => {
                let next = match (k.code, k.text()) {
                    (KeyCode::Down, _) | (_, Some('j')) => scroll + 1,
                    (KeyCode::Up, _) | (_, Some('k')) => scroll.saturating_sub(1),
                    (KeyCode::PageDown, _) | (_, Some(' ')) => scroll + 15,
                    (KeyCode::PageUp, _) => scroll.saturating_sub(15),
                    (KeyCode::Home, _) | (_, Some('g')) => 0,
                    _ => return,
                };
                self.overlay = Some(Overlay::Help(next));
            }
        }
    }

    // --------------------------------------------------------------- mouse

    /// Buffer position under a screen cell of the text area.
    fn pos_at(&self, x: u16, y: u16) -> Option<Pos> {
        let b = self.buf()?;
        let t = self.lay.text;
        let rows = &self.lay.rows;
        if rows.is_empty() {
            return None;
        }
        let r = (y.saturating_sub(t.y) as usize).min(rows.len() - 1);
        let row = rows[r];
        let line = b.line(row.line);
        let cell = (x.saturating_sub(t.x) as usize + if self.wrap() { 0 } else { b.left }).saturating_sub(row.indent);
        let col = text::col_at_x(&line, text::x_of(&line, row.start, b.tab_width) + cell, b.tab_width).clamp(row.start, row.end.max(row.start));
        Some(Pos::new(row.line, col))
    }

    fn scroll(&mut self, rows: isize) {
        let (wrap, so) = (self.wrap(), self.cfg.editor.scrolloff);
        let t = self.lay.text;
        if let Some(b) = self.bufs.get_mut(self.cur) {
            fold::refresh(b);
            view::scroll_by(b, rows, t.width as usize, t.height as usize, so, wrap);
        }
    }

    fn overlay_mouse(&mut self, kind: MouseEventKind, hit: Option<Hit>) {
        let down = matches!(kind, MouseEventKind::Down(MouseButton::Left));
        let double = self.click.3 >= 2;
        let Some(ov) = self.overlay.take() else { return };
        match (ov, hit) {
            (Overlay::Menu(m), Some(Hit::MenuItem(i))) if down => {
                if let Some(a) = m.items.get(i).and_then(|it| it.action.clone()) {
                    self.run(a);
                } else {
                    self.overlay = Some(Overlay::Menu(m));
                }
            }
            (Overlay::Picker(mut p), h) => {
                match (kind, h) {
                    (MouseEventKind::ScrollDown, _) => p.step(3, self.lay.picker_rows.max(1)),
                    (MouseEventKind::ScrollUp, _) => p.step(-3, self.lay.picker_rows.max(1)),
                    (_, Some(Hit::PickerRow(i))) if down => {
                        p.sel = i;
                        if double && let Some(item) = p.selected().cloned() {
                            self.generation.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                            return self.accept_pick(p.source, item);
                        }
                    }
                    (_, Some(Hit::Backdrop)) if down => {
                        self.generation.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        return;
                    }
                    _ => {}
                }
                self.overlay = Some(Overlay::Picker(p));
            }
            (Overlay::Cmdline(mut c), Some(Hit::Completion(i))) if down => {
                c.sel = Some(i);
                self.cmdline_accept(c);
            }
            (Overlay::Confirm(c), Some(Hit::Button(i))) if down => self.confirm_done(c.what, i),
            (Overlay::Help(s), _) if matches!(kind, MouseEventKind::ScrollDown | MouseEventKind::ScrollUp) => {
                self.overlay = Some(Overlay::Help(if kind == MouseEventKind::ScrollDown { s + 3 } else { s.saturating_sub(3) }));
            }
            // A click outside closes menus and the like; dialogs that need an answer stay.
            (ov @ (Overlay::Confirm(_) | Overlay::Prompt(_)), _) => self.overlay = Some(ov),
            (_, Some(Hit::Backdrop)) if down => {}
            (ov, _) => self.overlay = Some(ov),
        }
    }

    pub fn on_mouse(&mut self, m: MouseEvent) {
        if !matches!(m.kind, MouseEventKind::Moved) && self.overlay.is_none() && self.show_home && !matches!(self.lay.hits.hit(m.column, m.row), Some((_, Hit::DashButton(_)))) && matches!(m.kind, MouseEventKind::Down(_)) {
            self.show_home = false;
        }
        let (x, y) = (m.column, m.row);
        let hit = self.lay.hits.hit(x, y).map(|h| h.1);
        if let MouseEventKind::Down(_) = m.kind {
            let again = self.click.0.elapsed() < Duration::from_millis(400) && self.click.1 == x && self.click.2 == y;
            self.click = (Instant::now(), x, y, if again { self.click.3 % 3 + 1 } else { 1 });
        }
        if self.overlay.is_some() {
            return self.overlay_mouse(m.kind, hit);
        }
        let count = self.click.3;
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) => match hit {
                Some(Hit::Tab(i)) => self.switch_to(i),
                Some(Hit::TabClose(i)) => self.request_close(i),
                Some(Hit::TreeRow(i)) => {
                    self.focus = Focus::Tree;
                    self.tree.sel = i;
                    let is_dir = self.tree.selected().is_some_and(|r| r.is_dir);
                    if is_dir || count >= 2 {
                        self.run(Action::TreeOpen);
                    }
                }
                Some(Hit::SideTab(i)) => {
                    self.side = [Side::Files, Side::Buffers, Side::Git][i.min(2)];
                    self.side_sel = 0;
                    self.focus = Focus::Tree;
                }
                Some(Hit::ListRow(i)) => {
                    self.focus = Focus::Tree;
                    self.side_sel = i;
                    if count >= 2 {
                        self.side_open(i);
                    }
                }
                Some(Hit::OutlineRow(i)) => {
                    self.outline_sel = i;
                    self.outline_jump();
                    self.focus = Focus::Editor;
                }
                Some(Hit::SideBorder) => self.drag = Drag::SideBorder,
                Some(Hit::SideSplit) => self.drag = Drag::SideSplit,
                Some(Hit::Scrollbar) => {
                    self.drag = Drag::Scrollbar;
                    self.scrollbar_to(y);
                }
                Some(Hit::Text) => {
                    self.focus = Focus::Editor;
                    let Some(p) = self.pos_at(x, y) else { return };
                    let extend = m.modifiers.contains(KeyModifiers::SHIFT);
                    let Some(b) = self.bufs.get_mut(self.cur) else { return };
                    match count {
                        2 => self.ed.select_word(b, p),
                        3 => self.ed.select_line(b, p.line),
                        _ => self.ed.click(b, p, extend),
                    }
                    self.drag = if count == 1 { Drag::Text } else { Drag::None };
                }
                Some(Hit::Gutter) => {
                    self.focus = Focus::Editor;
                    let Some(p) = self.pos_at(x, y) else { return };
                    let Some(b) = self.bufs.get_mut(self.cur) else { return };
                    if b.folds.iter().any(|f| f.0 == p.line) {
                        fold::toggle(b, p.line);
                    } else {
                        self.ed.click(b, Pos::new(p.line, 0), false);
                    }
                }
                Some(Hit::DashButton(i)) => {
                    if let Some((_, _, a)) = self.dashboard_buttons().into_iter().nth(i) {
                        self.run(a);
                    }
                }
                _ => {}
            },
            MouseEventKind::Down(MouseButton::Middle) => {
                if let Some(Hit::Tab(i) | Hit::TabClose(i)) = hit {
                    self.request_close(i);
                }
            }
            MouseEventKind::Down(MouseButton::Right) => match hit {
                Some(Hit::Text | Hit::Gutter) => {
                    self.focus = Focus::Editor;
                    // Keep an existing selection; otherwise act where the pointer is.
                    if let (Some(p), Some(b)) = (self.pos_at(x, y), self.bufs.get_mut(self.cur))
                        && self.ed.selection(b).is_none()
                    {
                        self.ed.click(b, p, false);
                    }
                    self.editor_menu(x, y);
                }
                Some(Hit::TreeRow(i)) => {
                    self.focus = Focus::Tree;
                    self.tree.sel = i;
                    self.tree_menu(x, y);
                }
                Some(Hit::Tab(i)) => {
                    self.switch_to(i);
                    self.editor_menu(x, y);
                }
                _ => {}
            },
            MouseEventKind::Drag(MouseButton::Left) => match self.drag {
                Drag::Text => {
                    let t = self.lay.text;
                    if y < t.y {
                        self.scroll(-1);
                    } else if y >= t.bottom() {
                        self.scroll(1);
                    }
                    if let (Some(p), Some(b)) = (self.pos_at(x, y.clamp(t.y, t.bottom().saturating_sub(1))), self.bufs.get_mut(self.cur)) {
                        self.ed.drag(b, p);
                    }
                }
                Drag::SideBorder => self.state.sidebar_width = x.saturating_sub(self.lay.side.x).clamp(16, (self.lay.size.width / 2).max(16)),
                Drag::SideSplit => {
                    let s = self.lay.side;
                    if s.height > 4 {
                        self.state.sidebar_ratio = (y.saturating_sub(s.y) as f32 / s.height as f32).clamp(0.2, 0.9);
                    }
                }
                Drag::Scrollbar => self.scrollbar_to(y),
                Drag::None => {}
            },
            MouseEventKind::Up(_) => self.drag = Drag::None,
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                let d: isize = if m.kind == MouseEventKind::ScrollDown { 3 } else { -3 };
                match hit {
                    Some(Hit::TreeRow(_)) => self.tree.scroll_by(d, self.lay.tree.height as usize),
                    Some(Hit::OutlineRow(_)) => {
                        let max = self.outline.len().saturating_sub(self.lay.outline.height as usize);
                        self.outline_scroll = (self.outline_scroll as isize + d).clamp(0, max as isize) as usize;
                    }
                    Some(Hit::Text | Hit::Gutter | Hit::Scrollbar) => self.scroll(d),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn scrollbar_to(&mut self, y: u16) {
        let t = self.lay.text;
        let Some(b) = self.bufs.get_mut(self.cur) else { return };
        if t.height == 0 {
            return;
        }
        let frac = y.saturating_sub(t.y) as f32 / t.height as f32;
        let line = ((b.line_count() as f32 * frac) as usize).min(b.last_line());
        b.top = b.snap(line);
        b.top_sub = 0;
        b.cursor = b.clamp(Pos::new((b.top + t.height as usize / 2).min(b.last_line()), b.cursor.col), !self.ed.inserting());
        b.cursor.line = b.snap(b.cursor.line);
    }

    pub fn on_paste(&mut self, s: &str) {
        match &mut self.overlay {
            Some(Overlay::Cmdline(c)) => {
                c.input.insert(s);
                if c.kind == ':' {
                    c.items = command::complete(&c.input.text, &self.tree.root);
                }
            }
            Some(Overlay::Prompt(p)) => p.input.insert(s),
            Some(Overlay::Picker(p)) => p.paste(s),
            Some(_) => {}
            None => {
                if self.focus == Focus::Editor
                    && let Some(b) = self.bufs.get_mut(self.cur)
                {
                    self.ed.insert_text(b, s);
                }
            }
        }
    }

    /// Whether the dashboard fills the window.
    pub fn on_dashboard(&self) -> bool {
        self.show_home || (self.bufs.is_empty() && self.home == Home::Dashboard)
    }
}
