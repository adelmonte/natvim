//! Everything the user can ask for by key, menu, command or click.

use std::path::PathBuf;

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
    OpenPath(PathBuf),
    Ex(String),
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
    pub label: &'static str,
    pub action: Option<Action>,
    pub sub: Vec<Hint>,
}

fn h(key: char, label: &'static str, action: Action) -> Hint {
    Hint { key, label, action: Some(action), sub: Vec::new() }
}

fn group(key: char, label: &'static str, sub: Vec<Hint>) -> Hint {
    Hint { key, label, action: None, sub }
}

/// The menu behind the leader key.
pub fn leader_menu() -> Vec<Hint> {
    vec![
        h('w', "Save", Action::Save),
        h('a', "Save as", Action::SaveAs),
        h('q', "Quit", Action::Quit),
        h('x', "Save and quit", Action::SaveQuit),
        h('Q', "Quit without saving", Action::ForceQuit),
        h('e', "Cycle focus", Action::CycleFocus),
        h('T', "Toggle sidebar", Action::ToggleSidebar),
        h('m', "CUA mode", Action::ToggleCua),
        h('/', "Comment", Action::Comment),
        h('y', "Copy", Action::Copy),
        h('d', "Cut", Action::Cut),
        h('p', "Paste", Action::Paste),
        h('W', "Toggle wrap", Action::ToggleWrap),
        h('S', "Toggle spell", Action::ToggleSpell),
        h('R', "Relative numbers", Action::ToggleRelative),
        h('h', "Key reference", Action::Help),
        group('f', "Find", vec![
            h('f', "Files", Action::FindFile),
            h('g', "Text in files", Action::FindText),
            h('w', "Word under cursor", Action::FindWord),
            h('b', "Open files", Action::FindBuffer),
            h('r', "Recent files", Action::FindRecent),
            h('c', "Commands", Action::CommandLine),
        ]),
        group('b', "Buffers", vec![
            h('n', "Next", Action::NextBuffer),
            h('p', "Previous", Action::PrevBuffer),
            h('d', "Close", Action::Close),
            h('D', "Close all others", Action::CloseOthers),
            h('h', "Move left", Action::MoveBufferLeft),
            h('l', "Move right", Action::MoveBufferRight),
            h('b', "Pick", Action::FindBuffer),
        ]),
        group('g', "Git", vec![h('j', "Next change", Action::NextHunk), h('k', "Previous change", Action::PrevHunk)]),
        group('z', "Spell", vec![
            h('z', "Toggle spell check", Action::ToggleSpell),
            h('s', "Suggest", Action::SpellSuggest),
            h('n', "Next misspelling", Action::SpellNext),
            h('p', "Previous misspelling", Action::SpellPrev),
            h('a', "Add word to dictionary", Action::SpellAdd),
        ]),
        group('s', "Settings", vec![h('c', "Edit config", Action::Config), h('k', "Key reference", Action::Help), h('n', "Line numbers", Action::ToggleNumber), h('h', "Hidden files", Action::ToggleHidden)]),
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
