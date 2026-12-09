//! Model discovery for the standalone server.
//!
//! The server ships as a single executable next to a `models/` folder, so the
//! default search order is:
//!
//! 1. `--models-dir` when the operator passes one,
//! 2. `models/` next to the executable,
//! 3. `models/` under the current working directory.
//!
//! Explicit `--model` / `--vad-model` arguments always win over discovery.

use std::path::{Path, PathBuf};

/// The default model, best balance first.
///
/// The order comes from the benchmark in `bench/`: `small` transcribes English
/// with no errors at about a quarter of `large-v3-turbo`'s time, and it is the
/// smallest model that is usable for Arabic. The list only decides between the
/// files that are actually installed, so a smaller download still works.
const DEFAULT_MODEL_PREFERENCE: &[&str] = &[
    "ggml-small.bin",
    "ggml-large-v3-turbo.bin",
    "ggml-medium.bin",
    "ggml-base.bin",
    "ggml-tiny.bin",
];

/// Whisper and VAD models found in one directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredModels {
    /// The directory that was scanned.
    pub dir: PathBuf,
    /// Whisper `ggml-*.bin` model files, sorted by path.
    pub models: Vec<PathBuf>,
    /// Silero VAD model file, when one is present.
    pub vad: Option<PathBuf>,
}

impl DiscoveredModels {
    /// Model keys (file names) for the whisper models, in scan order.
    pub fn model_keys(&self) -> Vec<String> {
        self.models.iter().map(|path| model_key(path)).collect()
    }

    /// The key of the default model.
    ///
    /// Follows `DEFAULT_MODEL_PREFERENCE` rather than scan order, so the file
    /// that happens to sort first is never picked by accident. A model outside
    /// the list is still used when it is the only one there.
    pub fn default_model_key(&self) -> Option<String> {
        let keys = self.model_keys();

        DEFAULT_MODEL_PREFERENCE
            .iter()
            .find(|wanted| keys.iter().any(|key| key.as_str() == **wanted))
            .map(|wanted| (*wanted).to_owned())
            .or_else(|| keys.into_iter().next())
    }
}

/// The key the backend uses for a model: its file name.
pub fn model_key(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// Pick the directory models are loaded from.
pub fn models_dir(explicit: Option<&Path>) -> PathBuf {
    if let Some(dir) = explicit {
        return dir.to_path_buf();
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let candidate = parent.join("models");
            if candidate.is_dir() {
                return candidate;
            }
        }
    }

    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("models")
}

/// Scan `dir` for whisper models and a Silero VAD model.
///
/// A missing or unreadable directory yields an empty result rather than an
/// error: the server turns that into a setup banner instead of crashing.
pub fn discover(dir: &Path) -> DiscoveredModels {
    let mut models = Vec::new();
    let mut vad = None;

    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }

            let Some(name) = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
            else {
                continue;
            };

            if !name.to_ascii_lowercase().ends_with(".bin") {
                continue;
            }

            if is_vad_model(&name) {
                if vad.is_none() {
                    vad = Some(path);
                }
                continue;
            }

            models.push(path);
        }
    }

    models.sort();

    DiscoveredModels {
        dir: dir.to_path_buf(),
        models,
        vad,
    }
}

/// True for the Silero VAD weights rather than a whisper model.
pub fn is_vad_model(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    lower.contains("silero") || lower.contains("vad")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn touch(path: &Path) {
        fs::write(path, b"stub").expect("write stub model");
    }

    #[test]
    fn classifies_whisper_and_vad_models() {
        let dir = tempfile::tempdir().expect("tempdir");
        touch(&dir.path().join("ggml-large-v3-turbo.bin"));
        touch(&dir.path().join("ggml-base.en.bin"));
        touch(&dir.path().join("ggml-silero-v5.1.2.bin"));
        touch(&dir.path().join("notes.txt"));

        let found = discover(dir.path());

        assert_eq!(
            found.model_keys(),
            vec![
                "ggml-base.en.bin".to_owned(),
                "ggml-large-v3-turbo.bin".to_owned()
            ]
        );
        assert_eq!(
            found.vad.as_deref().and_then(|path| path.file_name()),
            Some(std::ffi::OsStr::new("ggml-silero-v5.1.2.bin"))
        );
    }

    #[test]
    fn missing_directory_is_not_an_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("does-not-exist");

        let found = discover(&missing);

        assert!(found.models.is_empty());
        assert!(found.vad.is_none());
        assert_eq!(found.dir, missing);
    }

    #[test]
    fn explicit_models_dir_wins() {
        let dir = tempfile::tempdir().expect("tempdir");

        assert_eq!(models_dir(Some(dir.path())), dir.path());
    }

    #[test]
    fn fallback_models_dir_is_under_the_working_directory() {
        let dir = models_dir(None);

        assert!(dir.ends_with("models"));
    }

    #[test]
    fn default_model_key_prefers_small_over_scan_order() {
        let dir = tempfile::tempdir().expect("tempdir");
        touch(&dir.path().join("ggml-base.bin"));
        touch(&dir.path().join("ggml-small.bin"));
        touch(&dir.path().join("ggml-tiny.bin"));

        let found = discover(dir.path());

        assert_eq!(found.default_model_key().as_deref(), Some("ggml-small.bin"));
    }

    #[test]
    fn default_model_key_follows_the_preference_order() {
        let dir = tempfile::tempdir().expect("tempdir");
        touch(&dir.path().join("ggml-base.bin"));
        touch(&dir.path().join("ggml-tiny.bin"));

        let found = discover(dir.path());

        assert_eq!(found.default_model_key().as_deref(), Some("ggml-base.bin"));
    }

    #[test]
    fn default_model_key_uses_an_unlisted_model_when_it_is_the_only_one() {
        let dir = tempfile::tempdir().expect("tempdir");
        touch(&dir.path().join("ggml-custom.bin"));

        let found = discover(dir.path());

        assert_eq!(
            found.default_model_key().as_deref(),
            Some("ggml-custom.bin")
        );
    }
}
