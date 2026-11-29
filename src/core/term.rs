//! Terminal lifecycle: raw mode, alternate screen, mouse capture, the kitty
//! keyboard protocol, and a panic hook that restores the terminal first.

use std::io::{stdout, Stdout};
use std::sync::atomic::{AtomicBool, Ordering};

use crossterm::{
    cursor::SetCursorStyle,
    event::{
        DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste, EnableFocusChange,
        KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
    },
    execute,
    style::Print,
    terminal::{disable_raw_mode, enable_raw_mode, supports_keyboard_enhancement, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{backend::CrosstermBackend, Terminal};

pub type Term = Terminal<CrosstermBackend<Stdout>>;

static ENHANCED: AtomicBool = AtomicBool::new(false);

pub fn init() -> std::io::Result<Term> {
    install_panic_hook();
    enable_raw_mode()?;
    let mut out = stdout();
    execute!(out, EnterAlternateScreen, EnableBracketedPaste, EnableFocusChange, Clear(ClearType::All))?;
    // Clicks, drags and wheel in SGR encoding, but not any-motion (1003).
    execute!(out, Print("\x1b[?1000h\x1b[?1002h\x1b[?1006h"))?;
    // Without this Ctrl+Shift+Z, Ctrl+Backspace and Ctrl+/ are not
    // distinguishable from their plain counterparts.
    if matches!(supports_keyboard_enhancement(), Ok(true)) {
        execute!(out, PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES))?;
        ENHANCED.store(true, Ordering::Relaxed);
    }
    Terminal::new(CrosstermBackend::new(out))
}

pub fn restore() {
    let mut out = stdout();
    if ENHANCED.swap(false, Ordering::Relaxed) {
        let _ = execute!(out, PopKeyboardEnhancementFlags);
    }
    let _ = disable_raw_mode();
    let _ = execute!(out, DisableMouseCapture, DisableBracketedPaste, DisableFocusChange, SetCursorStyle::DefaultUserShape, LeaveAlternateScreen);
    let _ = execute!(out, crossterm::cursor::Show);
}

pub fn set_title(title: &str) {
    let _ = execute!(stdout(), crossterm::terminal::SetTitle(title));
}

pub fn cursor_style(bar: bool) {
    let style = if bar { SetCursorStyle::SteadyBar } else { SetCursorStyle::SteadyBlock };
    let _ = execute!(stdout(), style);
}

fn install_panic_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore();
        prev(info);
    }));
}
