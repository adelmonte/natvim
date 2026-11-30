use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{backend::TestBackend, Terminal};

use super::*;
use crate::edit::Mode;

static N: AtomicUsize = AtomicUsize::new(0);

/// A scratch folder holding `files`, removed when dropped.
struct Dir(PathBuf);

impl Dir {
    fn new(files: &[(&str, &str)]) -> Self {
        let d = std::env::temp_dir().join(format!("natvim-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&d).unwrap();
        for (name, text) in files {
            std::fs::write(d.join(name), text).unwrap();
        }
        Dir(d)
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.0.join(name)).unwrap()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn app(dir: &Dir, files: &[&str], cua: bool) -> App {
    let opts = Opts { files: files.iter().map(|f| dir.0.join(f)).collect(), dir: Some(dir.0.clone()), cua, ..Opts::default() };
    App::new(Config::builtin(), PathBuf::from("/nonexistent/config.toml"), Vec::new(), State::ephemeral(), opts)
}

fn screen(app: &mut App, w: u16, h: u16) -> String {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| crate::ui::view::draw(app, f)).unwrap();
    let buf = t.backend().buffer();
    (0..h).map(|y| (0..w).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>().trim_end().to_string()).collect::<Vec<_>>().join("\n")
}

fn text(app: &App) -> String {
    app.buf().unwrap().contents()
}

fn click(app: &mut App, x: u16, y: u16) {
    for kind in [MouseEventKind::Down(MouseButton::Left), MouseEventKind::Up(MouseButton::Left)] {
        app.on_mouse(MouseEvent { kind, column: x, row: y, modifiers: KeyModifiers::NONE });
    }
}

#[test]
fn edit_and_save_with_vi_keys() {
    let d = Dir::new(&[("a.txt", "hello world\n")]);
    let mut a = app(&d, &["a.txt"], false);
    a.feed("wciwthere<Esc>");
    assert_eq!(text(&a), "hello there\n");
    assert!(a.buf().unwrap().modified());
    a.feed(":w<Enter>");
    assert_eq!(d.read("a.txt"), "hello there\n");
    assert!(!a.buf().unwrap().modified());
    a.feed("u");
    assert_eq!(text(&a), "hello world\n");
    a.feed(",w");
    assert_eq!(d.read("a.txt"), "hello world\n");
}

#[test]
fn saveas_keeps_editing_the_copy() {
    let d = Dir::new(&[("a.txt", "one\n")]);
    let mut a = app(&d, &["a.txt"], false);
    a.feed(":saveas b.txt<Enter>");
    assert_eq!(d.read("b.txt"), "one\n");
    assert_eq!(a.buf().unwrap().path.as_deref(), Some(d.0.join("b.txt").as_path()));
    a.feed("Atwo<Esc>:w<Enter>");
    assert_eq!(d.read("b.txt"), "onetwo\n");
    assert_eq!(d.read("a.txt"), "one\n");
}

#[test]
fn cua_mode_types_selects_and_runs_commands() {
    let d = Dir::new(&[("a.txt", "one\ntwo\nthree\n")]);
    let mut a = app(&d, &["a.txt"], true);
    assert_eq!(a.ed.mode, Mode::Cua);
    a.feed("x<S-Right><S-Right>Y");
    assert_eq!(text(&a), "xYe\ntwo\nthree\n");
    a.feed("<C-z>");
    assert_eq!(text(&a), "xone\ntwo\nthree\n");
    a.feed("<A-c>:2d<Enter>");
    assert_eq!(text(&a), "xone\nthree\n");
    a.feed("<A-c>");
    assert_eq!(a.ed.mode, Mode::Cua);
    a.feed("<C-s>");
    assert_eq!(d.read("a.txt"), "xone\nthree\n");
}

#[test]
fn substitute_and_line_jump() {
    let d = Dir::new(&[("a.txt", "a b a\nb a b\nlast\n")]);
    let mut a = app(&d, &["a.txt"], false);
    a.feed(":%s/a/X/g<Enter>");
    assert_eq!(text(&a), "X b X\nb X b\nlXst\n");
    a.feed(":2<Enter>");
    assert_eq!(a.buf().unwrap().cursor.line, 1);
    a.feed("/lXst<Enter>");
    assert_eq!(a.buf().unwrap().cursor.line, 2);
}

#[test]
fn closing_a_modified_file_asks_first() {
    let d = Dir::new(&[("a.txt", "one\n"), ("b.txt", "two\n")]);
    let mut a = app(&d, &["a.txt", "b.txt"], false);
    assert_eq!(a.bufs.len(), 2);
    a.feed("xx<C-w>");
    assert!(matches!(a.overlay, Some(Overlay::Confirm(_))));
    a.feed("<Esc>");
    assert_eq!(a.bufs.len(), 2);
    a.feed("<C-w>d");
    assert_eq!(a.bufs.len(), 1);
    assert_eq!(d.read("a.txt"), "one\n");
    assert_eq!(a.buf().unwrap().name(), "b.txt");
    a.feed("<C-w>");
    assert!(a.bufs.is_empty());
    assert_eq!(a.focus, Focus::Tree);
    assert!(!a.quit);
    a.feed(":q<Enter>");
    assert!(a.quit);
}

#[test]
fn new_flag_starts_in_an_empty_file() {
    let mut a = App::new(Config::builtin(), PathBuf::from("/nonexistent"), Vec::new(), State::ephemeral(), Opts { new: true, cua: true, ..Opts::default() });
    assert_eq!(a.bufs.len(), 1);
    assert!(!a.on_dashboard());
    assert_eq!(a.buf().unwrap().name(), "[New I]");
    a.feed("hi");
    assert_eq!(text(&a).trim_end(), "hi");
}

#[test]
fn home_screen_over_open_files() {
    let d = Dir::new(&[("a.txt", "one\n")]);
    let mut a = app(&d, &["a.txt"], false);
    a.feed(":home<Enter>");
    assert!(screen(&mut a, 80, 30).contains("New File"));
    a.feed("<Esc>x");
    assert_eq!(text(&a), "ne\n");
    a.feed(":home<Enter>n");
    assert_eq!(a.bufs.len(), 2);
    assert!(!a.on_dashboard());
}

#[test]
fn command_completion_matches_descriptions() {
    let d = Dir::new(&[("a.txt", "one\n")]);
    let mut a = app(&d, &["a.txt"], false);
    a.feed(":root");
    let Some(Overlay::Cmdline(c)) = &a.overlay else { panic!("no command line") };
    assert!(c.items.iter().any(|i| i.label.starts_with('W')), "{:?}", c.items.iter().map(|i| &i.label).collect::<Vec<_>>());
    let s = screen(&mut a, 100, 20);
    assert!(s.contains("Save as root"), "{s}");
    a.feed("<Esc>");
    assert!(a.overlay.is_none());
}

#[test]
fn layout_shows_tabs_tree_outline_and_status() {
    let d = Dir::new(&[("main.rs", "fn alpha() {\n    let x = 1;\n}\n\nfn beta() {}\n"), ("notes.md", "# Title\n")]);
    let mut a = app(&d, &["main.rs"], false);
    let s = screen(&mut a, 100, 24);
    let lines: Vec<&str> = s.lines().collect();
    assert!(lines[0].contains("main.rs"), "{s}");
    assert!(s.contains("notes.md"), "{s}");
    assert!(lines[0].contains("Files") && lines[0].contains("Buffers") && lines[0].contains("Git") && lines[1].contains("━"), "{s}");
    assert!(s.contains("functions") && s.contains("[1] alpha") && s.contains("[5] beta"), "{s}");
    assert!(lines[23].contains("NORMAL") && lines[23].contains("rust") && lines[23].contains("Ln 1, Col 1"), "{s}");
    a.feed("<C-b>");
    let s = screen(&mut a, 100, 24);
    assert!(!s.contains("Buffers") && !s.contains("functions"), "{s}");
    // Too narrow for a sidebar: the text gets the whole window.
    a.feed("<C-b>");
    let s = screen(&mut a, 50, 12);
    assert!(!s.contains("functions") && s.contains("alpha()"), "{s}");
}

#[test]
fn dashboard_then_new_file() {
    let d = Dir::new(&[]);
    let mut a = App::new(Config::builtin(), PathBuf::from("/nonexistent"), Vec::new(), State::ephemeral(), Opts::default());
    let s = screen(&mut a, 80, 24);
    assert!(s.contains("█") && !s.contains("Quick Help"), "{s}");
    let s = screen(&mut a, 80, 12);
    assert!(s.contains("natvim") && s.contains("New File"), "{s}");
    let s = screen(&mut a, 80, 44);
    assert!(s.contains("█") && s.contains("New File") && s.contains("Quick Help"), "{s}");
    a.feed("n");
    assert_eq!(a.bufs.len(), 1);
    a.feed("ihello<Esc>");
    assert_eq!(text(&a).trim_end(), "hello");
    a.feed(&format!(":w {}<Enter>", d.0.join("new.txt").display()));
    assert_eq!(d.read("new.txt").trim_end(), "hello");
}

#[test]
fn mouse_moves_the_cursor_and_switches_tabs() {
    let d = Dir::new(&[("a.txt", "alpha beta\ngamma delta\n"), ("b.txt", "two\n")]);
    let mut a = app(&d, &["a.txt", "b.txt"], false);
    a.feed("<C-b>");
    screen(&mut a, 80, 20);
    let t = a.lay.text;
    click(&mut a, t.x + 6, t.y + 1);
    assert_eq!(a.buf().unwrap().cursor, Pos::new(1, 6));
    screen(&mut a, 80, 20);
    let tab = (0..80).find(|x| matches!(a.lay.hits.hit(*x, 0), Some((_, Hit::Tab(1))))).expect("second tab");
    click(&mut a, tab, 0);
    assert_eq!(a.buf().unwrap().name(), "b.txt");
}

#[test]
fn buffer_picker_and_tree_open() {
    let d = Dir::new(&[("a.txt", "one\n"), ("b.txt", "two\n"), ("c.txt", "three\n")]);
    let mut a = app(&d, &["a.txt", "b.txt"], false);
    assert_eq!(a.buf().unwrap().name(), "a.txt");
    a.feed(":buffers<Enter>");
    assert!(matches!(a.overlay, Some(Overlay::Picker(_))));
    let s = screen(&mut a, 100, 24);
    assert!(s.contains("Open buffers") && s.contains("b.txt"), "{s}");
    a.feed("b.t<Enter>");
    assert_eq!(a.buf().unwrap().name(), "b.txt");
    // Ctrl+E walks tree -> outline -> text; Enter in the tree opens the file.
    a.feed("<C-e>");
    assert_eq!(a.focus, Focus::Tree);
    let row = a.tree.rows.iter().position(|r| r.name == "c.txt").unwrap();
    a.tree.sel = row;
    a.feed("<Enter>");
    assert_eq!(a.buf().unwrap().name(), "c.txt");
    assert_eq!(a.focus, Focus::Editor);
    assert_eq!(a.bufs.len(), 3);
}

#[test]
fn tree_creates_and_renames_files() {
    let d = Dir::new(&[("a.txt", "one\n")]);
    let mut a = app(&d, &[], false);
    assert_eq!(a.focus, Focus::Tree);
    a.feed("anew.md<Enter>");
    assert!(Path::new(&d.0.join("new.md")).is_file());
    a.focus = Focus::Tree;
    let row = a.tree.rows.iter().position(|r| r.name == "a.txt").unwrap();
    a.tree.sel = row;
    a.feed("r");
    let Some(Overlay::Prompt(p)) = &a.overlay else { panic!("no prompt") };
    assert_eq!(p.input.text, "a.txt");
    a.feed("<C-u>z.txt<Enter>");
    assert!(d.0.join("z.txt").is_file() && !d.0.join("a.txt").exists());
}

#[test]
fn help_and_leader_menu_render() {
    let d = Dir::new(&[("a.txt", "one\n")]);
    let mut a = app(&d, &["a.txt"], false);
    a.feed("<F1>");
    let s = screen(&mut a, 110, 40);
    assert!(s.contains("Key reference") && s.contains("Ctrl+S"), "{s}");
    assert!(s.contains("Everywhere ─") && s.contains("0% · j/k scroll · Esc close"), "{s}");
    // Scrolling past the end clamps, and long descriptions wrap rather than being cut.
    a.feed(&"j".repeat(2000));
    let s = screen(&mut a, 60, 40);
    assert!(s.contains("100% · j/k scroll"), "{s}");
    assert!(matches!(a.overlay, Some(Overlay::Help(n)) if n < 2000));
    a.feed("<Esc>,");
    let s = screen(&mut a, 110, 40);
    assert!(s.contains("Save"), "{s}");
    a.feed("<Esc>");
    assert!(a.overlay.is_none());
}

#[test]
fn the_terminal_cursor_tracks_the_text_cursor() {
    let d = Dir::new(&[("a.txt", "alpha beta\n\tx\n")]);
    let mut a = app(&d, &["a.txt"], false);
    a.state.wrap = true;
    screen(&mut a, 80, 20);
    let t = a.lay.text;
    assert_eq!(a.cursor, Some((t.x, t.y)));
    a.feed("w");
    screen(&mut a, 80, 20);
    assert_eq!(a.cursor, Some((t.x + 6, t.y)));
    a.feed("A");
    screen(&mut a, 80, 20);
    assert_eq!(a.cursor, Some((t.x + 10, t.y)));
    a.feed("<Esc>j$");
    screen(&mut a, 80, 20);
    assert_eq!(a.cursor, Some((t.x + 4, t.y + 1)));
    // A long line wraps; the cursor follows it onto the next row.
    a.feed(&format!("o{}<Esc>", "word ".repeat(30)));
    screen(&mut a, 80, 20);
    let (_, y) = a.cursor.unwrap();
    assert!(y > t.y + 2, "{:?}", a.cursor);
    a.feed(":");
    screen(&mut a, 80, 20);
    assert_eq!(a.cursor, Some((1, 19)));
}

