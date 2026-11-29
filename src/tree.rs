//! The file tree: which folders are open, the flattened rows on screen, and
//! file operations on the selected entry.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub depth: usize,
    pub open: bool,
}

#[derive(Debug, Default)]
pub struct Tree {
    pub root: PathBuf,
    pub rows: Vec<Row>,
    pub sel: usize,
    pub scroll: usize,
    /// Selection the view last scrolled to; a change means "bring it into view".
    pub seen_sel: usize,
    pub show_hidden: bool,
    pub never_show: Vec<String>,
    /// A file waiting to be pasted, and whether it is being moved.
    pub clip: Option<(PathBuf, bool)>,
    expanded: HashSet<PathBuf>,
}

fn list(dir: &Path, show_hidden: bool, never: &[String]) -> Vec<(PathBuf, String, bool)> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<(PathBuf, String, bool)> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if never.contains(&name) || (!show_hidden && name.starts_with('.')) {
                return None;
            }
            let path = e.path();
            let is_dir = path.is_dir();
            Some((path, name, is_dir))
        })
        .collect();
    v.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));
    v
}

impl Tree {
    pub fn new(root: PathBuf, show_hidden: bool, never_show: Vec<String>) -> Self {
        let mut t = Self { root, show_hidden, never_show, ..Default::default() };
        t.rebuild();
        t
    }

    pub fn set_root(&mut self, root: PathBuf) {
        self.root = root;
        self.sel = 0;
        self.scroll = 0;
        self.rebuild();
    }

    /// Re-read the open folders, keeping the selection on the same path.
    pub fn rebuild(&mut self) {
        let keep = self.selected().map(|r| r.path.clone());
        let mut rows = Vec::new();
        self.walk(&self.root.clone(), 0, &mut rows);
        self.rows = rows;
        if let Some(p) = keep
            && let Some(i) = self.rows.iter().position(|r| r.path == p)
        {
            self.sel = i;
        }
        self.sel = self.sel.min(self.rows.len().saturating_sub(1));
    }

    fn walk(&self, dir: &Path, depth: usize, out: &mut Vec<Row>) {
        if out.len() > 20_000 {
            return;
        }
        for (path, name, is_dir) in list(dir, self.show_hidden, &self.never_show) {
            let open = is_dir && self.expanded.contains(&path);
            out.push(Row { path: path.clone(), name, is_dir, depth, open });
            if open {
                self.walk(&path, depth + 1, out);
            }
        }
    }

    pub fn selected(&self) -> Option<&Row> {
        self.rows.get(self.sel)
    }

    pub fn step(&mut self, delta: isize) {
        if self.rows.is_empty() {
            return;
        }
        self.sel = (self.sel as isize + delta).clamp(0, self.rows.len() as isize - 1) as usize;
    }

    /// Scroll the view without moving the selection.
    pub fn scroll_by(&mut self, delta: isize, height: usize) {
        let max = self.rows.len().saturating_sub(height);
        self.scroll = (self.scroll as isize + delta).clamp(0, max as isize) as usize;
    }

    /// Scroll so the selection is on screen, if it moved since the last frame.
    pub fn follow(&mut self, height: usize) {
        if self.seen_sel != self.sel || self.scroll + height > self.rows.len().max(height) {
            if self.sel < self.scroll {
                self.scroll = self.sel;
            } else if height > 0 && self.sel >= self.scroll + height {
                self.scroll = self.sel + 1 - height;
            }
            self.seen_sel = self.sel;
        }
        self.scroll = self.scroll.min(self.rows.len().saturating_sub(height));
    }

    pub fn toggle(&mut self, path: &Path) {
        if !self.expanded.remove(path) {
            self.expanded.insert(path.to_path_buf());
        }
        self.rebuild();
    }

    /// Collapse the selected folder, or move to the parent of a file.
    pub fn collapse(&mut self) {
        let Some(row) = self.selected().cloned() else { return };
        if row.is_dir && row.open {
            self.toggle(&row.path);
        } else if let Some(parent) = row.path.parent()
            && let Some(i) = self.rows.iter().position(|r| r.path == parent)
        {
            self.sel = i;
        }
    }

    pub fn collapse_all(&mut self) {
        self.expanded.clear();
        self.rebuild();
    }

    /// Open the folders leading to `path` and select it.
    pub fn reveal(&mut self, path: &Path) -> bool {
        let Ok(rel) = path.strip_prefix(&self.root) else { return false };
        let mut cur = self.root.clone();
        let parts: Vec<_> = rel.components().collect();
        for part in parts.iter().take(parts.len().saturating_sub(1)) {
            cur.push(part);
            self.expanded.insert(cur.clone());
        }
        self.rebuild();
        match self.rows.iter().position(|r| r.path == path) {
            Some(i) => {
                self.sel = i;
                true
            }
            None => false,
        }
    }

    /// The folder new entries go into: the selected folder, or the selected file's parent.
    pub fn target_dir(&self) -> PathBuf {
        match self.selected() {
            Some(r) if r.is_dir => r.path.clone(),
            Some(r) => r.path.parent().map(Path::to_path_buf).unwrap_or_else(|| self.root.clone()),
            None => self.root.clone(),
        }
    }

    pub fn create(&mut self, name: &str, dir: bool) -> io::Result<PathBuf> {
        let base = self.target_dir();
        let path = base.join(name.trim_end_matches('/'));
        if path.exists() {
            return Err(io::Error::other(format!("{} already exists", path.display())));
        }
        if dir || name.ends_with('/') {
            std::fs::create_dir_all(&path)?;
        } else {
            if let Some(p) = path.parent() {
                std::fs::create_dir_all(p)?;
            }
            std::fs::write(&path, "")?;
        }
        self.expanded.insert(base);
        self.reveal(&path);
        Ok(path)
    }

    pub fn rename(&mut self, from: &Path, name: &str) -> io::Result<PathBuf> {
        let to = from.parent().unwrap_or(&self.root).join(name);
        if to.exists() {
            return Err(io::Error::other(format!("{} already exists", to.display())));
        }
        std::fs::rename(from, &to)?;
        self.rebuild();
        self.reveal(&to);
        Ok(to)
    }

    /// Paste the cut or copied entry into the target folder.
    pub fn paste(&mut self) -> io::Result<Option<(PathBuf, PathBuf, bool)>> {
        let Some((src, cut)) = self.clip.clone() else { return Ok(None) };
        let dir = self.target_dir();
        let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut dst = dir.join(&name);
        let mut n = 1;
        while dst.exists() {
            if cut && dst == src {
                return Ok(None);
            }
            let (stem, ext) = match name.rsplit_once('.') {
                Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
                _ => (name.clone(), String::new()),
            };
            dst = dir.join(format!("{stem} copy{}{ext}", if n > 1 { format!(" {n}") } else { String::new() }));
            n += 1;
        }
        if cut {
            std::fs::rename(&src, &dst)?;
            self.clip = None;
        } else {
            copy_all(&src, &dst)?;
        }
        self.expanded.insert(dir);
        self.reveal(&dst);
        Ok(Some((src, dst, cut)))
    }
}

fn copy_all(src: &Path, dst: &Path) -> io::Result<()> {
    if src.is_dir() {
        std::fs::create_dir_all(dst)?;
        for e in std::fs::read_dir(src)?.flatten() {
            copy_all(&e.path(), &dst.join(e.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(src, dst).map(|_| ())
    }
}

/// Move to the trash if `gio` is around, otherwise delete for good.
pub fn remove(path: &Path) -> io::Result<()> {
    let trashed = std::process::Command::new("gio")
        .arg("trash")
        .arg(path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if trashed {
        Ok(())
    } else if path.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
}

pub fn has_trash() -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("gio").is_file()))
}

/// A Nerd Font icon for a file name.
pub fn icon(name: &str, is_dir: bool, open: bool) -> &'static str {
    if is_dir {
        return if open { "\u{f07c}" } else { "\u{f07b}" };
    }
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "rs" => "\u{e7a8}",
        "py" => "\u{e73c}",
        "md" | "markdown" => "\u{e73e}",
        "lua" => "\u{e620}",
        "js" | "mjs" | "ts" | "tsx" | "jsx" => "\u{e74e}",
        "json" | "jsonc" => "\u{e60b}",
        "toml" | "yaml" | "yml" | "ini" | "conf" | "cfg" | "kdl" => "\u{e615}",
        "sh" | "bash" | "fish" | "zsh" => "\u{f489}",
        "html" | "htm" | "xml" | "svg" => "\u{e736}",
        "css" | "scss" => "\u{e749}",
        "c" | "h" | "cpp" | "hpp" | "cc" => "\u{e61e}",
        "go" => "\u{e627}",
        "lock" => "\u{f023}",
        "png" | "jpg" | "jpeg" | "gif" | "webp" => "\u{f1c5}",
        "txt" | "log" => "\u{f0f6}",
        _ if name.starts_with(".git") => "\u{e702}",
        _ => "\u{f15b}",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("natvim-tree-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("src/deep")).unwrap();
        std::fs::write(d.join("src/main.rs"), "").unwrap();
        std::fs::write(d.join("src/deep/x.rs"), "").unwrap();
        std::fs::write(d.join("README.md"), "").unwrap();
        std::fs::write(d.join(".hidden"), "").unwrap();
        d
    }

    fn names(t: &Tree) -> Vec<&str> {
        t.rows.iter().map(|r| r.name.as_str()).collect()
    }

    #[test]
    fn lists_folders_first_and_hides_dotfiles() {
        let d = scratch("list");
        let mut t = Tree::new(d.clone(), false, vec![]);
        assert_eq!(names(&t), vec!["src", "README.md"]);
        t.toggle(&d.join("src"));
        assert_eq!(names(&t), vec!["src", "deep", "main.rs", "README.md"]);
        assert_eq!(t.rows[1].depth, 1);
        t.show_hidden = true;
        t.rebuild();
        assert!(names(&t).contains(&".hidden"));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn reveal_and_file_operations() {
        let d = scratch("ops");
        let mut t = Tree::new(d.clone(), false, vec![]);
        assert!(t.reveal(&d.join("src/deep/x.rs")));
        assert_eq!(t.selected().unwrap().name, "x.rs");
        let made = t.create("new.txt", false).unwrap();
        assert_eq!(made, d.join("src/deep/new.txt"));
        assert!(t.create("new.txt", false).is_err());
        let renamed = t.rename(&made, "old.txt").unwrap();
        assert_eq!(t.selected().unwrap().path, renamed);
        t.clip = Some((renamed.clone(), false));
        let (_, dst, _) = t.paste().unwrap().unwrap();
        assert_eq!(dst, d.join("src/deep/old copy.txt"));
        t.clip = Some((dst.clone(), true));
        t.sel = t.rows.iter().position(|r| r.name == "README.md").unwrap();
        let (_, moved, cut) = t.paste().unwrap().unwrap();
        assert!(cut && moved == d.join("old copy.txt") && !dst.exists());
        t.collapse_all();
        assert_eq!(t.rows.len(), 3);
        let _ = std::fs::remove_dir_all(d);
    }
}
