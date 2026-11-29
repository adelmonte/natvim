//! natvim: a small modal text editor.

mod action;
mod app;
mod buffer;
mod clipboard;
mod command;
mod config;
mod core;
mod edit;
mod fold;
mod git;
mod highlight;
mod outline;
mod spell;
mod text;
mod theme;
mod tree;
mod ui;

use std::path::PathBuf;
use std::time::Duration;

use crossterm::event;

use crate::app::{App, Opts, Overlay};
use crate::config::{Config, State};
use crate::core::{keys::KeyCombo, term};

const USAGE: &str = "\
natvim [options] [+LINE] [file ...] [folder]

  --cua                   start in CUA mode (plain editing keys)
  --tree                  start with the file tree focused
  --new                   start with an empty new file
  --no-dashboard          skip the start screen when no file is given
  -c, --config <file>     use this configuration file
  --print-default-config  print the built-in configuration and exit
  -h, --help              this text
  -V, --version           version

A folder argument becomes the root of the file tree.";

fn parse_args() -> Result<Opts, String> {
    let mut o = Opts { live: true, ..Opts::default() };
    let mut args = std::env::args().skip(1);
    let mut only_files = false;
    while let Some(a) = args.next() {
        match a.as_str() {
            _ if only_files => o.files.push(PathBuf::from(a)),
            "--" => only_files = true,
            "--cua" => o.cua = true,
            "--tree" => o.tree = true,
            "--new" => o.new = true,
            "--no-dashboard" => o.no_dashboard = true,
            "-c" | "--config" => o.config = Some(PathBuf::from(args.next().ok_or("--config needs a file")?)),
            "--print-default-config" => {
                print!("{}", config::DEFAULT_TOML);
                std::process::exit(0);
            }
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            "-V" | "--version" => {
                println!("natvim {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            _ if a.starts_with('+') && a[1..].chars().all(|c| c.is_ascii_digit()) => o.line = a[1..].parse().ok(),
            _ if a.starts_with('-') && a.len() > 1 => return Err(format!("unknown option {a}")),
            _ => {
                let p = PathBuf::from(&a);
                if p.is_dir() { o.dir = Some(p) } else { o.files.push(p) }
            }
        }
    }
    Ok(o)
}

/// Render one frame as text instead of running: `NATVIM_DUMP=120x40`, with
/// optional keys to type first in `NATVIM_KEYS`. For checking layout.
fn dump(size: &str, mut opts: Opts) -> std::io::Result<()> {
    let (w, h) = size.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))).unwrap_or((120u16, 40u16));
    opts.live = false;
    let loaded = Config::load(opts.config.as_deref());
    let mut app = App::new(loaded.value, loaded.path, loaded.warnings, State::ephemeral(), opts);
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).map_err(std::io::Error::other)?;
    t.draw(|f| ui::view::draw(&mut app, f)).map_err(std::io::Error::other)?;
    for k in KeyCombo::parse_seq(&std::env::var("NATVIM_KEYS").unwrap_or_default()) {
        app.on_key(k);
        t.draw(|f| ui::view::draw(&mut app, f)).map_err(std::io::Error::other)?;
    }
    let buf = t.backend().buffer();
    for y in 0..h {
        let line: String = (0..w).map(|x| buf[(x, y)].symbol().to_string()).collect();
        println!("{}", line.trim_end());
    }
    Ok(())
}

fn run(opts: Opts) -> std::io::Result<()> {
    let loaded = Config::load(opts.config.as_deref());
    let mut app = App::new(loaded.value, loaded.path, loaded.warnings, State::load(), opts);
    let mut terminal = term::init()?;
    let (mut title, mut bar) = (String::new(), None);
    let result = (|| -> std::io::Result<()> {
        loop {
            app.tick();
            if app.quit {
                return Ok(());
            }
            if app.more {
                app.dirty = true;
            }
            if app.dirty {
                app.dirty = false;
                terminal.draw(|f| ui::view::draw(&mut app, f))?;
                let t = app.title();
                if t != title {
                    term::set_title(&t);
                    title = t;
                }
                let typing = app.ed.inserting() || matches!(app.overlay, Some(Overlay::Cmdline(_) | Overlay::Picker(_) | Overlay::Prompt(_)));
                if bar != Some(typing) {
                    term::cursor_style(typing);
                    bar = Some(typing);
                }
            }
            if event::poll(Duration::from_millis(if app.busy() { 40 } else { 500 }))? {
                // Drain what has piled up (held keys, wheel) before drawing again.
                for _ in 0..200 {
                    app.on_event(event::read()?);
                    if app.quit || !event::poll(Duration::ZERO)? {
                        break;
                    }
                }
            }
        }
    })();
    app.shutdown();
    term::restore();
    result
}

fn main() {
    let opts = match parse_args() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("natvim: {e}\n\n{USAGE}");
            std::process::exit(2);
        }
    };
    let result = match std::env::var("NATVIM_DUMP") {
        Ok(size) => dump(&size, opts),
        Err(_) => run(opts),
    };
    if let Err(e) = result {
        eprintln!("natvim: {e}");
        std::process::exit(1);
    }
}
