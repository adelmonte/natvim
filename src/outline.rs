//! The outline pane: symbols found by simple per-language line patterns.
//! Not a parser; it recognises the lines that start a definition.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    pub line: usize,
    pub depth: usize,
    pub kind: &'static str,
    pub name: String,
}

fn ident(s: &str) -> String {
    let id: String = s.chars().take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | ':' | '.' | '-')).collect();
    id.trim_end_matches([':', '.', '-']).to_string()
}

/// Strip any of `words` (each followed by a space) from the front, repeatedly.
fn skip<'a>(mut s: &'a str, words: &[&str]) -> &'a str {
    loop {
        let before = s;
        for w in words {
            if let Some(r) = s.strip_prefix(w)
                && (r.starts_with(' ') || r.starts_with('('))
            {
                s = r.trim_start();
                if s.starts_with('(')
                    && let Some(i) = s.find(')')
                {
                    s = s[i + 1..].trim_start();
                }
            }
        }
        if s == before {
            return s;
        }
    }
}

/// `keyword name` pairs: returns the kind and the name after the keyword.
fn keyworded(s: &str, table: &[(&'static str, &'static str)]) -> Option<(&'static str, String)> {
    table.iter().find_map(|(kw, kind)| {
        let rest = s.strip_prefix(kw)?;
        if !rest.starts_with([' ', '\t']) {
            return None;
        }
        let name = ident(rest.trim_start());
        (!name.is_empty()).then(|| (*kind, name))
    })
}

fn one(line: &str, ft: &str) -> Option<(&'static str, String)> {
    let t = line.trim_start();
    match ft {
        "rust" => {
            let s = skip(t, &["pub", "async", "unsafe", "const", "extern", "default"]);
            if let Some(rest) = s.strip_prefix("impl") {
                let rest = rest.trim_start();
                let rest = if rest.starts_with('<') { rest.split_once('>').map(|x| x.1).unwrap_or(rest) } else { rest };
                let name: String = rest.trim().trim_end_matches('{').trim().to_string();
                return (!name.is_empty() && (line.trim_end().ends_with('{') || line.contains(" for "))).then_some(("impl", name));
            }
            if let Some(rest) = s.strip_prefix("macro_rules!") {
                return Some(("macro", ident(rest.trim_start())));
            }
            keyworded(s, &[("fn", "fn"), ("struct", "struct"), ("enum", "enum"), ("trait", "trait"), ("mod", "mod"), ("type", "type"), ("union", "struct")])
                .or_else(|| (line.len() == t.len()).then(|| keyworded(skip(t, &["pub"]), &[("const", "const"), ("static", "const")])).flatten())
        }
        "python" => keyworded(skip(t, &["async"]), &[("def", "fn"), ("class", "class")]),
        "lua" => {
            let s = skip(t, &["local"]);
            keyworded(s, &[("function", "fn")]).or_else(|| {
                let (name, rest) = s.split_once('=')?;
                rest.trim_start().starts_with("function").then(|| ("fn", ident(name.trim()))).filter(|x| !x.1.is_empty())
            })
        }
        "javascript" | "typescript" | "typescriptreact" => {
            let s = skip(t, &["export", "default", "async", "declare", "abstract"]);
            keyworded(s, &[("function", "fn"), ("function*", "fn"), ("class", "class"), ("interface", "type"), ("type", "type"), ("enum", "enum")]).or_else(|| {
                let (kind, name) = keyworded(s, &[("const", "const"), ("let", "const")])?;
                let rest = s.split_once('=')?.1;
                (line.len() == t.len() && (rest.contains("=>") || rest.trim_start().starts_with("function"))).then_some((if rest.contains("=>") { "fn" } else { kind }, name))
            })
        }
        "go" => {
            let s = t;
            if let Some(rest) = s.strip_prefix("func ") {
                let rest = rest.trim_start();
                let rest = if rest.starts_with('(') { rest.split_once(')').map(|x| x.1.trim_start()).unwrap_or(rest) } else { rest };
                let name = ident(rest);
                return (!name.is_empty()).then_some(("fn", name));
            }
            keyworded(s, &[("type", "type")])
        }
        "sh" | "fish" | "zsh" => keyworded(t, &[("function", "fn")]).or_else(|| {
            let name = ident(t);
            (line.len() == t.len() && !name.is_empty() && t[name.len()..].trim_start().starts_with("()")).then_some(("fn", name))
        }),
        "c" | "c++" | "java" | "c#" | "kotlin" | "php" => {
            let s = skip(t, &["public", "private", "protected", "static", "final", "abstract", "typedef", "export", "inline", "extern", "virtual", "override", "suspend", "open", "data"]);
            if let Some(found) = keyworded(s, &[("class", "class"), ("struct", "struct"), ("enum", "enum"), ("interface", "type"), ("namespace", "mod"), ("fun", "fn"), ("function", "fn"), ("#define", "macro")]) {
                return (!line.trim_end().ends_with(';') || found.0 == "macro").then_some(found);
            }
            // A function definition: starts at column 0, has "name(" and does not end the statement.
            let end = line.trim_end();
            if line.len() != t.len() || end.ends_with(';') || !(end.ends_with('{') || end.ends_with(')')) || t.starts_with(['#', '/', '}', '{']) {
                return None;
            }
            let head = &t[..t.find('(')?];
            let name = head.rsplit(|c: char| c.is_whitespace() || c == '*' || c == '&').next()?;
            (head.contains(' ') && !name.is_empty() && !matches!(name, "if" | "for" | "while" | "switch" | "return")).then(|| ("fn", name.to_string()))
        }
        "toml" | "ini" | "desktop" => {
            let inner = t.strip_prefix("[[").and_then(|r| r.split_once("]]")).or_else(|| t.strip_prefix('[').and_then(|r| r.split_once(']')))?;
            (line.len() == t.len()).then(|| ("section", inner.0.trim().to_string()))
        }
        "yaml" => {
            let name = ident(t);
            (line.len() == t.len() && !name.is_empty() && t[name.len()..].starts_with(':')).then_some(("key", name))
        }
        "makefile" => {
            let name = ident(t);
            (line.len() == t.len() && !name.is_empty() && !name.starts_with('.') && t[name.len()..].starts_with(':') && !t[name.len()..].starts_with(":=")).then_some(("target", name))
        }
        "css" | "scss" => (line.len() == t.len() && t.ends_with('{') && !t.starts_with('@')).then(|| ("rule", t.trim_end_matches('{').trim().to_string())),
        "viml" | "vimscript" => keyworded(t, &[("function", "fn"), ("function!", "fn"), ("command", "cmd"), ("command!", "cmd")]),
        _ => None,
    }
}

pub fn compute(lines: &[String], ft: &str) -> Vec<Symbol> {
    let mut out = Vec::new();
    if ft == "markdown" {
        let mut fenced = false;
        for (i, l) in lines.iter().enumerate() {
            if l.trim_start().starts_with("```") || l.trim_start().starts_with("~~~") {
                fenced = !fenced;
                continue;
            }
            let hashes = l.chars().take_while(|c| *c == '#').count();
            if !fenced && (1..=6).contains(&hashes) && l[hashes..].starts_with(' ') {
                out.push(Symbol { line: i, depth: hashes - 1, kind: "#", name: l[hashes..].trim().trim_end_matches('#').trim().to_string() });
            }
        }
        return out;
    }
    // Indentation of the enclosing symbols, to turn indent into depth.
    let mut stack: Vec<usize> = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        if l.trim().is_empty() || l.len() > 400 {
            continue;
        }
        let indent = l.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { 4 } else { 1 }).sum::<usize>();
        while stack.last().is_some_and(|s| *s >= indent) {
            stack.pop();
        }
        if let Some((kind, name)) = one(l, ft) {
            out.push(Symbol { line: i, depth: stack.len(), kind, name });
            stack.push(indent);
        }
        if out.len() >= 5000 {
            break;
        }
    }
    out
}

/// Kind of the rows that head a group of symbols; they have no line.
pub const GROUP: &str = "group";
pub const NO_LINE: usize = usize::MAX;

fn plural(kind: &str) -> String {
    match kind {
        "fn" | "def" | "function" | "func" => "functions".into(),
        "impl" => "implementations".into(),
        "mod" => "modules".into(),
        "const" => "constants".into(),
        "class" => "classes".into(),
        "cmd" => "commands".into(),
        "type" => "typedefs".into(),
        "local" | "var" | "let" => "variables".into(),
        k if k.ends_with('s') => k.to_string(),
        k => format!("{k}s"),
    }
}

/// Lay the symbols out the way Tagbar does: things that contain other
/// things first, then the rest grouped by kind, each sorted by name.
/// Markdown keeps its heading order.
pub fn arrange(symbols: Vec<Symbol>, ft: &str) -> Vec<Symbol> {
    if ft == "markdown" || symbols.is_empty() {
        return symbols;
    }
    let mut items: Vec<(Symbol, Vec<Symbol>)> = Vec::new();
    for s in symbols {
        match items.last_mut() {
            Some(last) if s.depth > 0 => last.1.push(s),
            _ => items.push((Symbol { depth: 0, ..s }, Vec::new())),
        }
    }
    let key = |s: &Symbol| s.name.to_lowercase();
    let (mut scopes, mut leaves): (Vec<_>, Vec<_>) = items.into_iter().partition(|i| !i.1.is_empty());
    scopes.sort_by_key(|i| key(&i.0));
    let mut out = Vec::new();
    for (head, mut kids) in scopes {
        if kids.iter().all(|k| k.depth == 1) {
            kids.sort_by_key(key);
        }
        out.push(head);
        out.extend(kids);
    }
    let mut kinds: Vec<&'static str> = Vec::new();
    for (s, _) in &leaves {
        if !kinds.contains(&s.kind) {
            kinds.push(s.kind);
        }
    }
    leaves.sort_by_key(|i| key(&i.0));
    for kind in kinds {
        out.push(Symbol { line: NO_LINE, depth: 0, kind: GROUP, name: plural(kind) });
        out.extend(leaves.iter().filter(|l| l.0.kind == kind).map(|l| Symbol { depth: 1, ..l.0.clone() }));
    }
    out
}

/// Index of the symbol the cursor is in.
pub fn current(symbols: &[Symbol], line: usize) -> Option<usize> {
    symbols.iter().enumerate().filter(|(_, s)| s.line != NO_LINE && s.line <= line).max_by_key(|(_, s)| s.line).map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn syms(src: &str, ft: &str) -> Vec<(usize, usize, &'static str, String)> {
        let lines: Vec<String> = src.lines().map(String::from).collect();
        compute(&lines, ft).into_iter().map(|s| (s.line, s.depth, s.kind, s.name)).collect()
    }

    #[test]
    fn rust_symbols_nest() {
        let s = syms("pub struct A {\n    x: u8,\n}\n\nimpl<T> Foo for A {\n    pub(crate) async fn go(&self) {}\n    fn two() {\n    }\n}\nconst X: u8 = 1;\nfn main() {\n    let type_name = 1;\n}\n", "rust");
        assert_eq!(s, vec![
            (0, 0, "struct", "A".into()),
            (4, 0, "impl", "Foo for A".into()),
            (5, 1, "fn", "go".into()),
            (6, 1, "fn", "two".into()),
            (9, 0, "const", "X".into()),
            (10, 0, "fn", "main".into()),
        ]);
    }

    #[test]
    fn other_languages() {
        assert_eq!(syms("# Title\n\n## Sub\n```\n# not\n```\n", "markdown"), vec![(0, 0, "#", "Title".into()), (2, 1, "#", "Sub".into())]);
        assert_eq!(syms("class A:\n    def f(self):\n        pass\nasync def g():\n    pass\n", "python"), vec![(0, 0, "class", "A".into()), (1, 1, "fn", "f".into()), (3, 0, "fn", "g".into())]);
        assert_eq!(syms("local function a()\nend\nM.b = function()\nend\nfunction M.c()\nend\n", "lua").iter().map(|s| s.3.clone()).collect::<Vec<_>>(), vec!["a", "M.b", "M.c"]);
        assert_eq!(syms("[package]\nname = \"x\"\n[[bin]]\n", "toml").iter().map(|s| s.3.clone()).collect::<Vec<_>>(), vec!["package", "bin"]);
        assert_eq!(syms("function foo\nend\nbar() {\n}\n", "sh").iter().map(|s| s.3.clone()).collect::<Vec<_>>(), vec!["foo", "bar"]);
        assert_eq!(syms("static int add(int a, int b) {\n    return a + b;\n}\nint x = f(1);\nstruct P {\n};\n", "c").iter().map(|s| s.3.clone()).collect::<Vec<_>>(), vec!["add", "P"]);
        assert_eq!(syms("export function a() {}\nconst b = () => 1\nclass C {}\n", "javascript").iter().map(|s| s.3.clone()).collect::<Vec<_>>(), vec!["a", "b", "C"]);
        assert_eq!(syms("func (s *S) Do() {}\ntype S struct {}\n", "go").iter().map(|s| s.3.clone()).collect::<Vec<_>>(), vec!["Do", "S"]);
    }

    #[test]
    fn finds_current_symbol() {
        let lines: Vec<String> = "fn a() {\n}\nfn b() {\n}\n".lines().map(String::from).collect();
        let s = compute(&lines, "rust");
        assert_eq!(current(&s, 0), Some(0));
        assert_eq!(current(&s, 3), Some(1));
    }

    #[test]
    fn arranged_like_tagbar() {
        let lines: Vec<String> = "fn zeta() {}\nstruct B;\nimpl B {\n    fn two() {}\n    fn one() {}\n}\nfn alpha() {}\n".lines().map(String::from).collect();
        let rows = arrange(compute(&lines, "rust"), "rust");
        let shown: Vec<(usize, &str)> = rows.iter().map(|s| (s.depth, s.name.as_str())).collect();
        assert_eq!(shown, vec![(0, "B"), (1, "one"), (1, "two"), (0, "functions"), (1, "alpha"), (1, "zeta"), (0, "structs"), (1, "B")]);
        assert_eq!(current(&rows, 4).map(|i| rows[i].name.as_str()), Some("one"));
        assert_eq!(current(&rows, 0).map(|i| rows[i].name.as_str()), Some("zeta"));
    }
}
