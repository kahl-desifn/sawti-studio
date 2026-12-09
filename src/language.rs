//! Tri-mode language engine.
//!
//! Sawti targets Arabic, English and code-switched (Arabic + English in the
//! same sentence) speech. Whisper only takes a single language hint plus an
//! optional `initial_prompt`, so this module translates the caller's intent into
//! that pair of knobs:
//!
//! - [`LanguageMode::Arabic`] pins `"ar"`.
//! - [`LanguageMode::English`] pins `"en"`.
//! - [`LanguageMode::MixedCodeSwitch`] pins `"ar"` (an English intro must not
//!   steer global detection away from the Arabic majority) and attaches a
//!   bilingual prompt so Latin technical terms stay in Latin script instead of
//!   being transliterated.
//! - [`LanguageMode::MixedBySegment`] leaves the language unset so every
//!   inference window auto-detects, which lets Arabic and English paragraphs in
//!   one video switch cleanly.
//!
//! Callers can always override the prompt through [`crate::Opts::initial_prompt`].

use std::fmt;
use std::str::FromStr;

use crate::error::Error;

/// Default bilingual prompt for [`LanguageMode::MixedCodeSwitch`].
///
/// The prompt is intentionally written in the mixed style we want back: Arabic
/// prose carrying Latin technical terms. Whisper copies that style, which keeps
/// words like `API`, `latency` or `GPU` in Latin script.
pub const DEFAULT_MIXED_PROMPT: &str = "محاضرة بالعربي فيها مصطلحات إنجليزي زي anatomy و physiology و CT scan و MRI و diagnosis و treatment و clinical و patient و doctor و blood pressure و heart rate و nerve و muscle و artery و vein و cell و tissue.";

/// How the transcriber should treat the language of the audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LanguageMode {
    /// Arabic speech; Whisper runs with `"ar"`.
    Arabic,
    /// English speech; Whisper runs with `"en"`.
    English,
    /// Arabic and English inside the same sentence; pinned to `"ar"` with a
    /// bilingual prompt.
    MixedCodeSwitch,
    /// Separate Arabic and English stretches in one file; language is detected
    /// per inference window.
    MixedBySegment,
}

/// Concrete Whisper knobs derived from a [`LanguageMode`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageSettings {
    /// Value passed to `whisper_full_params::set_language`.
    pub language: Option<&'static str>,
    /// Value passed to `whisper_full_params::set_initial_prompt`.
    pub initial_prompt: Option<String>,
    /// Whether each inference window should detect its own language.
    pub detect_per_window: bool,
}

/// Owned form of [`LanguageSettings`] carried by [`crate::Opts`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedLanguage {
    /// Whisper language hint; `None` means auto-detect.
    pub language: Option<String>,
    /// Whisper initial prompt.
    pub initial_prompt: Option<String>,
    /// Whether each inference window should detect its own language.
    pub detect_per_window: bool,
}

impl LanguageSettings {
    /// Convert the borrowed settings into the owned form stored on `Opts`.
    pub fn into_resolved(self) -> ResolvedLanguage {
        ResolvedLanguage {
            language: self.language.map(str::to_owned),
            initial_prompt: self.initial_prompt,
            detect_per_window: self.detect_per_window,
        }
    }
}

impl LanguageMode {
    /// Stable identifier used by the CLI and HTTP API.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Arabic => "ar",
            Self::English => "en",
            Self::MixedCodeSwitch => "mixed",
            Self::MixedBySegment => "mixed-segment",
        }
    }

    /// Whisper language hint for this mode.
    ///
    /// `MixedBySegment` asks for `"auto"` rather than `None`: whisper.cpp treats
    /// an empty language as "no language at all" and returns no segments, while
    /// the literal `"auto"` makes it detect the language per window.
    pub fn whisper_language(self) -> Option<&'static str> {
        match self {
            Self::Arabic | Self::MixedCodeSwitch => Some("ar"),
            Self::English => Some("en"),
            Self::MixedBySegment => Some("auto"),
        }
    }

    /// Built-in prompt for this mode, if any.
    pub fn default_initial_prompt(self) -> Option<&'static str> {
        match self {
            Self::MixedCodeSwitch => Some(DEFAULT_MIXED_PROMPT),
            _ => None,
        }
    }

    /// Whether Whisper should auto-detect the language on every window.
    pub fn detects_per_window(self) -> bool {
        matches!(self, Self::MixedBySegment)
    }

    /// Resolve this mode plus an optional user prompt into Whisper parameters.
    ///
    /// A caller-supplied prompt always wins over the mode's default.
    pub fn resolve(self, user_prompt: Option<&str>) -> LanguageSettings {
        let prompt = user_prompt
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .or_else(|| self.default_initial_prompt().map(str::to_owned));

        LanguageSettings {
            language: self.whisper_language(),
            initial_prompt: prompt,
            detect_per_window: self.detects_per_window(),
        }
    }
}

impl fmt::Display for LanguageMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for LanguageMode {
    type Err = Error;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        let normalized = raw.trim().to_ascii_lowercase();
        let mode = match normalized.as_str() {
            "ar" | "arabic" | "ara" => Self::Arabic,
            "en" | "english" | "eng" => Self::English,
            "mixed" | "code-switch" | "codeswitch" | "mixed-code-switch" | "same-sentence" => {
                Self::MixedCodeSwitch
            }
            "mixed-segment" | "mixed-by-segment" | "by-segment" | "auto" | "detect" => {
                Self::MixedBySegment
            }
            other => {
                return Err(Error::invalid_input(format!(
                    "unknown language mode '{other}' (expected: ar, en, mixed, mixed-segment)"
                )));
            }
        };
        Ok(mode)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arabic_mode_pins_language_without_prompt() {
        let settings = LanguageMode::Arabic.resolve(None);
        assert_eq!(settings.language, Some("ar"));
        assert_eq!(settings.initial_prompt, None);
        assert!(!settings.detect_per_window);
    }

    #[test]
    fn english_mode_pins_language() {
        let settings = LanguageMode::English.resolve(None);
        assert_eq!(settings.language, Some("en"));
        assert!(!settings.detect_per_window);
    }

    #[test]
    fn mixed_code_switch_uses_arabic_and_bilingual_prompt() {
        let settings = LanguageMode::MixedCodeSwitch.resolve(None);
        assert_eq!(settings.language, Some("ar"));
        let prompt = settings.initial_prompt.expect("default mixed prompt");
        assert!(prompt.contains("anatomy"));
        assert!(
            prompt
                .chars()
                .any(|c| ('\u{0600}'..='\u{06FF}').contains(&c))
        );
    }

    #[test]
    fn mixed_by_segment_asks_for_auto_and_detects_per_window() {
        let settings = LanguageMode::MixedBySegment.resolve(None);
        assert_eq!(settings.language, Some("auto"));
        assert!(settings.detect_per_window);
    }

    #[test]
    fn user_prompt_overrides_mode_default() {
        let settings = LanguageMode::MixedCodeSwitch.resolve(Some("  ECG and ultrasound  "));
        assert_eq!(
            settings.initial_prompt.as_deref(),
            Some("ECG and ultrasound")
        );
    }

    #[test]
    fn blank_user_prompt_falls_back_to_default() {
        let settings = LanguageMode::MixedCodeSwitch.resolve(Some("   "));
        assert_eq!(
            settings.initial_prompt.as_deref(),
            Some(DEFAULT_MIXED_PROMPT)
        );
    }

    #[test]
    fn parses_aliases() {
        assert_eq!("AR".parse::<LanguageMode>().unwrap(), LanguageMode::Arabic);
        assert_eq!(
            "English".parse::<LanguageMode>().unwrap(),
            LanguageMode::English
        );
        assert_eq!(
            "mixed-code-switch".parse::<LanguageMode>().unwrap(),
            LanguageMode::MixedCodeSwitch
        );
        assert_eq!(
            "mixed-by-segment".parse::<LanguageMode>().unwrap(),
            LanguageMode::MixedBySegment
        );
        assert!("klingon".parse::<LanguageMode>().is_err());
    }
}
