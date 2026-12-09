//! First-run model download for the studio.
//!
//! A freshly downloaded studio has no `models/` folder, so the studio resolves
//! the models directory, creates it, and fetches the default Whisper model and
//! the Silero speech detector when the directory holds none.
//!
//! Later runs find the files already there and skip the network entirely. A
//! failed download is reported to the caller, which starts the server anyway:
//! the UI already explains how to place models by hand.

use anyhow::{Context, Result};
use indicatif::{ProgressBar, ProgressStyle};
use reqwest::blocking::Client;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::models;

/// A model artifact the studio can download.
struct ModelFile {
    /// File name written into the models directory.
    filename: &'static str,
    /// What the file is, for the console line.
    label: &'static str,
    /// Approximate size, so the wait is expected before the bar starts.
    size_hint: &'static str,
    /// Download URL.
    url: &'static str,
}

/// The model the studio transcribes with out of the box.
const WHISPER_MODEL: ModelFile = ModelFile {
    filename: "ggml-large-v3-turbo.bin",
    label: "Whisper large-v3-turbo model",
    size_hint: "about 1.6 GB",
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo.bin",
};

/// The voice-activity model used to trim silence.
const VAD_MODEL: ModelFile = ModelFile {
    filename: "ggml-silero-v6.2.0.bin",
    label: "Silero speech detector",
    size_hint: "about 1 MB",
    url: "https://huggingface.co/ggml-org/whisper-vad/resolve/main/ggml-silero-v6.2.0.bin",
};

/// Ensure the models directory holds the default models, and return it.
///
/// `explicit` is the `--models-dir` value when the operator passed one.
/// `need_vad` is false when `--vad-model` already names a detector.
///
/// The returned directory is the one the caller should load models from, so a
/// download and the engine always agree on where the files are.
pub fn prepare(explicit: Option<&Path>, need_vad: bool) -> Result<PathBuf> {
    let dir = models_dir(explicit)?;

    fs::create_dir_all(&dir)
        .with_context(|| format!("create models directory: {}", dir.display()))?;

    let found = models::discover(&dir);

    for file in missing(&found, need_vad) {
        download(file, &dir)?;
    }

    Ok(dir)
}

/// The default artifacts that a scanned directory does not already provide.
///
/// An existing Whisper model suppresses the Whisper download: an operator who
/// picked a smaller model keeps it instead of pulling 1.6 GB they did not ask
/// for.
fn missing(found: &models::DiscoveredModels, need_vad: bool) -> Vec<&'static ModelFile> {
    let mut wanted = Vec::new();

    if found.models.is_empty() {
        wanted.push(&WHISPER_MODEL);
    }

    if need_vad && found.vad.is_none() {
        wanted.push(&VAD_MODEL);
    }

    wanted
}

/// Where models live when the operator did not pass `--models-dir`.
pub fn models_dir(explicit: Option<&Path>) -> Result<PathBuf> {
    if let Some(dir) = explicit {
        return Ok(dir.to_path_buf());
    }

    platform_models_dir()
}

/// `models/` beside the executable, so the single downloaded file stays
/// portable: copy the studio and its models folder anywhere and it still runs.
#[cfg(target_os = "windows")]
fn platform_models_dir() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("locate the studio executable")?;
    let parent = exe
        .parent()
        .context("studio executable has no parent directory")?;

    Ok(parent.join("models"))
}

/// The per-user data directory, because a packaged binary lives somewhere the
/// user cannot write to.
#[cfg(not(target_os = "windows"))]
fn platform_models_dir() -> Result<PathBuf> {
    let base = match std::env::var_os("XDG_DATA_HOME") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => {
            let home = std::env::var_os("HOME").context("HOME is not set")?;
            PathBuf::from(home).join(".local").join("share")
        }
    };

    Ok(base.join("scribble-studio").join("models"))
}

/// Download one model into `dir`, printing progress on the console.
fn download(file: &ModelFile, dir: &Path) -> Result<PathBuf> {
    let dest = dir.join(file.filename);

    println!();
    println!(
        "  First run: downloading the {} ({})",
        file.label, file.size_hint
    );
    println!("  This happens once. Keep this window open.");
    println!("  {}", file.url);

    let client = Client::builder()
        .user_agent("scribble-studio")
        .build()
        .context("build HTTP client")?;

    let response = client
        .get(file.url)
        .send()
        .with_context(|| format!("request the model: {}", file.url))?
        .error_for_status()
        .with_context(|| format!("download the model: {}", file.url))?;

    let total = response.content_length();
    download_to_path(response, total, &dest)?;

    println!("  saved {}", dest.display());
    println!();

    Ok(dest)
}

/// Stream a response body into `dest`, showing a progress bar.
///
/// The body lands in `<dest>.part` first, so an interrupted transfer never
/// leaves a file that looks like a usable model. The rename into place is
/// atomic within one filesystem.
fn download_to_path<R: Read>(mut reader: R, total_bytes: Option<u64>, dest: &Path) -> Result<()> {
    let total = total_bytes.unwrap_or(0);

    let bar = if total > 0 {
        ProgressBar::new(total)
    } else {
        ProgressBar::new_spinner()
    };

    bar.set_style(
        ProgressStyle::with_template(
            "  {spinner:.green} {bytes}/{total_bytes} {bar:40.cyan/blue} {eta}",
        )
        .context("progress bar template")?
        .progress_chars("#>-"),
    );

    let part = PathBuf::from(format!("{}.part", dest.display()));

    let result = (|| -> Result<()> {
        let mut file =
            fs::File::create(&part).with_context(|| format!("create {}", part.display()))?;

        let mut buf = [0u8; 64 * 1024];
        loop {
            let read = reader.read(&mut buf)?;
            if read == 0 {
                break;
            }

            file.write_all(&buf[..read])?;
            bar.inc(read as u64);
        }

        file.sync_all().context("flush the downloaded model")?;
        bar.finish_and_clear();

        fs::rename(&part, dest).with_context(|| format!("move into place: {}", dest.display()))?;

        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&part);
        bar.finish_and_clear();
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(path: &Path) {
        fs::write(path, b"stub").expect("write stub model");
    }

    #[test]
    fn an_empty_directory_wants_both_defaults() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let found = models::discover(dir.path());

        let wanted: Vec<&str> = missing(&found, true)
            .iter()
            .map(|file| file.filename)
            .collect();

        assert_eq!(wanted, vec![WHISPER_MODEL.filename, VAD_MODEL.filename]);
        Ok(())
    }

    #[test]
    fn present_models_are_not_downloaded_again() -> Result<()> {
        let dir = tempfile::tempdir()?;
        touch(&dir.path().join("ggml-base.bin"));
        touch(&dir.path().join("ggml-silero-v6.2.0.bin"));

        let found = models::discover(dir.path());

        assert!(missing(&found, true).is_empty());
        Ok(())
    }

    #[test]
    fn a_configured_detector_keeps_the_vad_download_away() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let found = models::discover(dir.path());

        let wanted: Vec<&str> = missing(&found, false)
            .iter()
            .map(|file| file.filename)
            .collect();

        assert_eq!(wanted, vec![WHISPER_MODEL.filename]);
        Ok(())
    }

    #[test]
    fn download_leaves_the_model_and_no_part_file() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let dest = dir.path().join("ggml-tiny.bin");
        let part = PathBuf::from(format!("{}.part", dest.display()));
        let bytes = b"abc123".to_vec();

        download_to_path(
            std::io::Cursor::new(bytes.clone()),
            Some(bytes.len() as u64),
            &dest,
        )?;

        assert!(dest.is_file());
        assert!(!part.exists());
        assert_eq!(fs::read(&dest)?, bytes);
        Ok(())
    }

    #[test]
    fn a_failed_transfer_cleans_up() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let dest = dir.path().join("ggml-tiny.bin");
        let part = PathBuf::from(format!("{}.part", dest.display()));

        let result = download_to_path(FailingReader { left: 1 }, Some(6), &dest);

        assert!(result.is_err());
        assert!(!dest.exists());
        assert!(!part.exists());
        Ok(())
    }

    /// Yields one byte, then fails, to exercise the cleanup path.
    struct FailingReader {
        left: usize,
    }

    impl Read for FailingReader {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.left == 0 {
                return Err(std::io::Error::other("simulated read failure"));
            }

            self.left -= 1;
            buf[0] = b'x';
            Ok(1)
        }
    }
}
