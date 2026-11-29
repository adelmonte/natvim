//! Git, by asking the `git` binary: branch, file status for the tree, and
//! the index copy of a file to diff the buffer against for gutter signs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::buffer::Sign;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Repo {
    pub root: PathBuf,
    pub branch: String,
    /// Status letter per path: M modified, A added, ? untracked, D deleted, U conflict.
    pub status: HashMap<PathBuf, char>,
}

fn git(dir: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let out = Command::new("git").arg("-C").arg(dir).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then_some(out.stdout)
}

pub fn parse_status(root: &Path, porcelain: &[u8]) -> HashMap<PathBuf, char> {
    let mut map = HashMap::new();
    let mut entries = porcelain.split(|b| *b == 0);
    while let Some(e) = entries.next() {
        if e.len() < 4 {
            continue;
        }
        let (x, y) = (e[0] as char, e[1] as char);
        let path = root.join(String::from_utf8_lossy(&e[3..]).as_ref());
        if x == 'R' || x == 'C' {
            entries.next();
        }
        let letter = match (x, y) {
            ('?', _) => '?',
            ('U', _) | (_, 'U') | ('A', 'A') | ('D', 'D') => 'U',
            ('A', _) => 'A',
            (_, 'D') | ('D', _) => 'D',
            _ => 'M',
        };
        // Folders take the status of what is inside them.
        let mut dir = path.parent();
        while let Some(d) = dir {
            if d == root || !d.starts_with(root) {
                break;
            }
            let cur = map.entry(d.to_path_buf()).or_insert(letter);
            if letter == 'U' || *cur == '?' {
                *cur = letter;
            }
            dir = d.parent();
        }
        map.insert(path, letter);
    }
    map
}

/// Everything the UI shows about the repository containing `dir`.
pub fn load(dir: &Path) -> Option<Repo> {
    let top = git(dir, &["rev-parse", "--show-toplevel"])?;
    let root = PathBuf::from(String::from_utf8_lossy(&top).trim());
    let branch = git(&root, &["branch", "--show-current"]).map(|b| String::from_utf8_lossy(&b).trim().to_string()).unwrap_or_default();
    let branch = if branch.is_empty() {
        git(&root, &["rev-parse", "--short", "HEAD"]).map(|b| String::from_utf8_lossy(&b).trim().to_string()).unwrap_or_default()
    } else {
        branch
    };
    let status = git(&root, &["status", "--porcelain=v1", "-z"]).map(|s| parse_status(&root, &s)).unwrap_or_default();
    Some(Repo { root, branch, status })
}

/// The staged copy of `path`, or None if git does not track it.
pub fn index_text(path: &Path) -> Option<String> {
    let dir = path.parent()?;
    let name = path.file_name()?.to_string_lossy();
    let out = git(dir, &["show", &format!(":./{name}")])?;
    Some(String::from_utf8_lossy(&out).replace("\r\n", "\n"))
}

/// Length of the longest common subsequence table walk: classic O(ND) diff
/// over line slices, returning for each new line whether it is unchanged.
fn myers(a: &[&str], b: &[&str]) -> Option<Vec<(usize, usize)>> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    let max = (n + m) as usize;
    if max == 0 {
        return Some(Vec::new());
    }
    let limit = 2000.min(max);
    let off = limit as isize + 1;
    let mut v = vec![0isize; 2 * limit + 3];
    let mut trace: Vec<Vec<isize>> = Vec::new();
    for d in 0..=limit as isize {
        trace.push(v.clone());
        let mut k = -d;
        while k <= d {
            let mut x = if k == -d || (k != d && v[(k - 1 + off) as usize] < v[(k + 1 + off) as usize]) { v[(k + 1 + off) as usize] } else { v[(k - 1 + off) as usize] + 1 };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[(k + off) as usize] = x;
            if x >= n && y >= m {
                // Walk back through the saved rows collecting matched pairs.
                let mut pairs = Vec::new();
                let (mut x, mut y) = (n, m);
                for d in (0..=d).rev() {
                    let v = &trace[d as usize];
                    let k = x - y;
                    let pk = if k == -d || (k != d && v[(k - 1 + off) as usize] < v[(k + 1 + off) as usize]) { k + 1 } else { k - 1 };
                    let px = v[(pk + off) as usize];
                    let py = px - pk;
                    while x > px && y > py && x > 0 && y > 0 {
                        x -= 1;
                        y -= 1;
                        pairs.push((x as usize, y as usize));
                    }
                    if d > 0 {
                        x = px;
                        y = py;
                    }
                }
                pairs.reverse();
                return Some(pairs);
            }
            k += 2;
        }
    }
    None
}

/// Gutter signs for `new` compared with `old`, keyed by line of `new`.
pub fn signs(old: &str, new: &str) -> HashMap<usize, Sign> {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let pre = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suf = a[pre..].iter().rev().zip(b[pre..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (am, bm) = (&a[pre..a.len() - suf], &b[pre..b.len() - suf]);
    let mut out = HashMap::new();
    let hunk = |a0: usize, a1: usize, b0: usize, b1: usize, out: &mut HashMap<usize, Sign>| {
        let (removed, added) = (a1 - a0, b1 - b0);
        for i in 0..added {
            out.insert(pre + b0 + i, if i < removed { Sign::Changed } else { Sign::Added });
        }
        if removed > added {
            let at = (pre + b1).min(b.len().saturating_sub(1));
            out.entry(at).or_insert(Sign::Deleted);
        }
    };
    match myers(am, bm) {
        Some(pairs) => {
            let (mut ai, mut bi) = (0, 0);
            for (pa, pb) in pairs.into_iter().chain(std::iter::once((am.len(), bm.len()))) {
                if pa > ai || pb > bi {
                    hunk(ai, pa, bi, pb, &mut out);
                }
                ai = pa + 1;
                bi = pb + 1;
            }
        }
        None => hunk(0, am.len(), 0, bm.len(), &mut out),
    }
    out
}

/// First lines of each run of signs, for jumping between changes.
pub fn hunk_starts(signs: &HashMap<usize, Sign>) -> Vec<usize> {
    let mut lines: Vec<usize> = signs.keys().copied().collect();
    lines.sort_unstable();
    let mut out = Vec::new();
    let mut prev: Option<usize> = None;
    for l in lines {
        if prev != Some(l.wrapping_sub(1)) {
            out.push(l);
        }
        prev = Some(l);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(old: &str, new: &str) -> Vec<(usize, Sign)> {
        let mut v: Vec<_> = signs(old, new).into_iter().collect();
        v.sort_by_key(|x| x.0);
        v
    }

    #[test]
    fn diff_signs() {
        assert!(s("a\nb\nc\n", "a\nb\nc\n").is_empty());
        assert_eq!(s("a\nb\nc\n", "a\nX\nc\n"), vec![(1, Sign::Changed)]);
        assert_eq!(s("a\nc\n", "a\nb\nc\n"), vec![(1, Sign::Added)]);
        assert_eq!(s("a\nb\nc\n", "a\nc\n"), vec![(1, Sign::Deleted)]);
        assert_eq!(s("a\nb\nc\nd\ne\n", "a\nX\nc\nd\nY\nZ\n"), vec![(1, Sign::Changed), (4, Sign::Changed), (5, Sign::Added)]);
        assert_eq!(s("", "a\nb\n"), vec![(0, Sign::Added), (1, Sign::Added)]);
        assert_eq!(s("a\nb\n", "a\n"), vec![(0, Sign::Deleted)]);
        assert_eq!(s("1\n2\n3\n4\n5\n6\n", "1\nnew\n2\n3\n5\n6\nend\n"), vec![(1, Sign::Added), (4, Sign::Deleted), (6, Sign::Added)]);
    }

    #[test]
    fn hunks_group_adjacent_lines() {
        let m = signs("a\nb\nc\nd\ne\n", "X\nY\nc\nd\nZ\n");
        assert_eq!(hunk_starts(&m), vec![0, 4]);
    }

    #[test]
    fn status_letters_reach_parent_folders() {
        let root = Path::new("/r");
        let m = parse_status(root, b" M src/a.rs\0?? new/x\0A  b.txt\0R  to.rs\0from.rs\0");
        assert_eq!(m.get(Path::new("/r/src/a.rs")), Some(&'M'));
        assert_eq!(m.get(Path::new("/r/src")), Some(&'M'));
        assert_eq!(m.get(Path::new("/r/new/x")), Some(&'?'));
        assert_eq!(m.get(Path::new("/r/b.txt")), Some(&'A'));
        assert_eq!(m.get(Path::new("/r/to.rs")), Some(&'M'));
        assert!(!m.contains_key(Path::new("/r/from.rs")));
    }
}
