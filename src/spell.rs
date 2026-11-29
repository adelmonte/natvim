//! Spell checking from a hunspell dictionary. The affix rules are expanded
//! into a plain word set once, so checking a word is a single lookup.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Default)]
pub struct Dict {
    words: HashSet<String>,
    pub personal: PathBuf,
}

struct Rule {
    strip: String,
    add: String,
    cond: Vec<(bool, Vec<char>)>,
}

struct Affix {
    suffix: bool,
    cross: bool,
    rules: Vec<Rule>,
}

fn parse_cond(s: &str) -> Vec<(bool, Vec<char>)> {
    let mut out = Vec::new();
    let cs: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        match cs[i] {
            '.' => out.push((true, Vec::new())),
            '[' => {
                let end = cs[i..].iter().position(|c| *c == ']').map(|p| p + i).unwrap_or(cs.len() - 1);
                let neg = cs.get(i + 1) == Some(&'^');
                let set = cs[i + 1 + usize::from(neg)..end].to_vec();
                out.push((neg, set));
                i = end;
            }
            c => out.push((false, vec![c])),
        }
        i += 1;
    }
    out
}

fn cond_ok(cond: &[(bool, Vec<char>)], word: &[char], suffix: bool) -> bool {
    if cond.len() > word.len() {
        return false;
    }
    let part = if suffix { &word[word.len() - cond.len()..] } else { &word[..cond.len()] };
    cond.iter().zip(part).all(|((neg, set), c)| set.contains(c) != *neg)
}

fn parse_aff(text: &str) -> HashMap<char, Affix> {
    let mut map: HashMap<char, Affix> = HashMap::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 4 || (f[0] != "SFX" && f[0] != "PFX") {
            continue;
        }
        let Some(flag) = f[1].chars().next() else { continue };
        if f.len() == 4 && f[3].parse::<usize>().is_ok() {
            map.insert(flag, Affix { suffix: f[0] == "SFX", cross: f[2] == "Y", rules: Vec::new() });
        } else if let Some(a) = map.get_mut(&flag) {
            let strip = if f[2] == "0" { String::new() } else { f[2].to_string() };
            let add = f[3].split('/').next().unwrap_or("");
            let add = if add == "0" { String::new() } else { add.to_string() };
            let cond = f.get(4).map(|c| parse_cond(c)).unwrap_or_default();
            a.rules.push(Rule { strip, add, cond });
        }
    }
    map
}

fn apply(word: &str, a: &Affix, out: &mut Vec<String>) {
    let cs: Vec<char> = word.chars().collect();
    for r in &a.rules {
        if !cond_ok(&r.cond, &cs, a.suffix) {
            continue;
        }
        if a.suffix {
            if let Some(stem) = word.strip_suffix(r.strip.as_str()) {
                out.push(format!("{stem}{}", r.add));
            }
        } else if let Some(stem) = word.strip_prefix(r.strip.as_str()) {
            out.push(format!("{}{stem}", r.add));
        }
    }
}

impl Dict {
    /// Build the word set from hunspell `.dic` and `.aff` text.
    pub fn build(dic: &str, aff: &str) -> Self {
        let affixes = parse_aff(aff);
        let mut words = HashSet::new();
        for line in dic.lines().skip(1) {
            let line = line.split('\t').next().unwrap_or(line);
            let (word, flags) = line.split_once('/').unwrap_or((line, ""));
            let word = word.trim();
            if word.is_empty() {
                continue;
            }
            let mut forms = vec![word.to_string()];
            let mut sfx = Vec::new();
            let mut pfx = Vec::new();
            for f in flags.chars() {
                let Some(a) = affixes.get(&f) else { continue };
                if a.suffix {
                    apply(word, a, &mut sfx);
                } else {
                    apply(word, a, &mut pfx);
                    if a.cross {
                        for g in flags.chars() {
                            if let Some(s) = affixes.get(&g).filter(|s| s.suffix && s.cross) {
                                let mut with = Vec::new();
                                apply(word, s, &mut with);
                                for w in with {
                                    apply(&w, a, &mut pfx);
                                }
                            }
                        }
                    }
                }
            }
            forms.append(&mut sfx);
            forms.append(&mut pfx);
            words.extend(forms);
        }
        Self { words, personal: PathBuf::new() }
    }

    /// Find and load a dictionary. `named` is a path without extension, or empty.
    pub fn load(named: &str, personal: PathBuf) -> Option<Self> {
        let bases: Vec<PathBuf> = if named.is_empty() {
            ["/usr/share/hunspell/en_US", "/usr/share/myspell/dicts/en_US", "/usr/share/hunspell/en_GB", "/usr/share/myspell/en_US"].iter().map(PathBuf::from).collect()
        } else {
            vec![PathBuf::from(named)]
        };
        let base = bases.into_iter().find(|b| b.with_extension("dic").is_file())?;
        let read = |ext: &str| std::fs::read(base.with_extension(ext)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        let mut d = Self::build(&read("dic"), &read("aff"));
        if let Ok(own) = std::fs::read_to_string(&personal) {
            d.words.extend(own.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()));
        }
        d.personal = personal;
        Some(d)
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    pub fn ok(&self, word: &str) -> bool {
        if self.words.contains(word) {
            return true;
        }
        let lower = word.to_lowercase();
        if self.words.contains(&lower) {
            return true;
        }
        // "Hello" at the start of a sentence, "HELLO" in a heading.
        let mut cs = lower.chars();
        let title: String = cs.next().map(|c| c.to_uppercase().chain(cs).collect()).unwrap_or_default();
        if self.words.contains(&title) {
            return true;
        }
        match word.strip_suffix("'s") {
            Some(stem) if !stem.is_empty() => self.ok(stem),
            _ => false,
        }
    }

    pub fn add(&mut self, word: &str) {
        if self.words.insert(word.to_string())
            && !self.personal.as_os_str().is_empty()
        {
            if let Some(dir) = self.personal.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let mut all = std::fs::read_to_string(&self.personal).unwrap_or_default();
            all.push_str(word);
            all.push('\n');
            let _ = std::fs::write(&self.personal, all);
        }
    }

    /// Up to `max` corrections, closest first.
    pub fn suggest(&self, word: &str, max: usize) -> Vec<String> {
        let lower = word.to_lowercase();
        let capital = word.chars().next().is_some_and(char::is_uppercase);
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        let mut take = |cands: &[String], out: &mut Vec<String>| {
            for c in cands {
                if out.len() >= max {
                    return;
                }
                let found = if self.words.contains(c) {
                    Some(c.clone())
                } else {
                    let mut cs = c.chars();
                    let t: String = cs.next().map(|f| f.to_uppercase().chain(cs).collect()).unwrap_or_default();
                    self.words.contains(&t).then_some(t)
                };
                if let Some(mut w) = found
                    && seen.insert(w.to_lowercase())
                {
                    if capital {
                        let mut cs = w.chars();
                        w = cs.next().map(|f| f.to_uppercase().chain(cs).collect()).unwrap_or_default();
                    }
                    out.push(w);
                }
            }
        };
        let first = edits(&lower);
        take(&first, &mut out);
        if out.len() < max && lower.chars().count() <= 12 {
            for e in first.iter().take(400) {
                if out.len() >= max {
                    break;
                }
                take(&edits(e), &mut out);
            }
        }
        out
    }
}

/// Every string one edit away: transpositions and replacements first, since
/// those are the commonest typos, then deletions and insertions.
fn edits(word: &str) -> Vec<String> {
    const LETTERS: &str = "abcdefghijklmnopqrstuvwxyz'";
    let cs: Vec<char> = word.chars().collect();
    let mut out = Vec::new();
    let join = |a: &[char], mid: &[char], b: &[char]| a.iter().chain(mid).chain(b).collect::<String>();
    for i in 0..cs.len().saturating_sub(1) {
        out.push(join(&cs[..i], &[cs[i + 1], cs[i]], &cs[i + 2..]));
    }
    for i in 0..cs.len() {
        for l in LETTERS.chars() {
            if l != cs[i] {
                out.push(join(&cs[..i], &[l], &cs[i + 1..]));
            }
        }
    }
    for i in 0..cs.len() {
        out.push(join(&cs[..i], &[], &cs[i + 1..]));
    }
    for i in 0..=cs.len() {
        for l in LETTERS.chars() {
            out.push(join(&cs[..i], &[l], &cs[i..]));
        }
    }
    out
}

/// Words worth checking in a line, as (start col, end col, word). Skips
/// anything with digits, underscores or inner capitals, which is code.
pub fn words(line: &str) -> Vec<(usize, usize, String)> {
    let cs: Vec<char> = line.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let wordish = |c: char| c.is_alphanumeric() || c == '_' || c == '\'' || c == '’';
    while i < cs.len() {
        if !wordish(cs[i]) {
            i += 1;
            continue;
        }
        let s = i;
        while i < cs.len() && wordish(cs[i]) {
            i += 1;
        }
        let mut e = i;
        let mut st = s;
        while st < e && matches!(cs[st], '\'' | '’') {
            st += 1;
        }
        while e > st && matches!(cs[e - 1], '\'' | '’') {
            e -= 1;
        }
        let w: String = cs[st..e].iter().map(|c| if *c == '’' { '\'' } else { *c }).collect();
        let plain = w.chars().all(|c| c.is_alphabetic() || c == '\'');
        let inner_caps = w.chars().skip(1).any(char::is_uppercase) && !w.chars().all(|c| c.is_uppercase() || c == '\'');
        let path_like = (st > 0 && matches!(cs[st - 1], '/' | '.' | '@' | '\\' | '-' | '#' | ':')) || matches!(cs.get(e), Some('/' | '@' | '(' | '='));
        if e - st >= 2 && plain && !inner_caps && !path_like && w.is_ascii() {
            out.push((st, e, w));
        }
    }
    out
}

pub fn personal_path(config_dir: &Path) -> PathBuf {
    config_dir.join("words")
}

#[cfg(test)]
mod tests {
    use super::*;

    const AFF: &str = "SFX S Y 4\nSFX S y ies [^aeiou]y\nSFX S 0 s [aeiou]y\nSFX S 0 es [sxzh]\nSFX S 0 s [^sxzhy]\nSFX D Y 2\nSFX D 0 d e\nSFX D 0 ed [^ey]\nPFX U Y 1\nPFX U 0 un .\nSFX G Y 2\nSFX G e ing e\nSFX G 0 ing [^e]\n";
    const DIC: &str = "6\nwalk/SDG\nparty/S\nbox/S\nhappy/U\nmake/SG\nEnglish\n";

    fn dict() -> Dict {
        Dict::build(DIC, AFF)
    }

    #[test]
    fn expands_affixes() {
        let d = dict();
        for w in ["walk", "walks", "walked", "walking", "parties", "boxes", "unhappy", "making", "makes", "Walk", "WALKED", "English", "party's"] {
            assert!(d.ok(w), "{w}");
        }
        for w in ["walkes", "partys", "english2", "makeing", "wlak"] {
            assert!(!d.ok(w), "{w}");
        }
    }

    #[test]
    fn suggests_close_words() {
        let d = dict();
        assert_eq!(d.suggest("wlak", 5)[0], "walk");
        assert_eq!(d.suggest("Hapy", 5)[0], "Happy");
        assert!(d.suggest("boxs", 5).contains(&"box".to_string()));
        assert!(d.suggest("englsh", 5).contains(&"English".to_string()));
    }

    #[test]
    fn picks_prose_words_only() {
        let w: Vec<String> = words("The quick's fooBar x_y v2 /usr/bin don't HTTP end. call(x) a@b.c").into_iter().map(|w| w.2).collect();
        assert_eq!(w, vec!["The", "quick's", "don't", "HTTP", "end"]);
        assert_eq!(words("  hello")[0].0, 2);
    }

    #[test]
    fn loads_the_system_dictionary_if_present() {
        if let Some(d) = Dict::load("", PathBuf::new()) {
            assert!(d.ok("editor") && d.ok("walked") && d.ok("Tuesday") && !d.ok("teh"));
            assert_eq!(d.suggest("teh", 3)[0], "the");
        }
    }
}
