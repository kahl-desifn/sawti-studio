use anyhow::{Context, Result};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperSegment, WhisperState};

use crate::language::ResolvedLanguage;
use crate::opts::Opts;
use crate::segments::Segment;
use crate::token::centiseconds_to_seconds;

use super::token::tokens_from_segment;

/// Placeholder language code for segments whose language could not be resolved.
pub(super) const UNDETERMINED_LANGUAGE_CODE: &str = "und";

/// Emit every segment produced by one `whisper_full` pass.
pub(super) fn emit_segments(
    ctx: &WhisperContext,
    opts: &Opts,
    samples: &[f32],
    vad_model_path: Option<&str>,
    on_segment: &mut dyn FnMut(&Segment) -> Result<()>,
) -> Result<()> {
    let (state, language_code) = run_whisper_full(ctx, opts, samples, None, vad_model_path)?;
    for whisper_segment in state.as_iter() {
        let segment = to_segment(whisper_segment, &language_code)?;
        on_segment(&segment)?;
    }
    Ok(())
}

/// Convert a whisper segment into sawti's [`Segment`].
pub(super) fn to_segment(segment: WhisperSegment, language_code: &str) -> Result<Segment> {
    let text = segment
        .to_str()
        .context("failed to get segment text")?
        .to_owned();

    let tokens = tokens_from_segment(&segment)?;

    // Prefer token-derived timing when available to avoid long segments that include
    // leading/trailing silence. Fall back to whisper’s segment-level timestamps when token
    // timing is unavailable.
    let (start_seconds, end_seconds) = segment_seconds_from_tokens_or_fallback(&segment, &tokens);

    Ok(Segment {
        start_seconds,
        end_seconds,
        text,
        tokens,
        language_code: language_code.to_owned(),
        next_speaker_turn: segment.next_segment_speaker_turn(),
    })
}

fn segment_seconds_from_tokens_or_fallback(
    segment: &WhisperSegment,
    tokens: &[crate::token::Token],
) -> (f32, f32) {
    let mut min_start: Option<f32> = None;
    let mut max_end: Option<f32> = None;

    for token in tokens {
        // Filter out whisper special/control tokens (commonly formatted like `[_BEG_]`, `[_TT_50]`).
        let control = token.text.trim();
        if control.starts_with("[_") && control.ends_with(']') {
            continue;
        }

        // Skip tokens with unknown timestamps (whisper uses -1, clamped to 0.0).
        if token.start_seconds <= 0.0 && token.end_seconds <= 0.0 {
            continue;
        }

        min_start = Some(min_start.map_or(token.start_seconds, |v| v.min(token.start_seconds)));
        max_end = Some(max_end.map_or(token.end_seconds, |v| v.max(token.end_seconds)));
    }

    match (min_start, max_end) {
        (Some(s), Some(e)) if e >= s => (s, e),
        _ => (
            centiseconds_to_seconds(segment.start_timestamp()),
            centiseconds_to_seconds(segment.end_timestamp()),
        ),
    }
}

/// Split a resolved language into the two values whisper.cpp wants.
///
/// whisper.cpp detects the language on its own whenever it is given `"auto"` (or
/// nothing at all), so detection never needs `detect_language`. Turning that flag
/// on makes this whisper build emit no segments at all, even with the language
/// left unset, which is why every request without a pinned language produced
/// zero cues.
fn language_params(language: &ResolvedLanguage) -> (Option<&str>, bool) {
    let code = language.language.as_deref().unwrap_or("auto");
    (Some(code), false)
}

fn build_full_params<'a>(
    opts: &Opts,
    language: &'a ResolvedLanguage,
    vad_model_path: Option<&'a str>,
) -> FullParams<'a, 'a> {
    let mut params = FullParams::new(SamplingStrategy::BeamSearch {
        beam_size: 5,
        patience: 1.0,
    });

    params.set_n_threads(num_cpus::get() as i32);
    params.set_translate(opts.enable_translate_to_english);
    let (pinned_language, detect_language) = language_params(language);
    params.set_language(pinned_language);
    params.set_detect_language(detect_language);
    if let Some(prompt) = language.initial_prompt.as_deref() {
        params.set_initial_prompt(prompt);
    }
    params.set_no_context(true);
    params.set_single_segment(false);

    params.set_print_progress(false);
    params.set_print_special(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);

    // Word-level timing powers subtitle re-segmentation and DTW alignment.
    params.set_token_timestamps(true);

    // Let whisper.cpp find the speech itself. It slices silence out before decoding
    // and keeps timestamps on the original timeline, which the attenuating VAD
    // stream in `crate::vad` cannot do without a mapping.
    if let Some(vad_model_path) = vad_model_path {
        params.set_vad_model_path(Some(vad_model_path));
        params.enable_vad(true);
    }

    params
}

/// Run one `whisper_full` pass and report the language code it settled on.
///
/// The code is the pinned language when one was requested, otherwise whatever
/// whisper detected for this window (which is what makes `MixedBySegment` work).
///
/// `language_override` pins a language that an earlier pass settled on, so a short window cannot
/// re-detect it as something else.
pub(super) fn run_whisper_full<'a>(
    ctx: &WhisperContext,
    opts: &Opts,
    samples: &[f32],
    language_override: Option<&str>,
    vad_model_path: Option<&'a str>,
) -> Result<(WhisperState, String)> {
    let mut language = opts.resolved_language();
    if let Some(pinned) = language_override {
        language.language = Some(pinned.to_owned());
    }
    let params = build_full_params(opts, &language, vad_model_path);

    let mut state = ctx
        .create_state()
        .context("failed to create whisper state")?;

    state
        .full(params, samples)
        .context("failed to run whisper full()")?;

    // "auto" is not a pinned language: report the code whisper actually picked.
    let code = match language.language.as_deref() {
        Some(pinned) if !is_auto_language(pinned) => pinned.to_owned(),
        _ => detected_language_code(&state),
    };

    Ok((state, code))
}

/// Whether a language hint asks whisper to detect the language itself.
pub(super) fn is_auto_language(language: &str) -> bool {
    language.eq_ignore_ascii_case("auto")
}

/// Map whisper's detected language id to an ISO code.
fn detected_language_code(state: &WhisperState) -> String {
    let id = state.full_lang_id_from_state();
    whisper_rs::get_lang_str(id)
        .map(str::to_owned)
        .unwrap_or_else(|| UNDETERMINED_LANGUAGE_CODE.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::LanguageMode;

    #[test]
    fn auto_language_asks_whisper_for_auto_without_the_detect_flag() {
        // Regression: detect_language=true made whisper emit nothing, so the
        // default (no language) and mixed-segment requests returned zero cues.
        let language = ResolvedLanguage {
            language: Some("auto".to_owned()),
            initial_prompt: None,
            detect_per_window: true,
        };
        assert_eq!(language_params(&language), (Some("auto"), false));
    }

    #[test]
    fn missing_language_still_asks_whisper_for_auto() {
        let language = ResolvedLanguage {
            language: None,
            initial_prompt: None,
            detect_per_window: true,
        };
        assert_eq!(language_params(&language), (Some("auto"), false));
    }

    #[test]
    fn pinned_language_is_sent_unchanged() {
        let language = ResolvedLanguage {
            language: Some("ar".to_owned()),
            initial_prompt: None,
            detect_per_window: false,
        };
        assert_eq!(language_params(&language), (Some("ar"), false));
    }

    #[test]
    fn mixed_code_switch_resolves_to_arabic_with_bilingual_prompt() {
        let opts = Opts {
            language_mode: Some(LanguageMode::MixedCodeSwitch),
            ..Opts::default()
        };
        let language = opts.resolved_language();
        assert_eq!(language.language.as_deref(), Some("ar"));
        assert!(
            language
                .initial_prompt
                .unwrap_or_default()
                .contains("anatomy")
        );
    }

    #[test]
    fn arabic_mode_sends_no_prompt() {
        let opts = Opts {
            language_mode: Some(LanguageMode::Arabic),
            ..Opts::default()
        };
        let language = opts.resolved_language();
        assert_eq!(language.language.as_deref(), Some("ar"));
        assert!(language.initial_prompt.is_none());
    }

    #[test]
    fn mixed_by_segment_detects_per_window() {
        let opts = Opts {
            language_mode: Some(LanguageMode::MixedBySegment),
            ..Opts::default()
        };
        let language = opts.resolved_language();
        assert_eq!(language.language.as_deref(), Some("auto"));
        assert!(language.detect_per_window);
    }

    #[test]
    fn user_prompt_is_forwarded_verbatim() {
        let opts = Opts {
            initial_prompt: Some("mitral valve prolapse".to_owned()),
            ..Opts::default()
        };
        assert_eq!(
            opts.resolved_language().initial_prompt.as_deref(),
            Some("mitral valve prolapse")
        );
    }
}
