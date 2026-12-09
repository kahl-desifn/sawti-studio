use std::sync::Once;

/// Whether per-window whisper diagnostics are on.
///
/// Set `SAWTI_DEBUG_WHISPER=1` to print one line per whisper pass (window length, whether it
/// was an end-of-stream flush, the language whisper used, how many segments came back) and one
/// line per segment with its `no_speech` probability and text. This is the only way to see why a
/// pass produced nothing: the shipped build silences whisper.cpp's own log stream.
pub fn debug_enabled() -> bool {
    use std::sync::OnceLock;

    static ENABLED: OnceLock<bool> = OnceLock::new();

    *ENABLED.get_or_init(|| {
        matches!(
            std::env::var("SAWTI_DEBUG_WHISPER").ok().as_deref(),
            Some("1") | Some("true") | Some("yes")
        )
    })
}

/// Ensure whisper logging is configured exactly once for the lifetime of the process.
///
/// Routes whisper.cpp and GGML logs through whisper-rs's logging hooks. sawti enables
/// neither the `log_backend` nor `tracing_backend` feature on whisper-rs, so the hooks
/// compile down to no-ops and the logs are silenced. This is the same observable behavior
/// as the previous no-op `whisper_log_set` callback: whisper.cpp's `whisper_log_set`
/// internally forwards to `ggml_log_set`, so both the old and new paths silence the
/// whisper *and* GGML log streams.
pub fn init_whisper_logging() {
    static INIT: Once = Once::new();

    INIT.call_once(|| {
        whisper_rs::install_logging_hooks();
    });
}
