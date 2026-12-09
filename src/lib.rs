//! `sawti` — a small, focused transcription library with a pluggable ASR backend.
//!
//! # Overview
//!
//! Sawti provides a clean, idiomatic Rust API for audio transcription,
//! designed to work equally well in CLI tools and long-running services.
//!
//! At a high level, Sawti wires together:
//! - Media demuxing and audio decoding (via Symphonia)
//! - Audio normalization and resampling (mono, 16 kHz)
//! - Voice activity detection (Silero VAD, timeline preserving)
//! - Backend inference (built-in Whisper backend available)
//! - Pluggable output encoders (JSON, WebVTT, SubRip, plain text)
//!
//! The library emphasizes:
//! - Explicit control flow
//! - Streaming-friendly design
//! - Clear separation of concerns
//! - Minimal surprises for callers
//!
//! Most consumers should start with [`crate::Sawti`].

// ─────────────────────────────────────────────────────────────────────────────
// High-level API
// ─────────────────────────────────────────────────────────────────────────────

mod backend;
mod backends;
mod error;
mod opts;
mod sawti;
mod vad;

// ─────────────────────────────────────────────────────────────────────────────
// Transcription core
// ─────────────────────────────────────────────────────────────────────────────

mod segments;
mod token;

// ─────────────────────────────────────────────────────────────────────────────
// Audio preprocessing pipeline
// ─────────────────────────────────────────────────────────────────────────────

mod audio_pipeline;
mod decode;
mod decoder;
mod demux;
#[cfg(test)]
mod wav;

// ─────────────────────────────────────────────────────────────────────────────
// Language + subtitle shaping
// ─────────────────────────────────────────────────────────────────────────────

pub mod bidi;
mod language;
mod subtitle_segmenter;

// ─────────────────────────────────────────────────────────────────────────────
// Output encoding
// ─────────────────────────────────────────────────────────────────────────────

mod json_array_encoder;
mod output_type;
mod segment_encoder;
mod srt_encoder;
mod txt_encoder;
mod vtt_encoder;

// ─────────────────────────────────────────────────────────────────────────────
// Infrastructure
// ─────────────────────────────────────────────────────────────────────────────

mod logging;

/// Internal adapters used to keep the high-level transcription loop linear and explicit.
pub(crate) mod samples_rx;

pub use crate::backend::{Backend, BackendStream};
pub use crate::backends::whisper::{WhisperBackend, WhisperBackendOptions};
pub use crate::error::{Error, Result};
pub use crate::json_array_encoder::JsonArrayEncoder;
pub use crate::language::{DEFAULT_MIXED_PROMPT, LanguageMode, LanguageSettings, ResolvedLanguage};
pub use crate::logging::init as init_logging;
pub use crate::opts::Opts;
pub use crate::output_type::OutputType;
pub use crate::sawti::Sawti;
pub use crate::segment_encoder::SegmentEncoder;
pub use crate::segments::Segment;
pub use crate::srt_encoder::{SrtEncoder, format_timestamp_srt};
pub use crate::subtitle_segmenter::{SegmenterConfig, split_segment};
pub use crate::token::Token;
pub use crate::txt_encoder::TxtEncoder;
pub use crate::vtt_encoder::VttEncoder;
