/// The supported output formats for encoded transcription segments.
///
/// Why this exists:
/// - A single, strongly-typed representation of output formats across the CLI and library code.
/// - Using an enum avoids stringly-typed conditionals and keeps format
///   selection explicit and discoverable.
///
/// Integration notes:
/// - When the `cli` feature is enabled, derives `clap::ValueEnum` so the enum can be used
///   directly as a CLI flag.
/// - Each variant maps to a concrete `SegmentEncoder` implementation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "cli", derive(clap::ValueEnum))]
pub enum OutputType {
    /// Output segments as a JSON array (includes word-level tokens).
    Json,

    /// Output segments in WebVTT subtitle format.
    Vtt,

    /// Output segments in SubRip (`.srt`) subtitle format.
    Srt,

    /// Output segments as plain text, one line per segment.
    Txt,
}

impl OutputType {
    /// Lowercase identifier used by the CLI and HTTP API.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Vtt => "vtt",
            Self::Srt => "srt",
            Self::Txt => "txt",
        }
    }

    /// Whether this format produces subtitle cues (and therefore benefits from
    /// cue re-segmentation).
    pub fn is_subtitle(self) -> bool {
        matches!(self, Self::Srt | Self::Vtt)
    }

    /// `Content-Type` for HTTP responses.
    pub fn content_type(self) -> &'static str {
        match self {
            Self::Json => "application/json; charset=utf-8",
            Self::Vtt => "text/vtt; charset=utf-8",
            Self::Srt => "application/x-subrip; charset=utf-8",
            Self::Txt => "text/plain; charset=utf-8",
        }
    }
}

impl std::fmt::Display for OutputType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for OutputType {
    type Err = crate::Error;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "json" => Ok(Self::Json),
            "vtt" | "webvtt" => Ok(Self::Vtt),
            "srt" | "subrip" => Ok(Self::Srt),
            "txt" | "text" => Ok(Self::Txt),
            other => Err(crate::Error::invalid_input(format!(
                "unknown output type '{other}' (expected: json, vtt, srt, txt)"
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_formats() {
        assert_eq!("srt".parse::<OutputType>().unwrap(), OutputType::Srt);
        assert_eq!("VTT".parse::<OutputType>().unwrap(), OutputType::Vtt);
        assert_eq!("text".parse::<OutputType>().unwrap(), OutputType::Txt);
        assert!("docx".parse::<OutputType>().is_err());
    }

    #[test]
    fn subtitle_formats_are_flagged() {
        assert!(OutputType::Srt.is_subtitle());
        assert!(OutputType::Vtt.is_subtitle());
        assert!(!OutputType::Json.is_subtitle());
        assert!(!OutputType::Txt.is_subtitle());
    }
}
