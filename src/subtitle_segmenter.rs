//! Subtitle re-segmentation from word-level timestamps.
//!
//! Whisper segments are sized for ASR quality, not for reading: they can run for
//! 15 seconds and hold 25 words. Subtitle cues need to be short and to break on
//! word boundaries so the text changes exactly when the speaker says it.
//!
//! [`SegmenterConfig`] controls the split; [`split_segment`] turns one ASR
//! segment (with token timestamps) into one or more cue-sized segments.

use crate::segments::Segment;
use crate::token::Token;

/// Cue sizing rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SegmenterConfig {
    /// Maximum words in one cue.
    pub max_words_per_line: usize,
    /// Maximum characters in one cue.
    pub max_chars_per_line: usize,
    /// Maximum cue duration in milliseconds.
    pub max_duration_ms: u64,
}

impl Default for SegmenterConfig {
    fn default() -> Self {
        Self {
            max_words_per_line: 7,
            max_chars_per_line: 42,
            max_duration_ms: 4000,
        }
    }
}

impl SegmenterConfig {
    /// Clamp zero values to something usable so a bad flag cannot produce empty cues.
    pub fn sanitized(self) -> Self {
        Self {
            max_words_per_line: self.max_words_per_line.max(1),
            max_chars_per_line: self.max_chars_per_line.max(1),
            max_duration_ms: self.max_duration_ms.max(1),
        }
    }
}

/// A word with its own timing, derived from whisper tokens.
#[derive(Debug, Clone, PartialEq)]
struct Word {
    text: String,
    start: f32,
    end: f32,
}

/// True for whisper control tokens such as `[_BEG_]` or `[_TT_50]`.
///
/// Timestamp tokens end in the digits of the timestamp, not in `_]`, so the
/// closing bracket alone marks the token.
fn is_control_token(text: &str) -> bool {
    let text = text.trim();
    text.starts_with("[_") && text.ends_with(']')
}

/// Merge tokens into words.
///
/// Whisper emits sub-word tokens where a leading space marks a new word. Tokens
/// without a leading space are glued to the previous word and their timings are
/// folded in.
fn words_from_tokens(tokens: &[Token]) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();

    for token in tokens {
        if is_control_token(&token.text) {
            continue;
        }

        let starts_word = token.text.starts_with(' ');
        let piece = token.text.trim_start();

        if piece.is_empty() {
            continue;
        }

        match words.last_mut() {
            Some(word) if !starts_word => {
                word.text.push_str(piece);
                word.end = word.end.max(token.end_seconds);
                if token.start_seconds > 0.0 && token.start_seconds < word.start {
                    word.start = token.start_seconds;
                }
            }
            _ => words.push(Word {
                text: piece.to_owned(),
                start: token.start_seconds,
                end: token.end_seconds,
            }),
        }
    }

    words
}

/// Split one segment into cue-sized segments.
///
/// Segments without token timestamps are returned unchanged: without word
/// timings there is nothing to align a split to.
pub fn split_segment(segment: &Segment, config: &SegmenterConfig) -> Vec<Segment> {
    let config = config.sanitized();
    let words = words_from_tokens(&segment.tokens);

    if words.is_empty() {
        return vec![segment.clone()];
    }

    let mut cues: Vec<Segment> = Vec::new();
    let mut current: Vec<&Word> = Vec::new();
    let mut current_chars = 0usize;

    let flush = |current: &mut Vec<&Word>, current_chars: &mut usize, cues: &mut Vec<Segment>| {
        if current.is_empty() {
            return;
        }

        let text = current
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");

        let start = current
            .first()
            .map(|w| w.start)
            .unwrap_or(segment.start_seconds);
        let end = current.last().map(|w| w.end).unwrap_or(segment.end_seconds);

        cues.push(Segment {
            start_seconds: start.clamp(segment.start_seconds, segment.end_seconds.max(start)),
            end_seconds: end.clamp(start, segment.end_seconds.max(end)),
            text,
            tokens: Vec::new(),
            language_code: segment.language_code.clone(),
            next_speaker_turn: false,
        });

        current.clear();
        *current_chars = 0;
    };

    for word in &words {
        let word_chars = word.text.chars().count();
        let extra = if current.is_empty() { 0 } else { 1 };
        let projected_chars = current_chars + word_chars + extra;

        let projected_duration_ms = current
            .first()
            .map(|first| ((word.end - first.start).max(0.0) * 1000.0) as u64)
            .unwrap_or(0);

        let exceeds_words = current.len() + 1 > config.max_words_per_line;
        let exceeds_chars = projected_chars > config.max_chars_per_line;
        let exceeds_duration =
            !current.is_empty() && projected_duration_ms > config.max_duration_ms;

        if !current.is_empty() && (exceeds_words || exceeds_chars || exceeds_duration) {
            flush(&mut current, &mut current_chars, &mut cues);
        }

        current.push(word);
        current_chars += word_chars + extra;
    }

    flush(&mut current, &mut current_chars, &mut cues);

    // Carry the speaker-turn marker onto the last cue of the group.
    if let Some(last) = cues.last_mut() {
        last.next_speaker_turn = segment.next_speaker_turn;
    }

    cues
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(text: &str, start: f32, end: f32) -> Token {
        Token {
            text: text.to_owned(),
            start_seconds: start,
            end_seconds: end,
            probability: 1.0,
        }
    }

    fn segment_with(tokens: Vec<Token>) -> Segment {
        let start = tokens.first().map(|t| t.start_seconds).unwrap_or(0.0);
        let end = tokens.last().map(|t| t.end_seconds).unwrap_or(0.0);
        Segment {
            start_seconds: start,
            end_seconds: end,
            text: tokens.iter().map(|t| t.text.as_str()).collect(),
            tokens,
            language_code: "en".to_owned(),
            next_speaker_turn: false,
        }
    }

    #[test]
    fn splits_on_max_words() {
        let tokens = (0..10)
            .map(|i| token(&format!(" w{i}"), i as f32 * 0.5, i as f32 * 0.5 + 0.4))
            .collect();
        let config = SegmenterConfig {
            max_words_per_line: 3,
            max_chars_per_line: 200,
            max_duration_ms: 60_000,
        };

        let cues = split_segment(&segment_with(tokens), &config);
        assert_eq!(cues.len(), 4);
        assert_eq!(cues[0].text, "w0 w1 w2");
        assert_eq!(cues[3].text, "w9");
    }

    #[test]
    fn splits_on_max_chars() {
        let tokens = vec![
            token(" supercalifragilistic", 0.0, 0.5),
            token(" expialidocious", 0.5, 1.0),
            token(" word", 1.0, 1.5),
        ];
        let config = SegmenterConfig {
            max_words_per_line: 20,
            max_chars_per_line: 25,
            max_duration_ms: 60_000,
        };

        let cues = split_segment(&segment_with(tokens), &config);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].text, "supercalifragilistic");
        assert_eq!(cues[1].text, "expialidocious word");
    }

    #[test]
    fn splits_on_max_duration() {
        let tokens = vec![
            token(" one", 0.0, 2.5),
            token(" two", 2.5, 5.0),
            token(" three", 5.0, 7.5),
        ];
        let config = SegmenterConfig {
            max_words_per_line: 20,
            max_chars_per_line: 200,
            max_duration_ms: 3000,
        };

        let cues = split_segment(&segment_with(tokens), &config);
        assert_eq!(cues.len(), 3);
        assert_eq!(cues[0].start_seconds, 0.0);
        assert_eq!(cues[0].end_seconds, 2.5);
    }

    #[test]
    fn cue_times_come_from_word_times() {
        let tokens = vec![
            token(" hello", 1.0, 1.4),
            token(" there", 1.4, 1.9),
            token(" friend", 2.2, 2.8),
        ];
        let config = SegmenterConfig {
            max_words_per_line: 2,
            max_chars_per_line: 200,
            max_duration_ms: 60_000,
        };

        let cues = split_segment(&segment_with(tokens), &config);
        assert_eq!(cues.len(), 2);
        assert_eq!((cues[0].start_seconds, cues[0].end_seconds), (1.0, 1.9));
        assert_eq!((cues[1].start_seconds, cues[1].end_seconds), (2.2, 2.8));
    }

    #[test]
    fn subword_tokens_join_into_one_word() {
        let tokens = vec![
            token(" tran", 0.0, 0.3),
            token("scrip", 0.3, 0.6),
            token("tion", 0.6, 0.9),
            token(" works", 0.9, 1.4),
        ];
        let config = SegmenterConfig::default();
        let cues = split_segment(&segment_with(tokens), &config);
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].text, "transcription works");
    }

    #[test]
    fn control_tokens_are_dropped() {
        let tokens = vec![
            token("[_BEG_]", 0.0, 0.0),
            token(" hi", 0.1, 0.4),
            token("[_TT_50]", 0.4, 0.4),
        ];
        let cues = split_segment(&segment_with(tokens), &SegmenterConfig::default());
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].text, "hi");
    }

    #[test]
    fn segment_without_tokens_is_returned_unchanged() {
        let segment = Segment {
            start_seconds: 1.0,
            end_seconds: 2.0,
            text: "no tokens here".to_owned(),
            tokens: Vec::new(),
            language_code: "ar".to_owned(),
            next_speaker_turn: true,
        };
        let cues = split_segment(&segment, &SegmenterConfig::default());
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].text, "no tokens here");
        assert_eq!(cues[0].start_seconds, 1.0);
    }

    #[test]
    fn speaker_turn_marker_moves_to_last_cue() {
        let tokens = (0..4)
            .map(|i| token(&format!(" w{i}"), i as f32, i as f32 + 0.5))
            .collect();
        let mut segment = segment_with(tokens);
        segment.next_speaker_turn = true;

        let config = SegmenterConfig {
            max_words_per_line: 2,
            ..SegmenterConfig::default()
        };
        let cues = split_segment(&segment, &config);
        assert_eq!(cues.len(), 2);
        assert!(!cues[0].next_speaker_turn);
        assert!(cues[1].next_speaker_turn);
    }

    #[test]
    fn zero_limits_are_sanitized() {
        let tokens = vec![token(" a", 0.0, 0.5), token(" b", 0.5, 1.0)];
        let config = SegmenterConfig {
            max_words_per_line: 0,
            max_chars_per_line: 0,
            max_duration_ms: 0,
        };
        let cues = split_segment(&segment_with(tokens), &config);
        assert_eq!(cues.len(), 2);
    }
}
