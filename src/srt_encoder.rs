//! SubRip (`.srt`) encoder.
//!
//! Same streaming shape as the VTT encoder: cues are written as segments
//! arrive, so long files do not sit in memory. Differences from WebVTT:
//! numbered cues, `,` as the millisecond separator, and no file header.

use std::io::Write;

use crate::Result;
use crate::bidi;
use crate::segment_encoder::SegmentEncoder;
use crate::segments::Segment;

/// A `SegmentEncoder` that writes SubRip subtitles.
pub struct SrtEncoder<W: Write> {
    w: W,
    /// 1-based cue counter.
    index: usize,
    /// Apply RTL protection to Arabic-dominant lines.
    fix_bidi: bool,
    closed: bool,
}

impl<W: Write> SrtEncoder<W> {
    /// Create an SRT encoder.
    ///
    /// `fix_bidi` enables [`crate::bidi::protect_line`] on every cue line.
    pub fn new(w: W, fix_bidi: bool) -> Self {
        Self {
            w,
            index: 0,
            fix_bidi,
            closed: false,
        }
    }
}

impl<W: Write> SegmentEncoder for SrtEncoder<W> {
    fn write_segment(&mut self, seg: &Segment) -> Result<()> {
        if self.closed {
            return Err(crate::Error::invalid_input(
                "cannot write segment: encoder is already closed",
            ));
        }

        self.index += 1;

        let start = format_timestamp_srt(seg.start_seconds);
        let end = format_timestamp_srt(seg.end_seconds);

        writeln!(&mut self.w, "{}", self.index)?;
        writeln!(&mut self.w, "{start} --> {end}")?;

        let text = if self.fix_bidi {
            bidi::protect_line(&seg.text)
        } else {
            std::borrow::Cow::Borrowed(seg.text.as_str())
        };
        writeln!(&mut self.w, "{text}")?;
        writeln!(&mut self.w)?;

        self.w.flush()?;
        Ok(())
    }

    fn close(&mut self) -> Result<()> {
        if self.closed {
            return Ok(());
        }
        self.w.flush()?;
        self.closed = true;
        Ok(())
    }
}

/// Format seconds as `HH:MM:SS,mmm`.
///
/// Rounds to the nearest millisecond and clamps negatives to zero so a bad
/// timestamp can never produce `-1:-1:-1,-500`.
pub fn format_timestamp_srt(seconds: f32) -> String {
    if !seconds.is_finite() || seconds <= 0.0 {
        return "00:00:00,000".to_owned();
    }

    let total_ms = (seconds * 1000.0).round() as u64;
    let ms = total_ms % 1000;
    let total_s = total_ms / 1000;
    let s = total_s % 60;
    let total_m = total_s / 60;
    let m = total_m % 60;
    let h = total_m / 60;

    format!("{h:02}:{m:02}:{s:02},{ms:03}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(start: f32, end: f32, text: &str) -> Segment {
        Segment {
            start_seconds: start,
            end_seconds: end,
            text: text.to_owned(),
            tokens: Vec::new(),
            language_code: "en".to_owned(),
            next_speaker_turn: false,
        }
    }

    #[test]
    fn formats_timestamps_with_comma_separator() {
        assert_eq!(format_timestamp_srt(0.0), "00:00:00,000");
        assert_eq!(format_timestamp_srt(1.2345), "00:00:01,235");
        assert_eq!(format_timestamp_srt(61.2), "00:01:01,200");
        assert_eq!(format_timestamp_srt(3661.5), "01:01:01,500");
    }

    #[test]
    fn negative_and_invalid_timestamps_are_clamped() {
        assert_eq!(format_timestamp_srt(-3.0), "00:00:00,000");
        assert_eq!(format_timestamp_srt(f32::NAN), "00:00:00,000");
    }

    #[test]
    fn writes_numbered_cues() -> anyhow::Result<()> {
        let mut out = Vec::new();
        let mut enc = SrtEncoder::new(&mut out, false);
        enc.write_segment(&seg(0.0, 1.5, "hello"))?;
        enc.write_segment(&seg(1.5, 2.0, "world"))?;
        enc.close()?;

        let text = String::from_utf8(out)?;
        assert!(text.starts_with("1\n00:00:00,000 --> 00:00:01,500\nhello\n\n"));
        assert!(text.contains("2\n00:00:01,500 --> 00:00:02,000\nworld\n\n"));
        Ok(())
    }

    #[test]
    fn empty_run_writes_nothing() -> anyhow::Result<()> {
        let mut out = Vec::new();
        let mut enc = SrtEncoder::new(&mut out, false);
        enc.close()?;
        assert_eq!(String::from_utf8(out)?, "");
        Ok(())
    }

    #[test]
    fn bidi_protection_marks_mixed_arabic_lines() -> anyhow::Result<()> {
        let mut out = Vec::new();
        let mut enc = SrtEncoder::new(&mut out, true);
        enc.write_segment(&seg(0.0, 1.0, "الـ CT scan بيبان"))?;
        enc.close()?;

        let text = String::from_utf8(out)?;
        assert!(text.contains('\u{200F}'));
        Ok(())
    }

    #[test]
    fn bidi_protection_can_be_disabled() -> anyhow::Result<()> {
        let mut out = Vec::new();
        let mut enc = SrtEncoder::new(&mut out, false);
        enc.write_segment(&seg(0.0, 1.0, "الـ CT scan بيبان"))?;
        enc.close()?;

        let text = String::from_utf8(out)?;
        assert!(!text.contains('\u{200F}'));
        Ok(())
    }

    #[test]
    fn write_after_close_errors() -> anyhow::Result<()> {
        let mut out = Vec::new();
        let mut enc = SrtEncoder::new(&mut out, true);
        enc.close()?;
        assert!(enc.write_segment(&seg(0.0, 1.0, "x")).is_err());
        Ok(())
    }
}
