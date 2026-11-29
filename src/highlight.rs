//! Syntax highlighting with syntect grammars. Lines are parsed top-down and
//! the parser state at the start of every line is kept, so an edit only
//! re-parses from the edited line to the bottom of the screen.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use ropey::Rope;
use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};

use crate::theme::Kind;

const MAX_BYTES: usize = 3_000_000;
const MAX_LINE: usize = 3000;

pub struct Syntaxes {
    set: SyntaxSet,
    rules: Vec<(Scope, Kind)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: u32,
    pub end: u32,
    pub kind: Kind,
}

#[derive(Default)]
pub struct HlCache {
    pub syntax: Option<usize>,
    states: Vec<(ParseState, ScopeStack)>,
    spans: Vec<Vec<Span>>,
    memo: HashMap<Scope, Option<Kind>>,
}

impl Syntaxes {
    pub fn load() -> Self {
        let set = two_face::syntax::extra_newlines();
        // First matching prefix wins, so longer prefixes come first.
        let table: &[(&str, Kind)] = &[
            ("comment", Kind::Comment),
            ("string", Kind::String),
            ("constant.character.escape", Kind::Special),
            ("constant.numeric", Kind::Number),
            ("constant.language", Kind::Constant),
            ("constant", Kind::Number),
            ("keyword.control.import", Kind::Preproc),
            ("keyword.import", Kind::Preproc),
            ("meta.preprocessor", Kind::Preproc),
            ("keyword.operator", Kind::Type),
            ("keyword", Kind::Keyword),
            ("storage", Kind::Keyword),
            ("entity.name.function", Kind::Function),
            ("entity.name.macro", Kind::Function),
            ("support.function", Kind::Function),
            ("support.macro", Kind::Function),
            ("variable.function", Kind::Function),
            ("entity.name.tag", Kind::Tag),
            ("entity.name.section", Kind::Heading),
            ("entity.name", Kind::Type),
            ("entity.other.inherited-class", Kind::Type),
            ("entity.other.attribute-name", Kind::Type),
            ("support.type", Kind::Type),
            ("support.class", Kind::Type),
            ("variable.language", Kind::Constant),
            ("markup.heading", Kind::Heading),
            ("markup.bold", Kind::Bold),
            ("markup.italic", Kind::Italic),
            ("markup.raw", Kind::Raw),
            ("markup.underline.link", Kind::Link),
            ("markup.quote", Kind::Comment),
            ("markup.inserted", Kind::String),
            ("markup.deleted", Kind::Special),
            ("meta.diff.header", Kind::Preproc),
            ("meta.diff.range", Kind::Function),
            ("punctuation.definition.list", Kind::Special),
            ("punctuation", Kind::Punct),
        ];
        let rules = table.iter().filter_map(|(s, k)| Scope::new(s).ok().map(|sc| (sc, *k))).collect();
        Self { set, rules }
    }

    fn find(&self, path: Option<&Path>, first_line: &str) -> &SyntaxReference {
        let name = path.and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let ext = path.and_then(|p| p.extension()).map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        let by_token = |t: &str| self.set.find_syntax_by_token(t);
        let special = match name.as_str() {
            "PKGBUILD" | ".bashrc" | ".bash_profile" | ".profile" | ".SRCINFO" => by_token("sh"),
            "Cargo.lock" => by_token("toml"),
            "COMMIT_EDITMSG" => self.set.find_syntax_by_name("Git Commit"),
            _ => None,
        };
        special
            .or_else(|| self.set.find_syntax_by_extension(&name))
            .or_else(|| self.set.find_syntax_by_extension(&ext))
            .or_else(|| match ext.as_str() {
                "conf" | "cfg" | "desktop" | "service" => by_token("ini"),
                "jsonc" => by_token("json"),
                _ => None,
            })
            .or_else(|| self.set.find_syntax_by_first_line(first_line))
            .unwrap_or_else(|| self.set.find_syntax_plain_text())
    }

    /// Pick a grammar; returns its index and a short file-type name.
    pub fn detect(&self, path: Option<&Path>, first_line: &str) -> (Option<usize>, String) {
        let syn = self.find(path, first_line);
        let name = syn.name.to_lowercase().replace(' ', "");
        let ft = match name.as_str() {
            "plaintext" => "text".to_string(),
            "bourneagainshell(bash)" => "sh".to_string(),
            "javascript(babel)" => "javascript".to_string(),
            _ => name,
        };
        let idx = self.set.syntaxes().iter().position(|s| std::ptr::eq(s, syn));
        (if ft == "text" { None } else { idx }, ft)
    }

    /// Grammar for a name or extension typed by the user (`:set ft=rust`).
    pub fn by_token(&self, token: &str) -> Option<(Option<usize>, String)> {
        if matches!(token, "text" | "txt" | "none") {
            return Some((None, "text".into()));
        }
        let syn = self.set.find_syntax_by_token(token)?;
        let idx = self.set.syntaxes().iter().position(|s| std::ptr::eq(s, syn));
        let ft = self.detect(Some(Path::new(&format!("x.{token}"))), "").1;
        Some((idx, if ft == "text" { syn.name.to_lowercase().replace(' ', "") } else { ft }))
    }

    fn kind_of(&self, memo: &mut HashMap<Scope, Option<Kind>>, stack: &ScopeStack) -> Kind {
        let mut cur = Kind::Text;
        for sc in stack.as_slice() {
            let k = *memo.entry(*sc).or_insert_with(|| self.rules.iter().find(|(p, _)| p.is_prefix_of(*sc)).map(|(_, k)| *k));
            let Some(k) = k else { continue };
            cur = match (cur, k) {
                (Kind::Comment, _) => Kind::Comment,
                (Kind::String, Kind::Special) => Kind::Special,
                (Kind::String, _) => Kind::String,
                (Kind::Heading | Kind::Raw | Kind::Link, Kind::Punct) => cur,
                (Kind::Text, k) => k,
                (c, Kind::Punct) => c,
                (_, k) => k,
            };
        }
        cur
    }
}

impl HlCache {
    pub fn set_syntax(&mut self, syntax: Option<usize>) {
        self.syntax = syntax;
        self.states.clear();
        self.spans.clear();
    }

    /// Text from `line` on changed: everything parsed below it is stale.
    pub fn invalidate(&mut self, line: usize) {
        self.states.truncate(line + 1);
        self.spans.truncate(line);
    }

    pub fn spans(&self, line: usize) -> &[Span] {
        self.spans.get(line).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn kind_at(&self, line: usize, col: usize) -> Kind {
        self.spans(line).iter().find(|s| (s.start as usize) <= col && col < s.end as usize).map(|s| s.kind).unwrap_or(Kind::Text)
    }

    /// Parse until line `upto` is covered or `budget` runs out. Returns
    /// whether everything up to `upto` is now highlighted.
    pub fn ensure(&mut self, syn: &Syntaxes, rope: &Rope, upto: usize, budget: Duration) -> bool {
        let Some(idx) = self.syntax else { return true };
        if rope.len_bytes() > MAX_BYTES {
            return true;
        }
        let upto = upto.min(rope.len_lines().saturating_sub(1));
        if self.spans.len() > upto {
            return true;
        }
        let Some(syntax) = syn.set.syntaxes().get(idx) else { return true };
        if self.states.is_empty() {
            self.states.push((ParseState::new(syntax), ScopeStack::new()));
        }
        let started = Instant::now();
        while self.spans.len() <= upto {
            let line_no = self.spans.len();
            let (mut state, mut stack) = self.states[line_no].clone();
            let mut text: String = rope.line(line_no).chunks().collect();
            if !text.ends_with('\n') {
                text.push('\n');
            }
            let mut out = Vec::new();
            if text.len() <= MAX_LINE
                && let Ok(ops) = state.parse_line(&text, &syn.set)
            {
                let mut at = 0usize;
                let mut col = 0u32;
                let push = |from: usize, to: usize, col: &mut u32, kind: Kind, out: &mut Vec<Span>| {
                    let n = text[from..to].chars().count() as u32;
                    if n > 0 && kind != Kind::Text {
                        match out.last_mut() {
                            Some(last) if last.kind == kind && last.end == *col => last.end += n,
                            _ => out.push(Span { start: *col, end: *col + n, kind }),
                        }
                    }
                    *col += n;
                };
                for (pos, op) in ops {
                    let pos = pos.min(text.len());
                    if pos > at {
                        let kind = syn.kind_of(&mut self.memo, &stack);
                        push(at, pos, &mut col, kind, &mut out);
                        at = pos;
                    }
                    let _ = stack.apply(&op);
                }
                if at < text.len() {
                    let kind = syn.kind_of(&mut self.memo, &stack);
                    push(at, text.len(), &mut col, kind, &mut out);
                }
            }
            self.spans.push(out);
            self.states.truncate(line_no + 1);
            self.states.push((state, stack));
            if started.elapsed() > budget {
                break;
            }
        }
        self.spans.len() > upto
    }
}

/// Line-comment marker (and closing marker, if the language needs one).
pub fn comment_marks(filetype: &str) -> (&'static str, &'static str) {
    match filetype {
        "rust" | "c" | "c++" | "javascript" | "typescript" | "typescriptreact" | "go" | "java" | "kotlin" | "swift" | "json" | "scss" | "php" | "c#" | "dart" | "zig" | "kdl" => ("//", ""),
        "lua" | "sql" | "haskell" | "ada" => ("--", ""),
        "html" | "xml" | "markdown" | "svg" => ("<!--", "-->"),
        "css" => ("/*", "*/"),
        "viml" | "vimscript" => ("\"", ""),
        "latex" | "tex" | "erlang" => ("%", ""),
        "lisp" | "clojure" | "scheme" => (";", ""),
        _ => ("#", ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &str, name: &str) -> Vec<Vec<Span>> {
        let syn = Syntaxes::load();
        let rope = Rope::from_str(src);
        let mut hl = HlCache::default();
        let (idx, _) = syn.detect(Some(Path::new(name)), "");
        hl.set_syntax(idx);
        assert!(hl.ensure(&syn, &rope, usize::MAX, Duration::from_secs(5)));
        hl.spans.clone()
    }

    #[test]
    fn rust_tokens() {
        let s = kinds("// hi\nfn main() { let x = \"a\\n\"; }", "a.rs");
        assert_eq!(s[0], vec![Span { start: 0, end: 6, kind: Kind::Comment }]);
        assert!(s[1].iter().any(|sp| sp.kind == Kind::Keyword && sp.start == 0));
        assert!(s[1].iter().any(|sp| sp.kind == Kind::Function));
        assert!(s[1].iter().any(|sp| sp.kind == Kind::String));
        assert!(s[1].iter().any(|sp| sp.kind == Kind::Special));
    }

    #[test]
    fn detects_common_types() {
        let syn = Syntaxes::load();
        for (file, ft) in [("a.rs", "rust"), ("a.md", "markdown"), ("a.toml", "toml"), ("a.lua", "lua"), ("a.py", "python"), ("a.fish", "fish"), ("PKGBUILD", "sh"), ("a.txt", "text"), ("a.json", "json"), ("a.ts", "typescript"), ("Dockerfile", "dockerfile")] {
            assert_eq!(syn.detect(Some(Path::new(file)), "").1, ft, "{file}");
        }
        assert_eq!(syn.detect(None, "#!/bin/bash").1, "sh");
    }

    #[test]
    fn invalidation_reparses_only_below() {
        let syn = Syntaxes::load();
        let mut rope = Rope::from_str("let a = 1;\nlet b = 2;\nlet c = 3;");
        let mut hl = HlCache::default();
        hl.set_syntax(syn.detect(Some(Path::new("a.rs")), "").0);
        hl.ensure(&syn, &rope, 2, Duration::from_secs(5));
        let first = hl.spans(0).to_vec();
        rope.insert(rope.line_to_char(1), "// ");
        hl.invalidate(1);
        assert_eq!(hl.spans.len(), 1);
        hl.ensure(&syn, &rope, 2, Duration::from_secs(5));
        assert_eq!(hl.spans(0), first);
        assert_eq!(hl.spans(1)[0].kind, Kind::Comment);
    }
}
