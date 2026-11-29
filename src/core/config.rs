//! Config file helpers.
//!
//! `~/.config/natvim/config.toml` is written from the commented default on
//! first run so every option is discoverable in the file itself. A broken
//! file is reported as a warning and the built-in defaults are used.

use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;

pub fn config_dir(app: &str) -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".config")).join(app)
}

pub fn state_dir(app: &str) -> PathBuf {
    dirs::state_dir().unwrap_or_else(|| PathBuf::from(".local/state")).join(app)
}

pub fn default_path(app: &str) -> PathBuf {
    config_dir(app).join("config.toml")
}

pub struct Loaded<T> {
    pub value: T,
    pub path: PathBuf,
    pub warnings: Vec<String>,
}

/// Load `path` (or the default path), creating it from `default_text` if missing.
/// `default_text` must deserialize into `T` on its own.
pub fn load<T: DeserializeOwned>(app: &str, path: Option<&Path>, default_text: &str) -> Loaded<T> {
    let path = path.map(Path::to_path_buf).unwrap_or_else(|| default_path(app));
    let mut warnings = Vec::new();
    if !path.exists() {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = std::fs::write(&path, default_text) {
            warnings.push(format!("could not write default config {}: {e}", path.display()));
        }
    }
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        warnings.push(format!("could not read {}: {e}", path.display()));
        default_text.to_string()
    });
    let value = match toml::from_str::<T>(&text) {
        Ok(v) => v,
        Err(e) => {
            warnings.push(format!("{}: {} (using defaults)", path.display(), e.message()));
            toml::from_str(default_text).expect("built-in default config must parse")
        }
    };
    Loaded { value, path, warnings }
}

/// Write a whole file atomically (write temp + rename) so a crash never
/// leaves a half-written file behind.
pub fn write_atomic(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp~");
    std::fs::write(&tmp, contents)?;
    std::fs::rename(&tmp, path)
}
