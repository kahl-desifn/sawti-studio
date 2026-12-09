// src/bin/sawti-cli.rs

use anyhow::{Context, Result};
use clap::Parser;
use std::fs::File;
use std::io::{self, Read};
use tracing::error;

use sawti::{LanguageMode, Opts, OutputType, Sawti};

fn main() {
    sawti::init_logging();

    if let Err(err) = run() {
        error!(error = ?err, "sawti-cli failed");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let params = Params::parse();

    // Map CLI flags into library options.
    //
    // Keeping this mapping explicit helps:
    // - keep the library reusable (Opts is the contract)
    // - keep the CLI thin (just parsing + wiring)
    let opts = Opts {
        model_key: None,
        enable_translate_to_english: params.enable_translation_to_english,
        enable_voice_activity_detection: params.vad_enabled(),
        language: params.language.clone(),
        language_mode: params.lang_mode,
        initial_prompt: params.prompt.clone(),
        // BiDi protection is on by default; `--fix-bidi` is an explicit opt-in for
        // scripts that would rather be loud about it than rely on the default.
        fix_bidi: params.fix_bidi || !params.no_fix_bidi,
        resegment_subtitles: !params.no_resegment,
        segmenter: sawti::SegmenterConfig {
            max_words_per_line: params.max_words,
            max_chars_per_line: params.max_chars,
            max_duration_ms: params.max_duration_ms,
        },
        output_type: params.output_type,
        ..Opts::default()
    };

    // Open an input source.
    // - File path → open directly.
    // - "-"       → stream stdin.
    //
    // Note: we pass `io::stdin()` (not `stdin().lock()`) to avoid non-Send lock guards.
    let input = open_input(&params.input)?;

    // Load the Whisper + VAD models (expensive).
    //
    // `Sawti::new` validates both model paths, so once this succeeds, we know the backend
    // is ready for repeated transcriptions.
    let sawti = Sawti::new([params.model_path], params.vad_model_path)?;

    // Stream transcription output to stdout.
    sawti
        .transcribe(input, io::stdout(), &opts)
        .context("transcription failed")?;

    Ok(())
}

/// Open an input source as a boxed reader.
///
/// We return `Box<dyn Read + Send>` because the decoder pipeline moves the reader to a
/// dedicated decode thread.
///
/// For stdin:
/// - We use `io::stdin()` directly (not a lock guard).
/// - This stays streaming-friendly and avoids temp files.
fn open_input(path: &str) -> Result<Box<dyn Read + Send>> {
    if path == "-" {
        Ok(Box::new(io::stdin()))
    } else {
        let file =
            File::open(path).with_context(|| format!("failed to open input file: {path}"))?;
        Ok(Box::new(file))
    }
}

/// CLI parameters for `sawti`.
#[derive(Parser, Debug)]
#[command(name = "sawti")]
#[command(about = "A bilingual (Arabic/English) transcription CLI (audio or video input)")]
struct Params {
    /// Path to a whisper.cpp model file (e.g. `ggml-large-v3-turbo.bin`).
    #[arg(short = 'm', long = "model", required = true)]
    pub model_path: String,

    /// Path to a Whisper-VAD model file (e.g. `ggml-silero-v6.2.0.bin`).
    #[arg(short = 'v', long = "vad-model", required = true)]
    pub vad_model_path: String,

    /// Input media path (audio or video), or "-" to read from stdin.
    ///
    /// Examples:
    ///   sawti -i samples/sintel_trailer-480p.mp4 ...
    ///   cat samples/audio.mp3 | sawti -i - ...
    #[arg(short = 'i', long = "input", required = true)]
    pub input: String,

    /// Output format for transcription segments.
    #[arg(
        short = 'o',
        long = "output-type",
        visible_alias = "format",
        value_enum,
        default_value_t = OutputType::Vtt
    )]
    pub output_type: OutputType,

    /// Language strategy: ar, en, mixed (Arabic + English in one sentence), or
    /// mixed-segment (auto-detect per segment).
    #[arg(long = "lang-mode", value_name = "MODE")]
    pub lang_mode: Option<LanguageMode>,

    /// Optional language hint (e.g. "en", "es"). Ignored when --lang-mode is set.
    #[arg(short = 'l', long = "language")]
    pub language: Option<String>,

    /// Whisper initial prompt (overrides the prompt a language mode would set).
    #[arg(long = "prompt")]
    pub prompt: Option<String>,

    /// Maximum words per subtitle cue.
    #[arg(long = "max-words", default_value_t = 7)]
    pub max_words: usize,

    /// Maximum characters per subtitle cue.
    #[arg(long = "max-chars", default_value_t = 42)]
    pub max_chars: usize,

    /// Maximum cue duration in milliseconds.
    #[arg(long = "max-duration-ms", default_value_t = 4000)]
    pub max_duration_ms: u64,

    /// Disable Right-to-Left Mark protection for Arabic-dominant lines.
    #[arg(long = "no-fix-bidi", default_value_t = false)]
    pub no_fix_bidi: bool,

    /// Force Right-to-Left Mark protection on (it is already the default).
    #[arg(
        long = "fix-bidi",
        default_value_t = false,
        conflicts_with = "no_fix_bidi"
    )]
    pub fix_bidi: bool,

    /// Keep ASR segments as-is instead of re-splitting them into subtitle cues.
    #[arg(long = "no-resegment", default_value_t = false)]
    pub no_resegment: bool,

    /// Enable voice activity detection (VAD). Kept for compatibility: VAD is on by default.
    #[arg(long = "enable-vad", default_value_t = false)]
    pub enable_voice_activity_detection: bool,

    /// Disable voice activity detection. VAD is on by default, matching the server.
    #[arg(
        long = "no-vad",
        default_value_t = false,
        conflicts_with = "enable_voice_activity_detection"
    )]
    pub no_vad: bool,

    /// Translate speech to English.
    #[arg(
        short = 't',
        long = "enable-translation-to-english",
        default_value_t = false
    )]
    pub enable_translation_to_english: bool,
}

impl Params {
    /// VAD is on by default so the CLI matches the server; `--no-vad` is the only way off.
    fn vad_enabled(&self) -> bool {
        !self.no_vad
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Params {
        Params::try_parse_from(args).expect("parse params")
    }

    #[test]
    fn params_parses_with_defaults() {
        let params = parse(&["sawti", "-m", "model.bin", "-v", "vad.bin", "-i", "-"]);

        assert_eq!(params.input, "-");
        assert!(matches!(params.output_type, OutputType::Vtt));
        assert!(!params.enable_voice_activity_detection);
        assert!(
            params.vad_enabled(),
            "VAD is on by default, like the server"
        );
        assert!(!params.enable_translation_to_english);
        assert!(params.language.is_none());
        assert!(params.lang_mode.is_none());
        assert!(!params.no_fix_bidi);
        assert_eq!(params.max_words, 7);
        assert_eq!(params.max_chars, 42);
        assert_eq!(params.max_duration_ms, 4000);
    }

    #[test]
    fn vad_defaults_on_and_no_vad_turns_it_off() {
        let params = parse(&["sawti", "-m", "model.bin", "-v", "vad.bin", "-i", "-"]);
        assert!(params.vad_enabled(), "VAD must default on, like the server");

        let params = parse(&[
            "sawti",
            "-m",
            "model.bin",
            "-v",
            "vad.bin",
            "-i",
            "-",
            "--no-vad",
        ]);
        assert!(!params.vad_enabled(), "--no-vad must turn VAD off");
    }

    #[test]
    fn params_parses_all_flags() {
        let params = parse(&[
            "sawti",
            "-m",
            "model.bin",
            "-v",
            "vad.bin",
            "-i",
            "-",
            "-o",
            "srt",
            "--lang-mode",
            "mixed",
            "--prompt",
            "ECG and ultrasound",
            "--max-words",
            "5",
            "--no-fix-bidi",
            "--enable-vad",
            "-t",
            "-l",
            "en",
        ]);

        assert!(matches!(params.output_type, OutputType::Srt));
        assert!(params.enable_voice_activity_detection);
        assert!(params.enable_translation_to_english);
        assert_eq!(params.language.as_deref(), Some("en"));
        assert_eq!(params.lang_mode, Some(LanguageMode::MixedCodeSwitch));
        assert_eq!(params.prompt.as_deref(), Some("ECG and ultrasound"));
        assert_eq!(params.max_words, 5);
        assert!(params.no_fix_bidi);
    }

    #[test]
    fn params_accepts_fix_bidi_and_the_format_alias() {
        let params = parse(&[
            "sawti",
            "-m",
            "model.bin",
            "-v",
            "vad.bin",
            "-i",
            "-",
            "--format",
            "srt",
            "--fix-bidi",
        ]);

        assert!(matches!(params.output_type, OutputType::Srt));
        assert!(params.fix_bidi);
        assert!(!params.no_fix_bidi);
    }

    #[test]
    fn fix_bidi_and_no_fix_bidi_conflict() {
        let err = Params::try_parse_from([
            "sawti",
            "-m",
            "model.bin",
            "-v",
            "vad.bin",
            "-i",
            "-",
            "--fix-bidi",
            "--no-fix-bidi",
        ]);

        assert!(err.is_err());
    }

    #[test]
    fn format_alias_accepts_srt_and_txt() {
        let srt = parse(&["sawti", "-m", "m", "-v", "v", "-i", "-", "--format", "srt"]);
        assert!(matches!(srt.output_type, OutputType::Srt));

        let txt = parse(&["sawti", "-m", "m", "-v", "v", "-i", "-", "-o", "txt"]);
        assert!(matches!(txt.output_type, OutputType::Txt));
    }

    #[test]
    fn invalid_language_mode_is_rejected() {
        let err = Params::try_parse_from([
            "sawti",
            "-m",
            "m",
            "-v",
            "v",
            "-i",
            "-",
            "--lang-mode",
            "klingon",
        ])
        .unwrap_err();
        assert!(err.to_string().to_lowercase().contains("lang-mode"));
    }

    #[test]
    fn open_input_errors_for_missing_file() {
        let err = open_input("definitely-not-a-real-file")
            .err()
            .expect("expected open_input() to error");
        assert!(err.to_string().contains("failed to open input file"));
    }
}
