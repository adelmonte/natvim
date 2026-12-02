# natvim

A small modal text editor for the terminal, written in Rust with [ratatui](https://ratatui.rs). One binary, no plugins, no runtime dependencies.

- File tree and symbol outline in a sidebar, tabs for open files, one status line
- Vi keys for the part of vi worth knowing, and a CUA mode (Shift+arrows, Ctrl+C/V/Z) for everything else
- A command line where every command has a description, and typing part of the description finds it
- Syntax highlighting for a couple of hundred languages (syntect)
- Fuzzy file finder, open-buffer and recent-file lists, live text search through `rg`
- Git branch, file status in the tree and change marks in the gutter
- Spell checking from the system hunspell dictionary, with suggestions on right click
- Soft wrap, indent folding, indent guides, auto pairs, persistent undo
- Mouse throughout: click, drag, double click, right-click menus, drag the sidebar edges

## Install

### Arch Linux

A PKGBUILD is in [`packaging/`](packaging/PKGBUILD).

### From source

Needs Rust 1.88+.

```sh
cargo build --release
install -Dm755 target/release/natvim ~/.local/bin/natvim
```

Optional at runtime: `git`, `rg` (text search), `wl-copy`/`wl-paste` (system clipboard), a hunspell dictionary in `/usr/share/hunspell` (spell checking), `sudo` or `pkexec` (save as root), `gio` (trash). Each feature is simply absent when its tool is.

## Usage

```
natvim [--cua] [--new] [--tree] [--no-dashboard] [-c|--config PATH] [+LINE] [file ...] [folder]
```

| Option | |
|---|---|
| `--cua` | Start in CUA mode |
| `--tree` | Start with the file tree focused |
| `--new` | Start with an empty new file |
| `--no-dashboard` | Skip the start screen when no file is given |
| `-c`, `--config PATH` | Use a config file other than `~/.config/natvim/config.toml` |
| `--print-default-config` | Print the default config and exit |
| `+LINE` | Open the first file at this line |

A folder argument becomes the root of the file tree: `natvim ~/Documents/Notes`.

### Keys

`F1` (or `:help`) shows the full reference inside the editor.

| Key | Action |
|---|---|
| `Ctrl+S` | Save |
| `Ctrl+T` | New file |
| `Ctrl+W`, `Ctrl+Q` | Close the file |
| `F2` | Rename the file |
| `Ctrl+P` | Find a file |
| `Ctrl+B` | Show or hide the sidebar |
| `Ctrl+E` | Move between tree, outline and text |
| `Alt+1`..`9`, `Alt+[`, `Alt+]` | Switch files |
| `Ctrl+/` | Comment or uncomment |
| `Alt+↑`, `Alt+↓` | Move the line or selection |
| `Alt+C` | Switch between CUA and vi keys |
| `,` | Leader menu (normal mode) |
| `:` | Command line |

### Vi subset

Modes: normal, insert, visual, visual line. Counts. Motions `h j k l w b e 0 ^ $ gg G { } % f t F T ; ,`, `Ctrl+D/U/F/B`. Operators `d c y > <` with motions and the text objects `iw aw i" a" i( a( i[ i{ a{ ip`. Also `x X r J o O a A i I p P u Ctrl+R . ~`, `/ ? n N *`, `v V`, `zz zt zb`, `za`. `jj` leaves insert mode. There is one register and it is the system clipboard.

Not there, on purpose: macros, marks, named registers, splits, block selection.

### Commands

| Command | |
|---|---|
| `:w [path]`, `:saveas <path>`, `:wa` | Save, save a copy and keep editing it, save all |
| `:W` | Save as root |
| `:q`, `:q!`, `:wq` | Quit |
| `:e <path>`, `:e!`, `:new` | Open, reload, new file |
| `:bn`, `:bp`, `:bd`, `:b <n>` | Next, previous, close, go to buffer |
| `:rename <name>` | Rename the file on disk |
| `:<line>` | Go to a line |
| `:s/a/b/`, `:%s/a/b/g` | Replace (regex) |
| `:d`, `:sort` | Delete or sort lines, with a range |
| `:set wrap`, `nowrap`, `spell`, `number`, `ts=4`, `ft=rust` … | Options |
| `:find`, `:grep`, `:buffers`, `:recent` | Pickers |
| `:home`, `:tree`, `:cd <dir>`, `:fold`, `:unfold`, `:cua`, `:config`, `:help` | The rest |

## Configuration

`~/.config/natvim/config.toml` is written with every option commented on first run. Colours, keys, tab width, the leader key, ignored folders and the spell-check languages live there. What the editor remembers by itself (wrap, sidebar size, recent files, cursor positions, undo history) is under `~/.local/state/natvim`.

## License

GPL-3.0-or-later
