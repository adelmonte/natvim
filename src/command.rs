//! The command line's vocabulary. Every command has a plain description, and
//! typing part of a description finds the command.

use std::path::{Path, PathBuf};

pub struct Cmd {
    pub name: &'static str,
    pub alias: &'static [&'static str],
    pub args: &'static str,
    pub desc: &'static str,
}

const fn cmd(name: &'static str, alias: &'static [&'static str], args: &'static str, desc: &'static str) -> Cmd {
    Cmd { name, alias, args, desc }
}

pub const COMMANDS: &[Cmd] = &[
    cmd("w", &["write"], "[path]", "Save the file (to a new path if one is given)"),
    cmd("saveas", &["sav"], "<path>", "Save under a new name and keep editing that copy"),
    cmd("W", &["sudowrite"], "", "Save as root, for files you may not write (asks for your password)"),
    cmd("wa", &["wall"], "", "Save every modified file"),
    cmd("q", &["quit", "qa", "qall"], "", "Quit (asks first if something is unsaved)"),
    cmd("q!", &["qa!"], "", "Quit and throw away unsaved changes"),
    cmd("wq", &["x", "xa", "wqa"], "", "Save everything and quit"),
    cmd("e", &["edit", "open"], "<path>", "Open a file"),
    cmd("e!", &["reload"], "", "Reload this file from disk, dropping unsaved changes"),
    cmd("new", &["enew"], "", "New empty file"),
    cmd("bd", &["bdelete", "close"], "", "Close this file"),
    cmd("bn", &["bnext"], "", "Go to the next open file"),
    cmd("bp", &["bprevious", "bprev"], "", "Go to the previous open file"),
    cmd("b", &["buffer"], "<number>", "Go to an open file by its position in the tab bar"),
    cmd("rename", &["mv"], "<name>", "Rename this file on disk"),
    cmd("s", &["substitute"], "/old/new/[g]", "Replace text in this line (g: every match, not just the first)"),
    cmd("%s", &[], "/old/new/g", "Replace text in the whole file"),
    cmd("noh", &["nohlsearch"], "", "Clear the search highlighting"),
    cmd("d", &["delete"], "", "Delete the line (or the given line range)"),
    cmd("sort", &[], "", "Sort the selected lines, or the whole file"),
    cmd("undo", &["u"], "", "Undo the last change"),
    cmd("redo", &["red"], "", "Redo the change that was undone"),
    cmd("set", &["se"], "<option>", "Change an option: wrap, spell, number, relativenumber, hidden, ts=4, et, ft=rust"),
    cmd("find", &["files"], "", "Find a file by name"),
    cmd("grep", &["rg"], "[text]", "Search for text in all files"),
    cmd("buffers", &["ls"], "", "List the open files"),
    cmd("recent", &["oldfiles"], "", "List recently opened files"),
    cmd("tree", &["sidebar"], "", "Show or hide the file tree and outline"),
    cmd("cd", &[], "<folder>", "Point the file tree at another folder"),
    cmd("fold", &["foldall"], "", "Fold every top-level block"),
    cmd("unfold", &["unfoldall"], "", "Open every fold"),
    cmd("cua", &[], "", "Switch between CUA keys (Ctrl+C/V, Shift+arrows) and vim keys"),
    cmd("config", &[], "", "Open the configuration file"),
    cmd("home", &["dashboard", "Alpha"], "", "Show the start screen (Esc returns to the file)"),
    cmd("help", &["h", "keys"], "", "Show the key reference"),
];

pub fn resolve(name: &str) -> Option<&'static Cmd> {
    COMMANDS.iter().find(|c| c.name == name || c.alias.contains(&name))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Addr {
    Line(usize),
    Current,
    Last,
    VisualStart,
    VisualEnd,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Range {
    None,
    All,
    One(Addr, isize),
    Span((Addr, isize), (Addr, isize)),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parsed {
    pub range: Range,
    pub name: String,
    pub args: String,
}

fn addr(s: &str) -> Option<((Addr, isize), &str)> {
    let digits = s.chars().take_while(char::is_ascii_digit).count();
    let (a, mut rest) = if digits > 0 {
        (Addr::Line(s[..digits].parse().ok()?), &s[digits..])
    } else if let Some(r) = s.strip_prefix('.') {
        (Addr::Current, r)
    } else if let Some(r) = s.strip_prefix('$') {
        (Addr::Last, r)
    } else if let Some(r) = s.strip_prefix("'<") {
        (Addr::VisualStart, r)
    } else if let Some(r) = s.strip_prefix("'>") {
        (Addr::VisualEnd, r)
    } else if s.starts_with(['+', '-']) {
        (Addr::Current, s)
    } else {
        return None;
    };
    let mut off = 0isize;
    while let Some(sign) = rest.chars().next().filter(|c| *c == '+' || *c == '-') {
        let d = rest[1..].chars().take_while(char::is_ascii_digit).count();
        let n: isize = if d == 0 { 1 } else { rest[1..1 + d].parse().ok()? };
        off += if sign == '+' { n } else { -n };
        rest = &rest[1 + d..];
    }
    Some(((a, off), rest))
}

fn split_range(s: &str) -> (Range, &str) {
    if let Some(r) = s.strip_prefix('%') {
        return (Range::All, r);
    }
    if let Some((a, r)) = addr(s) {
        if let Some((b, r2)) = r.strip_prefix(',').and_then(addr) {
            return (Range::Span(a, b), r2);
        }
        return (Range::One(a.0, a.1), r);
    }
    (Range::None, s)
}

/// Split a command line (without the leading colon) into range, name and arguments.
pub fn parse(line: &str) -> Parsed {
    let (range, mut s) = split_range(line.trim_start());
    s = s.trim_start();
    let n = s.chars().take_while(|c| c.is_ascii_alphabetic()).count();
    let mut name = s[..n].to_string();
    let mut rest = &s[n..];
    if let Some(r) = rest.strip_prefix('!') {
        name.push('!');
        rest = r;
    }
    Parsed { range, name, args: rest.trim().to_string() }
}

/// Split `/old/new/flags` on its first character.
pub fn split_substitute(args: &str) -> Option<(String, String, String)> {
    let mut cs = args.chars();
    let delim = cs.next().filter(|c| !c.is_alphanumeric() && !c.is_whitespace())?;
    let mut parts = vec![String::new()];
    let mut escaped = false;
    for c in cs {
        if escaped {
            if c != delim {
                parts.last_mut()?.push('\\');
            }
            parts.last_mut()?.push(c);
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == delim && parts.len() < 3 {
            parts.push(String::new());
        } else {
            parts.last_mut()?.push(c);
        }
    }
    parts.resize(3, String::new());
    let flags = parts.pop()?;
    let rep = parts.pop()?;
    Some((parts.pop()?, rep, flags))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completion {
    /// What the command line becomes when this row is accepted.
    pub insert: String,
    pub label: String,
    pub desc: String,
    /// Accepting it leaves nothing more to type.
    pub complete: bool,
}

pub const OPTIONS: &[(&str, &str)] = &[
    ("wrap", "Wrap long lines at the window edge"),
    ("nowrap", "Let long lines run off the right edge"),
    ("spell", "Underline misspelled words"),
    ("nospell", "Stop spell checking"),
    ("number", "Show line numbers"),
    ("nonumber", "Hide line numbers"),
    ("relativenumber", "Number lines by distance from the cursor"),
    ("norelativenumber", "Number lines from the top"),
    ("hidden", "Show dot-files in the file tree"),
    ("nohidden", "Hide dot-files in the file tree"),
    ("et", "Tab key inserts spaces"),
    ("noet", "Tab key inserts a real tab"),
    ("ts=", "Indent width, e.g. ts=2"),
    ("ft=", "File type for highlighting, e.g. ft=rust"),
];

pub fn expand_home(p: &str) -> PathBuf {
    match p.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => dirs::home_dir().unwrap_or_default().join(rest.trim_start_matches('/')),
        _ => PathBuf::from(p),
    }
}

fn complete_path(head: &str, arg: &str, cwd: &Path, dirs_only: bool) -> Vec<Completion> {
    let (dir_part, prefix) = match arg.rfind('/') {
        Some(i) => (&arg[..=i], &arg[i + 1..]),
        None => ("", arg),
    };
    let dir = if dir_part.is_empty() { cwd.to_path_buf() } else { cwd.join(expand_home(dir_part)) };
    let Ok(rd) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut names: Vec<(String, bool)> = rd
        .flatten()
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path().is_dir()))
        .filter(|(n, d)| n.to_lowercase().starts_with(&prefix.to_lowercase()) && (prefix.starts_with('.') || !n.starts_with('.')) && (*d || !dirs_only))
        .collect();
    names.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
    names
        .into_iter()
        .take(60)
        .map(|(n, d)| {
            let shown = if d { format!("{n}/") } else { n };
            Completion { insert: format!("{head}{dir_part}{shown}"), label: shown, desc: if d { "folder".into() } else { String::new() }, complete: !d }
        })
        .collect()
}

/// Rows for the completion list, best match first.
pub fn complete(input: &str, cwd: &Path) -> Vec<Completion> {
    let lead = &input[..input.len() - input.trim_start().len()];
    let body = input.trim_start();
    // Whatever range was typed is kept in front of the completed command.
    let (_, after_name) = split_range(body);
    let range_txt = &body[..body.len() - after_name.len()];
    if let Some(space) = after_name.find(' ') {
        let name = &after_name[..space];
        let arg = after_name[space + 1..].trim_start();
        let head = format!("{lead}{range_txt}{name} ");
        return match resolve(name).map(|c| c.name) {
            Some("e" | "w" | "saveas") => complete_path(&head, arg, cwd, false),
            Some("cd") => complete_path(&head, arg, cwd, true),
            Some("set") => OPTIONS
                .iter()
                .filter(|(o, _)| o.starts_with(arg))
                .map(|(o, d)| Completion { insert: format!("{head}{o}"), label: o.to_string(), desc: d.to_string(), complete: !o.ends_with('=') })
                .collect(),
            Some(n) => resolve(n).map(|c| vec![Completion { insert: input.to_string(), label: format!("{} {}", c.name, c.args), desc: c.desc.to_string(), complete: true }]).unwrap_or_default(),
            None => Vec::new(),
        };
    }
    if range_txt == "%" && after_name.is_empty() {
        return vec![Completion { insert: format!("{lead}%s/"), label: "%s /old/new/g".into(), desc: "Replace text in the whole file".into(), complete: false }];
    }
    let q = after_name.to_lowercase();
    if q.starts_with("s/") {
        return Vec::new();
    }
    let mut rows: Vec<(usize, usize, &Cmd)> = COMMANDS
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let desc = c.desc.to_lowercase();
            let score = if q.is_empty() {
                0
            } else if c.name.to_lowercase() == q || c.alias.contains(&q.as_str()) {
                0
            } else if c.name.to_lowercase().starts_with(&q) {
                1
            } else if c.alias.iter().any(|a| a.starts_with(&q)) {
                2
            } else if desc.split(|ch: char| !ch.is_alphanumeric()).any(|w| w.starts_with(&q)) {
                3
            } else if desc.contains(&q) {
                4
            } else {
                return None;
            };
            Some((score, i, c))
        })
        .collect();
    rows.sort_by_key(|r| (r.0, r.1));
    rows.into_iter()
        .map(|(_, _, c)| {
            let takes_args = !c.args.is_empty() && !c.args.starts_with('[');
            let (insert, complete) = if c.name == "%s" || c.name == "s" {
                (format!("{lead}{range_txt}{}/", c.name), false)
            } else if !c.args.is_empty() {
                (format!("{lead}{range_txt}{} ", c.name), !takes_args)
            } else {
                (format!("{lead}{range_txt}{}", c.name), true)
            };
            let label = if c.args.is_empty() { c.name.to_string() } else { format!("{} {}", c.name, c.args) };
            Completion { insert, label, desc: c.desc.to_string(), complete }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ranges_and_names() {
        assert_eq!(parse("w"), Parsed { range: Range::None, name: "w".into(), args: String::new() });
        assert_eq!(parse("w foo.txt").args, "foo.txt");
        assert_eq!(parse("q!").name, "q!");
        assert_eq!(parse("42"), Parsed { range: Range::One(Addr::Line(42), 0), name: String::new(), args: String::new() });
        assert_eq!(parse("%s/a/b/g"), Parsed { range: Range::All, name: "s".into(), args: "/a/b/g".into() });
        assert_eq!(parse("'<,'>sort").range, Range::Span((Addr::VisualStart, 0), (Addr::VisualEnd, 0)));
        assert_eq!(parse(".,.+3d").range, Range::Span((Addr::Current, 0), (Addr::Current, 3)));
        assert_eq!(parse("2,$d").range, Range::Span((Addr::Line(2), 0), (Addr::Last, 0)));
        assert_eq!(parse("set ts=2"), Parsed { range: Range::None, name: "set".into(), args: "ts=2".into() });
    }

    #[test]
    fn splits_substitute() {
        assert_eq!(split_substitute("/a/b/g"), Some(("a".into(), "b".into(), "g".into())));
        assert_eq!(split_substitute("/a/b"), Some(("a".into(), "b".into(), String::new())));
        assert_eq!(split_substitute(r"/a\/b/c/"), Some(("a/b".into(), "c".into(), String::new())));
        assert_eq!(split_substitute(r"#\d+#n#"), Some((r"\d+".into(), "n".into(), String::new())));
        assert_eq!(split_substitute("abc"), None);
    }

    #[test]
    fn completes_by_name_and_description() {
        let cwd = Path::new("/");
        let c = complete("", cwd);
        assert_eq!(c.len(), COMMANDS.len());
        assert_eq!(complete("sav", cwd)[0].label, "saveas <path>");
        assert_eq!(complete("sav", cwd)[0].insert, "saveas ");
        assert!(!complete("sav", cwd)[0].complete);
        let by_desc: Vec<String> = complete("save", cwd).into_iter().map(|c| c.label).collect();
        assert!(by_desc.contains(&"w [path]".to_string()) && by_desc.contains(&"wq".to_string()));
        assert_eq!(complete("quit", cwd)[0].label, "q");
        assert_eq!(complete("replace", cwd)[0].insert, "s/");
        assert_eq!(complete("set wr", cwd)[0].insert, "set wrap");
        assert_eq!(complete("%", cwd)[0].insert, "%s/");
        assert!(complete("zzzz", cwd).is_empty());
        assert_eq!(complete("'<,'>so", cwd)[0].insert, "'<,'>sort");
    }

    #[test]
    fn every_command_resolves() {
        for c in COMMANDS {
            assert!(resolve(c.name).is_some());
            for a in c.alias {
                assert_eq!(resolve(a).map(|r| r.name), Some(c.name), "{a}");
            }
        }
    }
}
