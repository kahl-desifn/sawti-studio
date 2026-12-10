//! Incremental, segment-driven transcription over a growing sample buffer.
//!
//! This module provides a small adapter that:
//! - buffers decoded mono samples at Sawti's target sample rate
//! - runs Whisper once the buffer reaches a minimum duration
//! - emits the first completed segment
//! - advances the buffer by that segment’s end timestamp

use anyhow::{Context, Result, ensure};
use whisper_rs::WhisperContext;

use crate::audio_pipeline::TARGET_SAMPLE_RATE;
use crate::decoder::SamplesSink;
use crate::opts::Opts;
use crate::segment_encoder::SegmentEncoder;

use super::logging::debug_enabled;
use super::segments::{run_whisper_full, to_segment};

/// Maximum buffer size before forcing progress.
///
/// If Whisper keeps returning <= 1 segment, keeps accumulating audio until this cap and then emits
/// whatever is available to avoid unbounded memory growth.
const DEFAULT_MAX_BUFFER_SECONDS: usize = 30;

/// Max exponential backoff when Whisper makes no progress (in multiples of `min_window_samples`).
const MAX_BACKOFF_SHIFT: u32 = 4; // up to 16x

/// A streaming `SamplesSink` that incrementally emits Whisper segments as audio arrives.
pub(crate) struct BufferedSegmentTranscriber<'a> {
    ctx: &'a WhisperContext,
    opts: &'a Opts,
    encoder: &'a mut dyn SegmentEncoder,
    vad_model_path: Option<&'a str>,

    min_window_samples: usize,
    max_window_samples: usize,
    next_infer_at_samples: usize,
    no_progress_runs: u32,

    // Language whisper settled on for this stream, so later windows do not re-detect it.
    pinned_language: Option<String>,

    // Backing buffer for decoded samples. Uses an index (`head`) instead of draining on every
    // segment so advancing is cheap; occasionally compacts to keep memory usage reasonable.
    samples: Vec<f32>,
    head: usize,

    // Total number of samples advanced past since the beginning of the stream.
    advanced_samples: usize,
}

impl<'a> BufferedSegmentTranscriber<'a> {
    pub(crate) fn new(
        ctx: &'a WhisperContext,
        opts: &'a Opts,
        encoder: &'a mut dyn SegmentEncoder,
        vad_model_path: Option<&'a str>,
    ) -> Self {
        let min_window_seconds = opts.incremental_min_window_seconds.max(1);
        let min_window_samples = TARGET_SAMPLE_RATE as usize * min_window_seconds;
        let max_window_samples = TARGET_SAMPLE_RATE as usize * DEFAULT_MAX_BUFFER_SECONDS;
        Self {
            ctx,
            opts,
            encoder,
            vad_model_path,
            min_window_samples,
            max_window_samples,
            next_infer_at_samples: min_window_samples,
            no_progress_runs: 0,
            pinned_language: None,
            samples: Vec::new(),
            head: 0,
            advanced_samples: 0,
        }
    }

    pub(crate) fn finish(&mut self) -> Result<()> {
        let _ = self.process_available(true)?;
        self.samples.clear();
        self.head = 0;
        Ok(())
    }

    fn window(&self) -> &[f32] {
        &self.samples[self.head..]
    }

    fn window_len(&self) -> usize {
        self.samples.len().saturating_sub(self.head)
    }

    fn maybe_compact(&mut self) {
        if self.head == 0 {
            return;
        }

        // Compact when either:
        // - at least 1s of audio has been consumed, or
        // - the head is past half the buffer
        let should_compact =
            self.head >= TARGET_SAMPLE_RATE as usize || self.head >= self.samples.len() / 2;
        if should_compact {
            self.samples.drain(..self.head);
            self.head = 0;
        }
    }

    fn process_available(&mut self, end_of_stream: bool) -> Result<Progress> {
        let win_len = self.window_len();
        if win_len == 0 {
            return Ok(Progress::NoOp);
        }

        if !end_of_stream && win_len < self.min_window_samples {
            return Ok(Progress::NoOp);
        }

        // Avoid re-running Whisper on every tiny incoming chunk: only re-run once the window
        // has grown by ~1s since the last attempt (or when flushing).
        let force_flush = end_of_stream || win_len >= self.max_window_samples;
        if !force_flush && win_len < self.next_infer_at_samples {
            return Ok(Progress::NoOp);
        }

        let language_override = if self.opts.resolved_language().detect_per_window {
            None
        } else {
            self.pinned_language.as_deref()
        };
        let (state, language_code) = run_whisper_full(
            self.ctx,
            self.opts,
            self.window(),
            language_override,
            self.vad_model_path,
        )?;
        let n_segments_i32 = state.full_n_segments();
        if !self.opts.resolved_language().detect_per_window {
            self.pinned_language =
                pin_language(self.pinned_language.take(), &language_code, n_segments_i32);
        }
        if debug_enabled() {
            eprintln!(
                "sawti-debug: window={:.2}s force_flush={force_flush} language={language_code} segments={n_segments_i32}",
                win_len as f32 / TARGET_SAMPLE_RATE as f32
            );
        }
        if n_segments_i32 <= 0 {
            if !force_flush {
                self.no_progress_runs = self.no_progress_runs.saturating_add(1);
                self.next_infer_at_samples = next_infer_threshold(
                    win_len,
                    self.min_window_samples,
                    self.max_window_samples,
                    self.no_progress_runs,
                );
            }
            return Ok(Progress::NoOp);
        }
        let n_segments: usize = n_segments_i32
            .try_into()
            .context("whisper returned a negative segment count")?;

        // Finalization rule:
        // - If Whisper produced >= 2 segments, treat all but the last as "final".
        // - At end-of-stream (or max-buffer cap), flush everything available.
        // - If emit_single_segments is enabled, also emit when there's exactly 1 segment.
        let emit_count = if force_flush {
            n_segments
        } else if n_segments >= 2 {
            n_segments - 1
        } else if n_segments == 1 && self.opts.emit_single_segments {
            1
        } else {
            0
        };

        if emit_count == 0 {
            self.no_progress_runs = self.no_progress_runs.saturating_add(1);
            self.next_infer_at_samples = next_infer_threshold(
                win_len,
                self.min_window_samples,
                self.max_window_samples,
                self.no_progress_runs,
            );
            return Ok(Progress::NoOp);
        }

        let offset_seconds = self.advanced_samples as f32 / TARGET_SAMPLE_RATE as f32;

        for segment_idx in 0..emit_count {
            let whisper_segment = state
                .get_segment(segment_idx as i32)
                .with_context(|| format!("whisper segment {segment_idx} was missing"))?;

            let no_speech_probability = whisper_segment.no_speech_probability();
            let mut segment = to_segment(whisper_segment, &language_code)?;
            if debug_enabled() {
                eprintln!(
                    "sawti-debug: segment={segment_idx} no_speech={no_speech_probability:.3} start={:.2}s end={:.2}s text={:?}",
                    segment.start_seconds, segment.end_seconds, segment.text
                );
            }
            apply_time_offset(&mut segment, offset_seconds);
            self.encoder
                .write_segment(&segment)
                .map_err(anyhow::Error::new)?;
        }

        // Advance by the end timestamp of the last emitted segment.
        let last_emitted_idx = emit_count - 1;
        let last_emitted = state
            .get_segment(last_emitted_idx as i32)
            .with_context(|| format!("whisper segment {last_emitted_idx} was missing"))?;
        let end_samples = segment_end_samples(last_emitted.end_timestamp(), win_len)?;

        if end_of_stream {
            // End-of-stream flush is a single inference pass: emit what Whisper produced and
            // consume the entire remaining window to avoid repeatedly re-running on the tail.
            self.head = self.samples.len();
            self.advanced_samples += win_len;
        } else {
            self.head += end_samples;
            self.advanced_samples += end_samples;
            self.maybe_compact();
        }
        self.no_progress_runs = 0;

        // After emitting (and advancing), wait for more audio before running Whisper again,
        // unless flushing (finish() will call this again until no progress).
        if !force_flush {
            self.next_infer_at_samples = self.window_len() + self.min_window_samples;
        } else {
            self.next_infer_at_samples = self.min_window_samples;
        }

        Ok(Progress::Advanced)
    }
}

impl SamplesSink for BufferedSegmentTranscriber<'_> {
    fn on_samples(&mut self, samples_16k_mono: &[f32]) -> Result<bool> {
        self.samples.extend_from_slice(samples_16k_mono);
        let _ = self.process_available(false)?;
        Ok(true)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Progress {
    NoOp,
    Advanced,
}

fn next_infer_threshold(
    current_len: usize,
    min_window_samples: usize,
    max_window_samples: usize,
    no_progress_runs: u32,
) -> usize {
    let shift = no_progress_runs.saturating_sub(1).min(MAX_BACKOFF_SHIFT);
    let step = min_window_samples.saturating_mul(1usize << shift);
    let proposed = current_len.saturating_add(step);
    // Don't schedule beyond the forced flush boundary; once reached, `force_flush` handles it.
    proposed.min(max_window_samples)
}

fn segment_end_samples(end_timestamp_cs: i64, available_samples: usize) -> Result<usize> {
    ensure!(
        end_timestamp_cs >= 0,
        "whisper returned negative end timestamp: {end_timestamp_cs}"
    );
    let end_timestamp_cs: usize = end_timestamp_cs
        .try_into()
        .context("whisper end timestamp did not fit in usize")?;

    // Whisper timestamps are centiseconds (1/100s).
    let mut end_samples = end_timestamp_cs.saturating_mul(TARGET_SAMPLE_RATE as usize) / 100;

    // Avoid infinite loops if whisper returns a degenerate segment.
    if end_samples == 0 {
        end_samples = 1;
    }
    if end_samples > available_samples {
        end_samples = available_samples;
    }

    Ok(end_samples)
}

fn apply_time_offset(segment: &mut crate::segments::Segment, offset_seconds: f32) {
    segment.start_seconds += offset_seconds;
    segment.end_seconds += offset_seconds;
    for token in &mut segment.tokens {
        token.start_seconds += offset_seconds;
        token.end_seconds += offset_seconds;
    }
}

/// Keep the first language whisper settled on once a pass produced a segment.
///
/// Whisper detects a language per pass, and on a one- or two-second window that detection is
/// unreliable: a short Arabic clip was detected as Indonesian, Tamil and English on successive
/// windows. Re-detecting on every window makes the transcript depend on whichever window happened
/// to be lucky, so the first pass that actually produced text pins the language for the rest of
/// the stream. `MixedBySegment` opts out and keeps detecting per window.
fn pin_language(current: Option<String>, detected: &str, segments: i32) -> Option<String> {
    let undetermined = detected == super::segments::UNDETERMINED_LANGUAGE_CODE;
    if current.is_some() || segments <= 0 || undetermined {
        return current;
    }

    Some(detected.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pins_the_language_of_the_first_pass_that_produced_text() {
        let pinned = pin_language(None, "ar", 1);

        assert_eq!(pinned.as_deref(), Some("ar"));
    }

    #[test]
    fn keeps_the_pinned_language_when_a_later_pass_detects_another_one() {
        let pinned = pin_language(Some("ar".to_owned()), "en", 2);

        assert_eq!(pinned.as_deref(), Some("ar"));
    }

    #[test]
    fn does_not_pin_a_language_from_a_pass_without_segments() {
        // Regression: short windows produced no text but still reported a detected language, and
        // pinning it made the rest of the file use the wrong one.
        let pinned = pin_language(None, "id", 0);

        assert!(pinned.is_none());
    }

    #[test]
    fn does_not_pin_an_undetermined_language() {
        let pinned = pin_language(None, super::super::segments::UNDETERMINED_LANGUAGE_CODE, 1);

        assert!(pinned.is_none());
    }
}
