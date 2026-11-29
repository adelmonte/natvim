//! The one register: an internal string mirrored to the Wayland clipboard.

use std::io::Write;
use std::process::{Command, Stdio};

#[derive(Debug, Default)]
pub struct Clipboard {
    pub system: bool,
    text: String,
}

impl Clipboard {
    pub fn new(system: bool) -> Self {
        Self { system: system && std::env::var_os("WAYLAND_DISPLAY").is_some(), text: String::new() }
    }

    pub fn set(&mut self, text: String) {
        if self.system
            && let Ok(mut child) = Command::new("wl-copy").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            let _ = child.wait();
        }
        self.text = text;
    }

    /// Current clipboard text. A trailing newline means "whole lines".
    pub fn get(&mut self) -> String {
        if self.system
            && let Ok(out) = Command::new("wl-paste").arg("--no-newline").stderr(Stdio::null()).output()
            && out.status.success()
        {
            let sys = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
            // wl-paste drops one trailing newline; if the rest is what we
            // put there ourselves, keep our copy so line yanks stay line yanks.
            if sys != self.text.strip_suffix('\n').unwrap_or(&self.text) {
                self.text = sys;
            }
        }
        self.text.clone()
    }
}
