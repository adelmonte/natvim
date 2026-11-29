//! Everything the user can ask for by key, menu, command or click.


use crate::core::keys::KeyCombo;

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Save,
    SaveAs,
    SaveAll,
    SudoSave,
    NewFile,
    Close,
    CloseOthers,
    Quit,
    ForceQuit,
    SaveQuit,
    Rename,
    Reload,
    FindFile,
    FindText,
    FindWord,
    FindBuffer,
    FindRecent,
    CommandLine,
    NextBuffer,
    PrevBuffer,
    GotoBuffer(usize),
    LastBuffer,
    MoveBufferLeft,
    MoveBufferRight,
    ToggleSidebar,
    CycleFocus,
    ToggleCua,
    ToggleWrap,
    ToggleSpell,
    ToggleNumber,
    ToggleRelative,
    ToggleHidden,
    Comment,
    MoveLineUp,
    MoveLineDown,
    Cut,
    Copy,
    Paste,
    Delete,
    SelectAll,
    Undo,
    Redo,
    NextHunk,
    PrevHunk,
    SpellNext,
    SpellPrev,
    SpellSuggest,
    SpellAdd,
    /// Replace chars `0..1` of the buffer with the text (a spelling fix).
    Replace(usize, usize, String),
    NoHighlight,
    SearchNext,
    SearchPrev,
    Help,
    Home,
    Config,
    TreeOpen,
    TreeNewFile,
    TreeNewDir,
    TreeRename,
    TreeDelete,
    TreeCut,
    TreeCopy,
    TreePaste,
    TreeCopyPath(bool),
    TreeRefresh,
    TreeRoot,
    TreeUp,
}

impl Action {
    /// Actions that can be bound in the `[keys]` section of the config.
    pub fn from_name(name: &str) -> Option<Action> {
        Some(match name {
            "save" => Action::Save,
            "save_as" => Action::SaveAs,
            "new_file" => Action::NewFile,
            "close" => Action::Close,
            "quit" => Action::Quit,
            "rename" => Action::Rename,
            "find_file" => Action::FindFile,
            "find_text" => Action::FindText,
            "find_buffer" => Action::FindBuffer,
            "find_recent" => Action::FindRecent,
            "command_line" => Action::CommandLine,
            "next_buffer" => Action::NextBuffer,
            "prev_buffer" => Action::PrevBuffer,
            "toggle_sidebar" => Action::ToggleSidebar,
            "cycle_focus" => Action::CycleFocus,
            "toggle_cua" => Action::ToggleCua,
            "toggle_wrap" => Action::ToggleWrap,
            "toggle_spell" => Action::ToggleSpell,
            "comment" => Action::Comment,
            "move_line_up" => Action::MoveLineUp,
            "move_line_down" => Action::MoveLineDown,
            "help" => Action::Help,
            "home" => Action::Home,
            _ => return None,
        })
    }
}

/// Keys that work in every mode unless the config rebinds them.
pub fn default_keys() -> Vec<(&'static str, Action)> {
    let mut v = vec![
        ("ctrl-s", Action::Save),
        ("ctrl-t", Action::NewFile),
        ("ctrl-w", Action::Close),
        ("ctrl-q", Action::Close),
        ("f2", Action::Rename),
        ("ctrl-p", Action::FindFile),
        ("ctrl-b", Action::ToggleSidebar),
        ("ctrl-e", Action::CycleFocus),
        ("alt-c", Action::ToggleCua),
        ("ctrl-/", Action::Comment),
        ("ctrl-_", Action::Comment),
        ("ctrl-7", Action::Comment),
        ("alt-]", Action::NextBuffer),
        ("alt-[", Action::PrevBuffer),
        ("alt-0", Action::LastBuffer),
        ("alt-up", Action::MoveLineUp),
        ("alt-down", Action::MoveLineDown),
        ("f1", Action::Help),
        ("f3", Action::SearchNext),
        ("shift-f3", Action::SearchPrev),
    ];
    const DIGITS: [&str; 9] = ["alt-1", "alt-2", "alt-3", "alt-4", "alt-5", "alt-6", "alt-7", "alt-8", "alt-9"];
    v.extend(DIGITS.iter().enumerate().map(|(i, k)| (*k, Action::GotoBuffer(i))));
    v
}

pub struct Hint {
    pub key: char,
    pub icon: &'static str,
    pub label: &'static str,
    pub action: Option<Action>,
    pub sub: Vec<Hint>,
}

fn h(key: char, icon: &'static str, label: &'static str, action: Action) -> Hint {
    Hint { key, icon, label, action: Some(action), sub: Vec::new() }
}

fn group(key: char, icon: &'static str, label: &'static str, sub: Vec<Hint>) -> Hint {
    Hint { key, icon, label, action: None, sub }
}

/// The menu behind the leader key.
pub fn leader_menu() -> Vec<Hint> {
    vec![
        h('w', "\u{f0193}", "Save File", Action::Save),
        h('a', "\u{f0193}", "Save As", Action::SaveAs),
        h('q', "\u{f05fc}", "Quit", Action::Quit),
        h('x', "\u{f05fc}", "Save & Quit", Action::SaveQuit),
        h('Q', "\u{f0a48}", "Quit All (no save)", Action::ForceQuit),
        h('e', "\u{f0645}", "Cycle Focus", Action::CycleFocus),
        h('T', "\u{f035f}", "Toggle Sidebar", Action::ToggleSidebar),
        h('m', "\u{f037d}", "CUA/Mouse Mode", Action::ToggleCua),
        h('R', "\u{f03a0}", "Relative Numbers", Action::ToggleRelative),
        h('W', "\u{f05b6}", "Toggle Line Wrap", Action::ToggleWrap),
        h('S', "\u{f04c6}", "Toggle Spell Check", Action::ToggleSpell),
        h('/', "\u{f0189}", "Comment Line", Action::Comment),
        h('y', "\u{f018f}", "Copy to Clipboard", Action::Copy),
        h('d', "\u{f0190}", "Cut to Clipboard", Action::Cut),
        h('p', "\u{f0192}", "Paste from Clipboard", Action::Paste),
        group('f', "\u{f0349}", "Find", vec![
            h('f', "\u{f021e}", "Files", Action::FindFile),
            h('g', "\u{f0c7c}", "Grep Text", Action::FindText),
            h('b', "\u{f0219}", "Buffers", Action::FindBuffer),
            h('r', "\u{f02da}", "Recent Files", Action::FindRecent),
            h('h', "\u{f02d6}", "Help", Action::Help),
            h('c', "\u{f0633}", "Commands", Action::CommandLine),
            h('k', "\u{f030c}", "Keymaps", Action::Help),
            h('w', "\u{f0b36}", "Word Under Cursor", Action::FindWord),
        ]),
        group('b', "\u{f04e9}", "Buffers", vec![
            h('n', "\u{f04ad}", "Next", Action::NextBuffer),
            h('p', "\u{f04ae}", "Previous", Action::PrevBuffer),
            h('d', "\u{f0156}", "Delete/Close", Action::Close),
            h('D', "\u{f0aa5}", "Delete Others", Action::CloseOthers),
            h('h', "\u{f0731}", "Move Left", Action::MoveBufferLeft),
            h('L', "\u{f0730}", "Move Right", Action::MoveBufferRight),
            h('b', "\u{f0e1e}", "Pick Buffer", Action::FindBuffer),
        ]),
        group('g', "\u{f02a2}", "Git", vec![h('j', "\u{f04ad}", "Next Hunk", Action::NextHunk), h('k', "\u{f04ae}", "Previous Hunk", Action::PrevHunk)]),
        group('z', "\u{f04c6}", "Spell Check", vec![
            h('z', "\u{f04c6}", "Toggle Spell Check", Action::ToggleSpell),
            h('s', "\u{f0336}", "Suggest Corrections", Action::SpellSuggest),
            h('n', "\u{f04ad}", "Next Misspelled", Action::SpellNext),
            h('p', "\u{f04ae}", "Previous Misspelled", Action::SpellPrev),
            h('a', "\u{f0752}", "Add to Dictionary", Action::SpellAdd),
        ]),
        group('s', "\u{f0493}", "Settings", vec![
            h('c', "\u{f08b1}", "Config", Action::Config),
            h('k', "\u{f030c}", "Keymaps", Action::Help),
            h('n', "\u{f03a0}", "Line Numbers", Action::ToggleNumber),
            h('h', "\u{f0613}", "Hidden Files", Action::ToggleHidden),
        ]),
    ]
}

/// Parse "ctrl-s" style strings, reporting the ones that do not parse.
pub fn parse_key(s: &str, warnings: &mut Vec<String>) -> Option<KeyCombo> {
    match s.parse::<KeyCombo>() {
        Ok(k) => Some(k),
        Err(e) => {
            warnings.push(format!("keys: {e}"));
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_keys_parse_and_leader_keys_are_unique() {
        let mut w = Vec::new();
        for (k, _) in default_keys() {
            assert!(parse_key(k, &mut w).is_some(), "{k}");
        }
        fn check(items: &[Hint]) {
            let mut seen = std::collections::HashSet::new();
            for i in items {
                assert!(seen.insert(i.key), "duplicate leader key {}", i.key);
                check(&i.sub);
            }
        }
        check(&leader_menu());
    }
}
