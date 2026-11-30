//! Scripted-key tests: type a key string at a buffer, check the result.

use super::{Editor, Mode};
use crate::buffer::{Buffer, Pos};
use crate::clipboard::Clipboard;

fn ed() -> Editor {
    Editor::new(Clipboard::new(false))
}

/// Run `keys` on `text`; returns the text and cursor.
fn run(text: &str, keys: &str) -> (String, Pos) {
    let mut b = Buffer::from_text(text);
    let mut e = ed();
    e.feed(&mut b, keys);
    (b.rope.to_string(), b.cursor)
}

fn t(text: &str, keys: &str) -> String {
    run(text, keys).0
}

fn cua(text: &str, keys: &str) -> String {
    let mut b = Buffer::from_text(text);
    let mut e = ed();
    e.toggle_cua(&mut b);
    e.feed(&mut b, keys);
    b.rope.to_string()
}

#[test]
fn basic_motions() {
    assert_eq!(run("one two\nthree", "w").1, Pos::new(0, 4));
    assert_eq!(run("one two\nthree", "ww").1, Pos::new(1, 0));
    assert_eq!(run("one two\nthree", "$").1, Pos::new(0, 6));
    assert_eq!(run("one two\nthree", "G").1, Pos::new(1, 0));
    assert_eq!(run("one two\nthree", "Ggg").1, Pos::new(0, 0));
    assert_eq!(run("one two\nthree", "jl").1, Pos::new(1, 1));
    assert_eq!(run("  one\ntwo", "j^k^").1, Pos::new(0, 2));
    assert_eq!(run("a\nb\nc\nd", "2j").1, Pos::new(2, 0));
    assert_eq!(run("a\nb\nc\nd", "3G").1, Pos::new(2, 0));
    assert_eq!(run("a(b)c", "l%").1, Pos::new(0, 3));
    assert_eq!(run("abcabc", "fc;").1, Pos::new(0, 5));
    assert_eq!(run("abcabc", "tc").1, Pos::new(0, 1));
    assert_eq!(run("abcabc", "$Fa").1, Pos::new(0, 3));
    assert_eq!(run("a\n\nb\nc\n\nd", "}").1, Pos::new(1, 0));
    assert_eq!(run("a\n\nb\nc\n\nd", "}}").1, Pos::new(4, 0));
    assert_eq!(run("a\n\nb\nc\n\nd", "G{").1, Pos::new(4, 0));
}

#[test]
fn vertical_motion_remembers_the_column() {
    assert_eq!(run("abcdef\nab\nabcdef", "$jj").1, Pos::new(2, 5));
    assert_eq!(run("abcdef\nab\nabcdef", "3ljj").1, Pos::new(2, 3));
}

#[test]
fn delete_operators() {
    assert_eq!(t("one two three", "dw"), "two three");
    assert_eq!(t("one two three", "wd$"), "one ");
    assert_eq!(t("one two three", "wD"), "one ");
    assert_eq!(t("one two three", "2dw"), "three");
    assert_eq!(t("one two three", "d2w"), "three");
    assert_eq!(t("a\nb\nc", "dd"), "b\nc");
    assert_eq!(t("a\nb\nc", "jdd"), "a\nc");
    assert_eq!(t("a\nb\nc", "Gdd"), "a\nb");
    assert_eq!(t("a\nb\nc", "2dd"), "c");
    assert_eq!(t("a\nb\nc", "dj"), "c");
    assert_eq!(t("a\nb\nc", "dG"), "");
    assert_eq!(t("one two", "wdb"), "two");
    assert_eq!(t("one two", "de"), " two");
    assert_eq!(t("abc", "lx"), "ac");
    assert_eq!(t("abc", "$X"), "ac");
    assert_eq!(t("a(b, c)d", "dt)"), ")d");
    assert_eq!(t("a(b, c)d", "df)"), "d");
    assert_eq!(t("one\ntwo", "wdw"), "one\n");
    assert_eq!(t("last word\nnext", "wdw"), "last \nnext");
    assert_eq!(t("a (b) c", "2ld%"), "a  c");
}

#[test]
fn change_and_insert() {
    assert_eq!(t("one two", "cwxx<Esc>"), "xx two");
    assert_eq!(t("a b c", "c2wx<Esc>"), "x c");
    assert_eq!(t("one two", "ciwxx<Esc>"), "xx two");
    assert_eq!(t("one two", "wcexx<Esc>"), "one xx");
    assert_eq!(t("    one\ntwo", "ccx<Esc>"), "    x\ntwo");
    assert_eq!(t("one two", "wCx<Esc>"), "one x");
    assert_eq!(t("abc", "ix<Esc>"), "xabc");
    assert_eq!(t("abc", "ax<Esc>"), "axbc");
    assert_eq!(t("abc", "Ax<Esc>"), "abcx");
    assert_eq!(t("  abc", "Ix<Esc>"), "  xabc");
    assert_eq!(t("abc", "sx<Esc>"), "xbc");
    assert_eq!(t("a\nb", "ox<Esc>"), "a\nx\nb");
    assert_eq!(t("a\nb", "Ox<Esc>"), "x\na\nb");
    assert_eq!(t("  a", "ox<Esc>"), "  a\n  x");
    assert_eq!(t("fn a() {", "ox<Esc>"), "fn a() {\n    x");
    assert_eq!(run("abc", "ix<Esc>").1, Pos::new(0, 0));
    assert_eq!(t("abc", "rx"), "xbc");
    assert_eq!(t("abc", "2rx"), "xxc");
    assert_eq!(t("abc", "~~"), "ABc");
}

#[test]
fn text_objects_with_operators() {
    assert_eq!(t(r#"say "hello world" now"#, "fhdi\""), r#"say "" now"#);
    assert_eq!(t(r#"say "hello world" now"#, "fhda\""), "say  now");
    assert_eq!(t("f(a, b)", "fadi("), "f()");
    assert_eq!(t("f(a, b)", "fada("), "f");
    assert_eq!(t("x[1, 2]", "f1ci[y<Esc>"), "x[y]");
    assert_eq!(t("one two three", "wdaw"), "one three");
    assert_eq!(t("fn a() {\n    x;\n    y;\n}\n", "jdi{"), "fn a() {\n}");
    assert_eq!(t("fn a() {\n    x;\n    y;\n}\n", "jci{z<Esc>"), "fn a() {\nz\n}");
    assert_eq!(t("a\nb\n\nc", "dip"), "\nc");
    assert_eq!(t("a\nb\n\nc", "dap"), "c");
}

#[test]
fn yank_and_put() {
    assert_eq!(t("a\nb", "yyp"), "a\na\nb");
    assert_eq!(t("a\nb", "yyP"), "a\na\nb");
    assert_eq!(t("a\nb", "jyyp"), "a\nb\nb");
    assert_eq!(t("a\nb", "yy2p"), "a\na\na\nb");
    assert_eq!(t("one two", "yiwwP"), "one onetwo");
    assert_eq!(t("one two", "yiw$p"), "one twoone");
    assert_eq!(t("ab", "xp"), "ba");
    assert_eq!(t("a\nb\nc", "ddp"), "b\na\nc");
    assert_eq!(t("a\nb\nc", "yjGp"), "a\nb\nc\na\nb");
    assert_eq!(t("a\nb", "Yjp"), "a\nb\na");
}

#[test]
fn undo_redo_and_repeat() {
    assert_eq!(t("one two three", "dwu"), "one two three");
    assert_eq!(t("one two three", "dwdwu"), "two three");
    assert_eq!(t("one two three", "dwdwuu<C-r>"), "two three");
    assert_eq!(t("one two three", "dw."), "three");
    assert_eq!(t("a\nb\nc", "dd."), "c");
    assert_eq!(t("a b c", "cwx<Esc>w.w."), "x x x");
    assert_eq!(t("abc", "ixy<Esc>u"), "abc");
    assert_eq!(t("a\nb\nc", "Ax<Esc>j.j."), "ax\nbx\ncx");
    assert_eq!(t("abc", "x.."), "");
    assert_eq!(t("a\nb", "oone<Esc>u"), "a\nb");
    assert_eq!(t("a\nb", ">>."), "        a\nb");
}

#[test]
fn indent_and_join() {
    assert_eq!(t("a\nb", ">>"), "    a\nb");
    assert_eq!(t("    a\nb", "<<"), "a\nb");
    assert_eq!(t("a\nb\nc", ">j"), "    a\n    b\nc");
    assert_eq!(t("a\nb\nc", "Vj>"), "    a\n    b\nc");
    assert_eq!(t("a\n  b\nc", "J"), "a b\nc");
    assert_eq!(t("a\n  b\nc", "3J"), "a b c");
    assert_eq!(t("a\nb\nc", "VjJ"), "a b\nc");
}

#[test]
fn visual_mode() {
    assert_eq!(t("one two three", "wved"), "one  three");
    assert_eq!(t("one two three", "vey$p"), "one two threeone");
    assert_eq!(t("a\nb\nc", "Vd"), "b\nc");
    assert_eq!(t("a\nb\nc", "Vjd"), "c");
    assert_eq!(t("a\nb\nc", "jVkd"), "c");
    assert_eq!(t("one two", "viwcx<Esc>"), "x two");
    assert_eq!(t("one two", "viw~"), "ONE two");
    assert_eq!(t("one two", "wviwU"), "one TWO");
    assert_eq!(t("one two", "vlrx"), "xxe two");
    assert_eq!(t("(a b)", "lvi(d"), "()");
    assert_eq!(t("one two", "vlloy$p"), "one twoone");
    assert_eq!(t("a\nb", "Vyjp"), "a\nb\na");
    let mut b = Buffer::from_text("abc");
    let mut e = ed();
    e.feed(&mut b, "vl<Esc>");
    assert_eq!(e.mode, Mode::Normal);
    assert!(b.anchor.is_none());
}

#[test]
fn search_motions() {
    let mut b = Buffer::from_text("foo bar foo\nbar foo");
    let mut e = ed();
    e.search.set("foo", true);
    e.feed(&mut b, "n");
    assert_eq!(b.cursor, Pos::new(0, 8));
    e.feed(&mut b, "n");
    assert_eq!(b.cursor, Pos::new(1, 4));
    e.feed(&mut b, "N");
    assert_eq!(b.cursor, Pos::new(0, 8));
    e.feed(&mut b, "dn");
    assert_eq!(b.rope.to_string(), "foo bar foo");
    assert_eq!(run("foo bar foo", "*").1, Pos::new(0, 8));
    assert_eq!(run("foo bar foo", "$#").1, Pos::new(0, 0));
}

#[test]
fn insert_niceties() {
    assert_eq!(t("", "i(<Esc>"), "()");
    assert_eq!(t("", "i(a)<Esc>"), "(a)");
    assert_eq!(t("", "i\"a\"<Esc>"), "\"a\"");
    assert_eq!(t("", "idon't<Esc>"), "don't");
    assert_eq!(t("", "i(<BS><Esc>"), "");
    assert_eq!(t("", "i{<CR>x<Esc>"), "{\n    x\n}");
    assert_eq!(t("    a", "A<CR>b<Esc>"), "    a\n    b");
    assert_eq!(t("    a", "A<CR><CR>b<Esc>"), "    a\n\n    b");
    assert_eq!(t("", "i<Tab>x<Esc>"), "    x");
    assert_eq!(t("        x", "I<BS><Esc>"), "    x");
    assert_eq!(t("a\nb", "jI<BS><Esc>"), "ab");
    assert_eq!(t("if x {\n    y", "Go}<Esc>"), "if x {\n    y\n}");
    assert_eq!(t("abc", "Axjj"), "abcx");
    assert_eq!(run("abc", "Axjj").1, Pos::new(0, 3));
    assert_eq!(t("one two", "A<C-BS><Esc>"), "one ");
}

#[test]
fn cua_editing() {
    assert_eq!(cua("", "hello"), "hello");
    assert_eq!(cua("hello", "<S-Right><S-Right>x"), "xllo");
    assert_eq!(cua("hello", "<S-End><BS>"), "");
    assert_eq!(cua("one two", "<C-S-Right><C-c><End><C-v>"), "one twoone ");
    assert_eq!(cua("one two", "<C-S-Right><C-x><End><C-v>"), "twoone ");
    assert_eq!(cua("abc", "x<C-z>"), "abc");
    assert_eq!(cua("abc", "x<C-z><C-y>"), "xabc");
    assert_eq!(cua("abc", "x<C-z><C-S-z>"), "xabc");
    assert_eq!(cua("abc", "<C-a>x"), "x");
    assert_eq!(cua("a\nb", "<S-Down><Tab>"), "    a\nb");
    assert_eq!(cua("a\nb", "<S-Down><S-Down><Tab>"), "    a\n    b");
    assert_eq!(cua("    a\n    b", "<C-a><S-Tab>"), "a\nb");
    assert_eq!(cua("abc", "<S-Right><S-Right><Left>x"), "xabc");
    assert_eq!(cua("abc", "<S-Right><S-Right><Right>x"), "abxc");
    assert_eq!(cua("abc", "<S-Right><Esc>x"), "axbc");
    assert_eq!(cua("one two", "<End><C-BS>"), "one ");
    assert_eq!(cua("one two", "<C-Del>"), "two");
    assert_eq!(cua("ab\ncd", "<Down><Down>x"), "ab\ncdx");
    assert_eq!(cua("ab\ncd", "<Down><Up><Up>x"), "xab\ncd");
    assert_eq!(cua("one two three", "one <C-z>"), "one two three");
}

#[test]
fn cua_selection_ranges() {
    let mut b = Buffer::from_text("hello world");
    let mut e = ed();
    e.toggle_cua(&mut b);
    assert_eq!(e.mode, Mode::Cua);
    e.feed(&mut b, "<S-Right><S-Right>");
    assert_eq!(e.selected_text(&b).as_deref(), Some("he"));
    e.select_word(&mut b, Pos::new(0, 7));
    assert_eq!(e.selected_text(&b).as_deref(), Some("world"));
    e.select_line(&mut b, 0);
    assert_eq!(e.selected_text(&b).as_deref(), Some("hello world"));
    e.toggle_cua(&mut b);
    assert_eq!(e.mode, Mode::Normal);
    e.select_word(&mut b, Pos::new(0, 1));
    assert_eq!(e.selected_text(&b).as_deref(), Some("hello"));
}

#[test]
fn comments_and_line_moves() {
    let mut b = Buffer::from_text("    a\n    b\nc");
    let mut e = ed();
    e.toggle_comment(&mut b, "//", "");
    assert_eq!(b.line(0), "    // a");
    e.toggle_comment(&mut b, "//", "");
    assert_eq!(b.line(0), "    a");
    e.feed(&mut b, "Vj");
    e.toggle_comment(&mut b, "#", "");
    assert_eq!(b.rope.to_string(), "    # a\n    # b\nc");
    e.feed(&mut b, "ggVj");
    e.toggle_comment(&mut b, "#", "");
    assert_eq!(b.rope.to_string(), "    a\n    b\nc");
    e.feed(&mut b, "gg");
    e.toggle_comment(&mut b, "<!--", "-->");
    assert_eq!(b.line(0), "    <!-- a -->");
    e.toggle_comment(&mut b, "<!--", "-->");
    assert_eq!(b.line(0), "    a");
    e.move_lines(&mut b, true);
    assert_eq!(b.rope.to_string(), "    b\n    a\nc");
    assert_eq!(b.cursor.line, 1);
    e.move_lines(&mut b, true);
    e.move_lines(&mut b, true);
    assert_eq!(b.rope.to_string(), "    b\nc\n    a");
    e.move_lines(&mut b, false);
    assert_eq!(b.rope.to_string(), "    b\n    a\nc");
    b.undo();
    assert_eq!(b.rope.to_string(), "    b\nc\n    a");
}

#[test]
fn folds_act_as_one_line() {
    let mut b = Buffer::from_text("a\nfn x() {\n    1\n}\nb");
    let mut e = ed();
    e.feed(&mut b, "jzaj");
    assert_eq!(b.cursor.line, 4);
    e.feed(&mut b, "k");
    assert_eq!(b.cursor.line, 1);
    e.feed(&mut b, "dd");
    assert_eq!(b.rope.to_string(), "a\nb");
}

#[test]
fn pending_state_is_reported_and_cancelled() {
    let mut b = Buffer::from_text("one two");
    let mut e = ed();
    e.feed(&mut b, "2d");
    assert_eq!(e.pending(), "2d");
    assert!(!e.idle());
    e.feed(&mut b, "<Esc>");
    assert!(e.idle());
    e.feed(&mut b, "dq");
    assert!(e.idle());
    assert_eq!(b.rope.to_string(), "one two");
}

#[test]
fn esc_leaves_cua() {
    let mut b = Buffer::from_text("abc");
    let mut e = ed();
    e.toggle_cua(&mut b);
    e.feed(&mut b, "<S-Right><Esc>");
    assert_eq!(e.mode, Mode::Cua);
    e.feed(&mut b, "<Esc>");
    assert_eq!(e.mode, Mode::Normal);
}
