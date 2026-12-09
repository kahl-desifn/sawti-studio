use crate::language::{LanguageMode, ResolvedLanguage};
use crate::output_type::OutputType;
use crate::subtitle_segmenter::SegmenterConfig;

/// Options that control how a transcription is performed.
///
/// This struct represents *library-level configuration*, not CLI flags directly.
/// The CLI is responsible for mapping user input into this type so that:
/// - the library remains reusable outside of a CLI context
/// - other frontends (APIs, tests, batch jobs) can construct options programmatically
#[derive(Debug, Clone)]
pub struct Opts {
    /// Optional key selecting which loaded model to use for transcription.
    ///
    /// For built-in Whisper backends that support loading multiple models, the key is derived
    /// from the model filename (not the full path).
    ///
    /// When `None`, the backend uses its default model (typically the first loaded).
    pub model_key: Option<String>,

    /// Whether to translate speech to English instead of transcribing verbatim.
    pub enable_translate_to_english: bool,

    /// Whether to apply voice activity detection (VAD) before transcription.
    ///
    /// When enabled:
    /// - Non-speech regions are muted in the audio buffer (timeline length is preserved).
    /// - If no speech is detected at all, transcription exits early with no output.
    pub enable_voice_activity_detection: bool,

    /// Optional language hint (e.g. `"en"`, `"es"`).
    ///
    /// Ignored when [`Opts::language_mode`] is set. When both are `None`, Whisper
    /// auto-detects the spoken language.
    pub language: Option<String>,

    /// Bilingual language strategy (Arabic / English / mixed).
    ///
    /// Takes precedence over [`Opts::language`] because it also carries the
    /// prompt strategy for code-switched speech.
    pub language_mode: Option<LanguageMode>,

    /// Optional Whisper `initial_prompt`.
    ///
    /// Overrides the prompt a [`LanguageMode`] would supply on its own.
    pub initial_prompt: Option<String>,

    /// Apply Right-to-Left Mark protection to Arabic-dominant subtitle lines.
    ///
    /// Only affects text outputs (SRT, VTT, TXT); JSON keeps the raw text.
    pub fix_bidi: bool,

    /// Re-split ASR segments into subtitle-sized cues.
    ///
    /// Applies to SRT and VTT only. JSON keeps the raw segments (with word-level
    /// tokens) and TXT keeps one line per ASR segment.
    pub resegment_subtitles: bool,

    /// Cue sizing rules used when [`Opts::resegment_subtitles`] is enabled.
    pub segmenter: SegmenterConfig,

    /// The desired output format for transcription segments.
    pub output_type: OutputType,

    /// Minimum buffered audio duration (seconds) before running Whisper in incremental mode.
    ///
    /// This only affects the streaming/incremental path (when VAD is disabled). Larger windows
    /// increase latency but can improve segmentation stability.
    ///
    /// The default is five seconds because whisper detects a language on every pass, and on a
    /// one- or two-second window that detection is unreliable: a short Arabic clip came back as
    /// Indonesian, Tamil and English on successive windows, and the model produced no text at all
    /// until the end-of-stream flush. Fewer, longer windows also mean fewer wasted passes.
    pub incremental_min_window_seconds: usize,

    /// Whether to emit single segments immediately in incremental mode.
    ///
    /// By default (`false`), the incremental transcriber waits for 2+ segments before emitting,
    /// treating the last segment as potentially incomplete. This provides better accuracy for
    /// long-form transcription but adds latency for short utterances.
    ///
    /// When `true`, single segments are emitted as soon as detected. This is useful for
    /// voice assistants and real-time applications where low latency is more important than
    /// waiting for sentence boundaries.
    pub emit_single_segments: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Self {
            model_key: None,
            enable_translate_to_english: false,
            enable_voice_activity_detection: false,
            language: None,
            language_mode: None,
            initial_prompt: None,
            fix_bidi: true,
            resegment_subtitles: true,
            segmenter: SegmenterConfig::default(),
            output_type: OutputType::Vtt,
            incremental_min_window_seconds: 5,
            emit_single_segments: false,
        }
    }
}

impl Opts {
    /// Resolve the language mode (or legacy language hint) into Whisper parameters.
    pub fn resolved_language(&self) -> ResolvedLanguage {
        match self.language_mode {
            Some(mode) => mode.resolve(self.initial_prompt.as_deref()).into_resolved(),
            None => ResolvedLanguage {
                // Whisper needs the literal "auto": a null language makes it
                // emit no segments at all.
                language: Some(self.language.clone().unwrap_or_else(|| "auto".to_owned())),
                initial_prompt: self
                    .initial_prompt
                    .clone()
                    .filter(|prompt| !prompt.trim().is_empty()),
                detect_per_window: self.language.is_none(),
            },
        }
    }

    /// Segmenter configuration, sanitized so zero values cannot produce empty cues.
    pub fn segmenter_config(&self) -> SegmenterConfig {
        self.segmenter.sanitized()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_opts_prefers_vtt_with_bidi_fix_and_resegmentation() {
        let opts = Opts::default();
        assert!(matches!(opts.output_type, OutputType::Vtt));
        assert!(opts.fix_bidi);
        assert!(opts.resegment_subtitles);
        assert_eq!(opts.segmenter.max_words_per_line, 7);
        assert_eq!(opts.segmenter.max_chars_per_line, 42);
        assert_eq!(opts.segmenter.max_duration_ms, 4000);
    }

    #[test]
    fn default_incremental_window_is_long_enough_to_detect_the_language() {
        // Regression: a one-second first window made whisper detect a short Arabic clip as
        // Indonesian and produce no text until the end-of-stream flush.
        assert!(Opts::default().incremental_min_window_seconds >= 5);
    }

    #[test]
    fn language_mode_wins_over_legacy_language() {
        let opts = Opts {
            language: Some("en".to_owned()),
            language_mode: Some(LanguageMode::Arabic),
            ..Opts::default()
        };
        let resolved = opts.resolved_language();
        assert_eq!(resolved.language.as_deref(), Some("ar"));
        assert!(!resolved.detect_per_window);
    }

    #[test]
    fn legacy_language_hint_still_works() {
        let opts = Opts {
            language: Some("es".to_owned()),
            ..Opts::default()
        };
        let resolved = opts.resolved_language();
        assert_eq!(resolved.language.as_deref(), Some("es"));
        assert!(!resolved.detect_per_window);
    }

    #[test]
    fn no_language_asks_whisper_for_auto_and_detects_per_window() {
        let resolved = Opts::default().resolved_language();
        assert_eq!(resolved.language.as_deref(), Some("auto"));
        assert!(resolved.detect_per_window);
    }

    #[test]
    fn blank_prompt_is_dropped() {
        let opts = Opts {
            initial_prompt: Some("   ".to_owned()),
            ..Opts::default()
        };
        assert_eq!(opts.resolved_language().initial_prompt, None);
    }
}
