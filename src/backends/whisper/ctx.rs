use anyhow::{Context, Result};
use whisper_rs::{
    DtwMode, DtwModelPreset, DtwParameters, WhisperContext, WhisperContextParameters,
};

use super::logging::init_whisper_logging;

/// Default DTW scratch memory (128 MiB), matching whisper.cpp's own default.
const DTW_MEM_SIZE: usize = 1024 * 1024 * 128;

/// Load a Whisper model and return an initialized `WhisperContext`.
///
/// `enable_dtw` turns on token-level Dynamic Time Warping alignment when the
/// model filename matches a preset whisper.cpp ships (the turbo and large
/// families included). DTW needs token timestamps at inference time, which
/// scribble always requests.
pub fn get_context(model_path: &str, enable_dtw: bool) -> Result<WhisperContext> {
    init_whisper_logging();

    let mut ctx_params = WhisperContextParameters::default();

    if enable_dtw && let Some(preset) = dtw_preset_for_path(model_path) {
        ctx_params.dtw_parameters(DtwParameters {
            mode: DtwMode::ModelPreset {
                model_preset: preset,
            },
            dtw_mem_size: DTW_MEM_SIZE,
        });
    }

    let ctx = WhisperContext::new_with_params(model_path, ctx_params)
        .with_context(|| format!("failed to load model from path: {model_path}"))?;

    Ok(ctx)
}

/// Pick the DTW alignment preset that matches a ggml model filename.
///
/// Returns `None` for quantized or renamed files whose layer/head layout is not
/// one of the presets whisper.cpp knows; DTW is then simply left off.
pub(crate) fn dtw_preset_for_path(model_path: &str) -> Option<DtwModelPreset> {
    let name = std::path::Path::new(model_path)
        .file_name()?
        .to_str()?
        .to_ascii_lowercase();

    // Quantized variants are not part of the preset table.
    if name.contains("-q5") || name.contains("-q8") || name.contains("-q4") {
        return None;
    }

    if name.contains("large-v3-turbo") {
        Some(DtwModelPreset::LargeV3Turbo)
    } else if name.contains("large-v3") {
        Some(DtwModelPreset::LargeV3)
    } else if name.contains("large-v2") {
        Some(DtwModelPreset::LargeV2)
    } else if name.contains("large-v1") {
        Some(DtwModelPreset::LargeV1)
    } else if name.contains("medium.en") {
        Some(DtwModelPreset::MediumEn)
    } else if name.contains("medium") {
        Some(DtwModelPreset::Medium)
    } else if name.contains("small.en") {
        Some(DtwModelPreset::SmallEn)
    } else if name.contains("small") {
        Some(DtwModelPreset::Small)
    } else if name.contains("base.en") {
        Some(DtwModelPreset::BaseEn)
    } else if name.contains("base") {
        Some(DtwModelPreset::Base)
    } else if name.contains("tiny.en") {
        Some(DtwModelPreset::TinyEn)
    } else if name.contains("tiny") {
        Some(DtwModelPreset::Tiny)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_turbo_and_large_presets() {
        assert!(matches!(
            dtw_preset_for_path("/models/ggml-large-v3-turbo.bin"),
            Some(DtwModelPreset::LargeV3Turbo)
        ));
        assert!(matches!(
            dtw_preset_for_path("ggml-large-v3.bin"),
            Some(DtwModelPreset::LargeV3)
        ));
        assert!(matches!(
            dtw_preset_for_path("ggml-tiny.en.bin"),
            Some(DtwModelPreset::TinyEn)
        ));
    }

    #[test]
    fn skips_quantized_and_unknown_models() {
        assert!(dtw_preset_for_path("ggml-large-v3-turbo-q8_0.bin").is_none());
        assert!(dtw_preset_for_path("my-finetuned-model.bin").is_none());
        assert!(dtw_preset_for_path("ggml-silero-v6.2.0.bin").is_none());
    }
}
