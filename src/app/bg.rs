//! Work done off the main thread: loading grammars and the dictionary,
//! asking git, walking the file tree and running ripgrep.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::{App, Overlay};
use crate::git::{self, Repo};
use crate::highlight::Syntaxes;
use crate::spell::{self, Dict};
use crate::ui::picker::Item;

pub enum Bg {
    Syntaxes(Arc<Syntaxes>),
    Files(u64, Vec<Item>),
    Done(u64, Option<String>),
    Repo(Option<Repo>),
    Base(PathBuf, Option<String>),
    Dict(Option<Box<Dict>>),
    Sudo(PathBuf, Result<(), String>),
    Date(String),
}

static GREP: Mutex<Option<Child>> = Mutex::new(None);

impl App {
    pub(super) fn start_background(&mut self) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Bg::Syntaxes(Arc::new(Syntaxes::load())));
        });
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            if let Ok(out) = Command::new("date").arg("+%A, %B %d, %Y").output() {
                let _ = tx.send(Bg::Date(String::from_utf8_lossy(&out.stdout).trim().to_string()));
            }
        });
        self.refresh_git();
    }

    pub fn refresh_git(&mut self) {
        if !self.live {
            return;
        }
        let dir = self.buf().and_then(|b| b.path.as_ref()).and_then(|p| p.parent()).map(Path::to_path_buf).unwrap_or_else(|| self.tree.root.clone());
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Bg::Repo(git::load(&dir)));
        });
    }

    /// Fetch the staged copy of a file, to diff the buffer against.
    pub fn request_base(&mut self, path: &Path) {
        if !self.live {
            return;
        }
        let (tx, path) = (self.tx.clone(), path.to_path_buf());
        std::thread::spawn(move || {
            let base = git::index_text(&path);
            let _ = tx.send(Bg::Base(path, base));
        });
    }

    /// Recompute gutter signs once typing has paused.
    pub fn refresh_signs(&mut self, force: bool) {
        let paused = self.last_edit.elapsed() > Duration::from_millis(250);
        let Some(b) = self.bufs.get_mut(self.cur) else { return };
        if b.signs_version == b.version || !(force || paused) {
            return;
        }
        let Some(Some(base)) = b.path.as_ref().and_then(|p| self.git_base.get(p)) else {
            if !b.signs.is_empty() {
                b.signs.clear();
                self.dirty = true;
            }
            b.signs_version = b.version;
            return;
        };
        b.signs_version = b.version;
        if b.line_count() > 30_000 {
            return;
        }
        let signs = git::signs(base, &b.contents());
        if signs != b.signs {
            b.signs = signs;
            self.dirty = true;
        }
    }

    pub fn ensure_dict(&mut self) {
        if self.dict.is_some() || self.dict_loading {
            return;
        }
        self.dict_loading = true;
        let named = self.cfg.spell.dictionary.clone();
        let personal = spell::personal_path(&crate::core::config::config_dir(crate::config::APP));
        if !self.live {
            self.dict = Some(Dict::load(&named, personal).unwrap_or_default());
            self.dict_loading = false;
            return;
        }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Bg::Dict(Dict::load(&named, personal).map(Box::new)));
        });
    }

    /// Walk `root` breadth first, sending file names in batches.
    pub fn start_files(&mut self, root: &Path) {
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(Overlay::Picker(p)) = &mut self.overlay {
            p.generation = generation;
            p.loading = true;
        }
        let (tx, current, root) = (self.tx.clone(), self.generation.clone(), root.to_path_buf());
        let (cfg, hidden) = (self.cfg.clone(), self.tree.show_hidden);
        let walk = move || {
            let mut queue = VecDeque::from([root.clone()]);
            let mut batch = Vec::new();
            let mut total = 0usize;
            while let Some(dir) = queue.pop_front() {
                if current.load(Ordering::SeqCst) != generation || total > 200_000 {
                    return;
                }
                let Ok(rd) = std::fs::read_dir(&dir) else { continue };
                let mut entries: Vec<_> = rd.flatten().collect();
                entries.sort_by_key(|e| e.file_name());
                for e in entries {
                    let name = e.file_name().to_string_lossy().into_owned();
                    if cfg.ignored(&name) {
                        continue;
                    }
                    let Ok(ft) = e.file_type() else { continue };
                    let path = e.path();
                    if ft.is_dir() {
                        if hidden || !name.starts_with('.') {
                            queue.push_back(path);
                        }
                    } else if ft.is_file() || (ft.is_symlink() && path.is_file()) {
                        let text = path.strip_prefix(&root).unwrap_or(&path).to_string_lossy().into_owned();
                        batch.push(Item { text, path, line: 0, col: 0 });
                        total += 1;
                        if batch.len() >= 400 {
                            let _ = tx.send(Bg::Files(generation, std::mem::take(&mut batch)));
                        }
                    }
                }
            }
            let _ = tx.send(Bg::Files(generation, batch));
            let _ = tx.send(Bg::Done(generation, None));
        };
        if self.live {
            std::thread::spawn(walk);
        } else {
            walk();
            while let Ok(m) = self.rx.try_recv() {
                self.on_bg(m);
            }
        }
    }

    /// Run ripgrep for `query`, replacing any search still running.
    pub fn start_grep(&mut self, query: &str, root: &Path) {
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        if let Ok(mut g) = GREP.lock()
            && let Some(mut child) = g.take()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
        let Some(Overlay::Picker(p)) = &mut self.overlay else { return };
        p.generation = generation;
        p.clear();
        if query.chars().count() < 2 || !self.live {
            p.loading = false;
            return;
        }
        p.loading = true;
        let mut cmd = Command::new("rg");
        cmd.args(["--line-number", "--column", "--no-heading", "--color=never", "--smart-case", "--max-columns=300", "--max-count=200"]);
        if self.tree.show_hidden {
            cmd.arg("--hidden");
        }
        let spawned = cmd.arg("--").arg(query).arg(".").current_dir(root).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
        let mut child = match spawned {
            Ok(c) => c,
            Err(_) => {
                p.loading = false;
                self.error("Text search needs ripgrep (rg), which is not installed");
                return;
            }
        };
        let Some(stdout) = child.stdout.take() else { return };
        if let Ok(mut g) = GREP.lock() {
            *g = Some(child);
        }
        let (tx, root) = (self.tx.clone(), root.to_path_buf());
        std::thread::spawn(move || {
            let mut batch = Vec::new();
            let mut total = 0;
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                let mut parts = line.splitn(4, ':');
                let (Some(file), Some(l), Some(c), Some(text)) = (parts.next(), parts.next(), parts.next(), parts.next()) else { continue };
                let (Ok(l), Ok(c)) = (l.parse::<usize>(), c.parse::<usize>()) else { continue };
                let file = file.trim_start_matches("./");
                batch.push(Item { text: format!("{file}:{l}: {}", text.trim()), path: root.join(file), line: l, col: c });
                total += 1;
                if batch.len() >= 100 {
                    if tx.send(Bg::Files(generation, std::mem::take(&mut batch))).is_err() {
                        return;
                    }
                }
                if total >= 3000 {
                    break;
                }
            }
            let _ = tx.send(Bg::Files(generation, batch));
            let _ = tx.send(Bg::Done(generation, None));
        });
    }

    /// Write the buffer through `sudo tee`, for files owned by root; through
    /// `pkexec tee` where sudo would ask for a password it has no way to get.
    pub fn sudo_save(&mut self) {
        let Some(b) = self.buf() else { return };
        let Some(path) = b.path.clone() else {
            self.error("This file has no name yet; use :saveas");
            return;
        };
        let (tx, text) = (self.tx.clone(), b.contents());
        self.info("Waiting for authorisation...");
        std::thread::spawn(move || {
            let run = |program: &str, args: &[&str]| -> Result<(), String> {
                let mut child = Command::new(program).args(args).arg("tee").arg(&path).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| format!("{program}: {e}"))?;
                if let Some(mut stdin) = child.stdin.take() {
                    stdin.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
                }
                let out = child.wait_with_output().map_err(|e| e.to_string())?;
                if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("not authorised").to_string()) }
            };
            let result = run("sudo", &["-n", "--"]).or_else(|sudo| run("pkexec", &[]).map_err(|_| sudo));
            let _ = tx.send(Bg::Sudo(path, result));
        });
    }

    pub(super) fn on_bg(&mut self, m: Bg) {
        self.dirty = true;
        match m {
            Bg::Syntaxes(s) => {
                self.syn = Some(s);
                for i in 0..self.bufs.len() {
                    self.detect_type(i);
                }
            }
            Bg::Files(generation, items) => {
                if let Some(Overlay::Picker(p)) = &mut self.overlay
                    && p.generation == generation
                {
                    p.add(items);
                }
            }
            Bg::Done(generation, err) => {
                if let Some(Overlay::Picker(p)) = &mut self.overlay
                    && p.generation == generation
                {
                    p.loading = false;
                }
                if let Some(e) = err {
                    self.error(e);
                }
            }
            Bg::Repo(repo) => self.repo = repo,
            Bg::Base(path, base) => {
                self.git_base.insert(path.clone(), base);
                if let Some(b) = self.bufs.iter_mut().find(|b| b.path.as_deref() == Some(path.as_path())) {
                    b.signs_version = u64::MAX;
                }
                self.refresh_signs(true);
            }
            Bg::Dict(d) => {
                self.dict_loading = false;
                match d {
                    Some(d) => self.dict = Some(*d),
                    None => {
                        self.dict = Some(Dict::default());
                        self.error("No spelling dictionary found (looked for hunspell en_US)");
                    }
                }
            }
            Bg::Sudo(path, res) => match res {
                Ok(()) => {
                    if let Some(b) = self.bufs.iter_mut().find(|b| b.path.as_deref() == Some(path.as_path())) {
                        b.mark_saved();
                    }
                    self.info(format!("Saved {} as root", path.display()));
                    self.after_write(&path);
                }
                Err(e) => self.error(format!("Not saved: {e}")),
            },
            Bg::Date(d) => self.date = d,
        }
    }
}
