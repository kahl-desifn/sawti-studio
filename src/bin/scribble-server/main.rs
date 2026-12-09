use anyhow::{Context, Result, anyhow};
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Multipart, Path as UrlPath, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::from_fn;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::Parser;
use futures_util::stream::BoxStream;
use futures_util::{StreamExt, TryStreamExt};
use serde::{Deserialize, Serialize};
use std::io::Cursor;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use symphonia::core::io::ReadOnlySource;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use tokio::signal;
use tokio::sync::{Semaphore, oneshot};
use tokio_util::io::{ReaderStream, SyncIoBridge};
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::{DefaultMakeSpan, DefaultOnFailure, DefaultOnResponse, TraceLayer};
use tracing::{Level, error, info, warn};

mod assets;
mod browser;
mod fetch;
mod jobs;
mod metrics;
mod models;

use jobs::{Cue, ExportFormat, JobData, JobEncoder, JobSnapshot, JobState, JobStore};
use scribble::{LanguageMode, Opts, OutputType, Scribble, SegmenterConfig, WhisperBackend};

type BodyDataStream = BoxStream<'static, std::result::Result<Bytes, axum::Error>>;

/// How long a finished job stays in memory before it is dropped.
const JOB_RETENTION: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Parser, Debug)]
#[command(name = "scribble-server")]
#[command(about = "HTTP server and local studio UI for audio/video transcription")]
struct Params {
    /// Path(s) to whisper.cpp model file(s) (e.g. `ggml-large-v3.bin`).
    ///
    /// When omitted, models are looked up in `--models-dir`, then in `models/`
    /// next to the executable, then in `models/` under the working directory.
    #[arg(short = 'm', long = "model", num_args = 1..)]
    model_paths: Vec<String>,

    /// Path to a Silero VAD model file.
    ///
    /// When omitted, a `*silero*.bin` file from the models directory is used.
    #[arg(short = 'v', long = "vad-model")]
    vad_model_path: Option<String>,

    /// Directory searched for models when `--model` is not given.
    #[arg(long = "models-dir")]
    models_dir: Option<PathBuf>,

    /// Host interface to bind to.
    #[arg(long = "host", default_value = "127.0.0.1")]
    host: String,

    /// TCP port to listen on.
    #[arg(long = "port", default_value_t = 8080)]
    port: u16,

    /// Maximum request body size (bytes).
    #[arg(long = "max-bytes", default_value_t = 100 * 1024 * 1024)]
    max_bytes: usize,

    /// Do not open the web UI in a browser on startup.
    #[arg(long = "no-browser")]
    no_browser: bool,

    /// Maximum number of transcriptions that run at the same time.
    #[arg(long = "max-jobs", default_value_t = 1)]
    max_jobs: usize,
}

/// The transcription engine, loaded once at startup.
///
/// Loading can fail (a missing model is the common case on a fresh Windows
/// download), so the failure is kept here and shown in the UI instead of
/// taking the process down.
struct Engine {
    scribble: Option<Arc<Scribble<WhisperBackend>>>,
    models_dir: PathBuf,
    model_keys: Vec<String>,
    default_model_key: Option<String>,
    vad_model_path: Option<String>,
    init_error: Option<String>,
}

impl Engine {
    fn load(params: &Params) -> Self {
        let models_dir = models::models_dir(params.models_dir.as_deref());
        let discovered = models::discover(&models_dir);

        let model_paths: Vec<String> = if params.model_paths.is_empty() {
            discovered
                .models
                .iter()
                .map(|path| path.display().to_string())
                .collect()
        } else {
            params.model_paths.clone()
        };

        let vad_model_path = params.vad_model_path.clone().or_else(|| {
            discovered
                .vad
                .as_ref()
                .map(|path| path.display().to_string())
        });

        let model_keys = if params.model_paths.is_empty() {
            discovered.model_keys()
        } else {
            params
                .model_paths
                .iter()
                .map(|path| models::model_key(Path::new(path)))
                .collect()
        };
        let default_model_key = if params.model_paths.is_empty() {
            discovered.default_model_key()
        } else {
            model_keys.first().cloned()
        };

        if model_paths.is_empty() {
            let init_error = format!("no whisper model (*.bin) found in {}", models_dir.display());

            return Self {
                scribble: None,
                models_dir,
                model_keys,
                default_model_key,
                vad_model_path,
                init_error: Some(init_error),
            };
        }

        let vad = vad_model_path.clone().unwrap_or_default();

        match Scribble::new(model_paths.clone(), vad) {
            Ok(scribble) => Self {
                scribble: Some(Arc::new(scribble)),
                models_dir,
                model_keys,
                default_model_key,
                vad_model_path,
                init_error: None,
            },
            Err(err) => Self {
                scribble: None,
                models_dir,
                model_keys,
                default_model_key,
                vad_model_path,
                init_error: Some(format!("{err:#}")),
            },
        }
    }
}

#[derive(Clone)]
struct AppState {
    engine: Arc<Engine>,
    jobs: Arc<JobStore>,
    permits: Arc<Semaphore>,
    max_bytes: usize,
}

#[derive(Debug, Deserialize)]
struct TranscribeQuery {
    #[serde(default, alias = "output_type")]
    output: Option<String>,
    #[serde(default)]
    model_key: Option<String>,
    #[serde(default)]
    enable_vad: Option<bool>,
    #[serde(default)]
    translate_to_english: Option<bool>,
    #[serde(default)]
    language: Option<String>,
    /// `ar`, `en`, `mixed` (Arabic + English in one sentence) or `mixed-segment`.
    #[serde(default, alias = "language_mode")]
    lang_mode: Option<String>,
    /// Whisper initial prompt.
    #[serde(default, alias = "initial_prompt")]
    prompt: Option<String>,
    /// Apply RTL protection to Arabic-dominant lines (default: true).
    #[serde(default)]
    fix_bidi: Option<bool>,
    /// Maximum words per subtitle cue (default: 7).
    #[serde(default)]
    max_words: Option<usize>,
    /// Maximum characters per subtitle cue (default: 42).
    #[serde(default)]
    max_chars: Option<usize>,
    /// Maximum cue duration in milliseconds (default: 4000).
    #[serde(default)]
    max_duration_ms: Option<u64>,
}

#[derive(Debug, Serialize)]
struct ModelsResponse {
    default_model_key: String,
    model_keys: Vec<String>,
    vad_model_path: String,
}

#[derive(Debug, Serialize)]
struct StatusResponse {
    ready: bool,
    version: &'static str,
    models_dir: String,
    models: Vec<String>,
    default_model: Option<String>,
    vad_model: Option<String>,
    vad_available: bool,
    error: Option<String>,
    max_upload_bytes: usize,
    language_modes: Vec<&'static str>,
    /// Jobs currently tracked by the process.
    jobs: usize,
}

#[derive(Debug, Serialize)]
struct ErrorBody {
    error: String,
}

#[derive(Debug)]
struct AppError {
    status: StatusCode,
    message: String,
}

impl AppError {
    fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: message.into(),
        }
    }

    fn unsupported_media(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::UNSUPPORTED_MEDIA_TYPE,
            message: message.into(),
        }
    }

    fn not_found(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            message: message.into(),
        }
    }

    fn service_unavailable(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::SERVICE_UNAVAILABLE,
            message: message.into(),
        }
    }

    fn internal(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: message.into(),
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let body = Json(ErrorBody {
            error: self.message,
        });
        (self.status, body).into_response()
    }
}

#[tokio::main]
async fn main() {
    scribble::init_logging();

    if let Err(err) = run().await {
        error!(error = ?err, "scribble-server failed");
        std::process::exit(1);
    }
}

async fn run() -> Result<()> {
    let mut params = Params::parse();

    if let Err(err) = metrics::init() {
        warn!(error = ?err, "metrics disabled (init failed)");
    }

    // A freshly downloaded studio has no models yet. Fetch the defaults before
    // the engine looks for them, and load from the directory they landed in.
    // The download client is synchronous, so it runs off the async workers.
    if params.model_paths.is_empty() {
        let dir = params.models_dir.clone();
        let need_vad = params.vad_model_path.is_none();

        let fetched =
            tokio::task::spawn_blocking(move || fetch::prepare(dir.as_deref(), need_vad)).await;

        match fetched {
            Ok(Ok(dir)) => params.models_dir = Some(dir),
            Ok(Err(err)) => {
                warn!(error = ?err, "could not fetch the default models")
            }
            Err(err) => warn!(error = ?err, "model download task failed"),
        }
    }

    let addr: SocketAddr = format!("{}:{}", params.host, params.port)
        .parse()
        .context("invalid host/port bind address")?;

    let engine = Arc::new(Engine::load(&params));

    match (&engine.scribble, &engine.init_error) {
        (Some(_), _) => info!(
            models = ?engine.model_keys,
            vad = ?engine.vad_model_path,
            "models loaded"
        ),
        (None, Some(err)) => warn!(
            models_dir = %engine.models_dir.display(),
            %err,
            "starting without models; the UI will show setup instructions"
        ),
        (None, None) => warn!("starting without models"),
    }

    let state = AppState {
        engine: Arc::clone(&engine),
        jobs: Arc::new(JobStore::new()),
        permits: Arc::new(Semaphore::new(params.max_jobs.max(1))),
        max_bytes: params.max_bytes,
    };
    let jobs_for_prune = Arc::clone(&state.jobs);

    // Legacy JSON/HTTP API. Kept on its own router so the short request timeout
    // that suits streaming transcription does not also kill uploads.
    let legacy = Router::new()
        .route("/models", get(models))
        .route("/transcribe", post(transcribe))
        .route_layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(10),
        ));

    let ui = Router::new()
        .route("/", get(assets::index))
        .route("/app.js", get(assets::app_js))
        .route("/styles.css", get(assets::styles_css));

    let api = Router::new()
        .route("/api/status", get(status))
        .route("/api/jobs", post(create_job))
        .route("/api/jobs/{id}", get(job_status).delete(delete_job))
        .route("/api/jobs/{id}/cues", get(job_cues))
        .route("/api/export/{format}", post(export));

    let app = Router::new()
        .merge(legacy)
        .merge(ui)
        .merge(api)
        .route("/health", get(health))
        .route("/metrics", get(metrics::prometheus_metrics))
        .route_layer(from_fn(metrics::track_http_metrics))
        .with_state(state)
        .layer(DefaultBodyLimit::max(params.max_bytes))
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(
                    DefaultMakeSpan::new()
                        .level(Level::INFO)
                        .include_headers(false),
                )
                .on_response(DefaultOnResponse::new().level(Level::INFO))
                .on_failure(DefaultOnFailure::new().level(Level::ERROR)),
        );

    let listener = TcpListener::bind(addr).await.context("bind failed")?;
    let url = browser::ui_url(&params.host, addr.port());

    info!(%addr, %url, "listening");

    println!("scribble studio: {url}");
    println!("  models: {}", engine.models_dir.display());
    if let Some(err) = &engine.init_error {
        println!("  models not loaded: {err}");
    }

    if !params.no_browser {
        browser::open(&url);
    }

    // Drop finished jobs periodically so a long-running server stays small.
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(600));
        loop {
            ticker.tick().await;

            if !jobs_for_prune.is_empty() {
                jobs_for_prune.prune(JOB_RETENTION);
            }
        }
    });

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("server error")?;

    Ok(())
}

async fn health() -> &'static str {
    "ok"
}

async fn status(State(state): State<AppState>) -> Json<StatusResponse> {
    let engine = &state.engine;

    Json(StatusResponse {
        ready: engine.scribble.is_some(),
        version: env!("CARGO_PKG_VERSION"),
        models_dir: engine.models_dir.display().to_string(),
        models: engine.model_keys.clone(),
        default_model: engine.default_model_key.clone(),
        vad_model: engine.vad_model_path.clone(),
        vad_available: engine.vad_model_path.is_some(),
        error: engine.init_error.clone(),
        max_upload_bytes: state.max_bytes,
        language_modes: vec!["arabic", "english", "mixed", "mixed-segment"],
        jobs: state.jobs.len(),
    })
}

async fn models(State(state): State<AppState>) -> Json<ModelsResponse> {
    let engine = &state.engine;

    Json(ModelsResponse {
        default_model_key: engine.default_model_key.clone().unwrap_or_default(),
        model_keys: engine.model_keys.clone(),
        vad_model_path: engine.vad_model_path.clone().unwrap_or_default(),
    })
}

/// Settings posted alongside an upload.
#[derive(Debug, Default)]
struct JobSettings {
    lang_mode: Option<String>,
    model_key: Option<String>,
    prompt: Option<String>,
    max_words: Option<usize>,
    max_chars: Option<usize>,
    max_duration_ms: Option<u64>,
    fix_bidi: Option<bool>,
    enable_vad: Option<bool>,
    translate: Option<bool>,
}

impl JobSettings {
    fn apply(&mut self, name: &str, value: &str) {
        let value = value.trim();

        match name {
            "lang_mode" | "language_mode" => {
                self.lang_mode = (!value.is_empty()).then(|| value.to_owned());
            }
            "model_key" | "model" => {
                self.model_key = (!value.is_empty()).then(|| value.to_owned());
            }
            "prompt" | "initial_prompt" => {
                self.prompt = (!value.is_empty()).then(|| value.to_owned());
            }
            "max_words" => self.max_words = value.parse().ok(),
            "max_chars" => self.max_chars = value.parse().ok(),
            "max_duration_ms" => self.max_duration_ms = value.parse().ok(),
            "fix_bidi" => self.fix_bidi = Some(parse_bool(value)),
            "enable_vad" | "vad" => self.enable_vad = Some(parse_bool(value)),
            "translate" | "translate_to_english" => self.translate = Some(parse_bool(value)),
            _ => {}
        }
    }

    fn to_opts(&self) -> std::result::Result<Opts, AppError> {
        let defaults = Opts::default();

        let language_mode = match self.lang_mode.as_deref() {
            Some(raw) => Some(
                raw.parse::<LanguageMode>()
                    .map_err(|err| AppError::bad_request(err.to_string()))?,
            ),
            None => None,
        };

        Ok(Opts {
            model_key: self.model_key.clone(),
            enable_translate_to_english: self.translate.unwrap_or(false),
            enable_voice_activity_detection: self.enable_vad.unwrap_or(true),
            language_mode,
            initial_prompt: self.prompt.clone(),
            fix_bidi: self.fix_bidi.unwrap_or(defaults.fix_bidi),
            resegment_subtitles: defaults.resegment_subtitles,
            segmenter: SegmenterConfig {
                max_words_per_line: self
                    .max_words
                    .unwrap_or(defaults.segmenter.max_words_per_line),
                max_chars_per_line: self
                    .max_chars
                    .unwrap_or(defaults.segmenter.max_chars_per_line),
                max_duration_ms: self
                    .max_duration_ms
                    .unwrap_or(defaults.segmenter.max_duration_ms),
            },
            ..defaults
        })
    }
}

fn parse_bool(raw: &str) -> bool {
    matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "on" | "yes"
    )
}

async fn create_job(
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> std::result::Result<Json<JobSnapshot>, AppError> {
    let Some(scribble) = state.engine.scribble.clone() else {
        return Err(AppError::service_unavailable(
            state
                .engine
                .init_error
                .clone()
                .unwrap_or_else(|| "no whisper model is loaded".to_owned()),
        ));
    };

    let id = uuid::Uuid::new_v4().to_string();
    let mut settings = JobSettings::default();
    let mut filename = "upload".to_owned();
    let mut upload: Option<(PathBuf, u64)> = None;

    while let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|err| AppError::bad_request(format!("invalid multipart body: {err}")))?
    {
        let name = field.name().map(str::to_owned);

        match name.as_deref() {
            Some("file") => {
                if let Some(file_name) = field.file_name() {
                    filename = file_name.to_owned();
                }

                let path = std::env::temp_dir().join(format!("scribble-upload-{id}"));
                let mut file = tokio::fs::File::create(&path).await.map_err(|err| {
                    AppError::internal(format!("could not store the upload: {err}"))
                })?;
                let mut size = 0u64;

                while let Some(chunk) = field
                    .chunk()
                    .await
                    .map_err(|err| AppError::bad_request(format!("upload interrupted: {err}")))?
                {
                    size += chunk.len() as u64;

                    if size > state.max_bytes as u64 {
                        let _ = tokio::fs::remove_file(&path).await;
                        return Err(AppError::bad_request(format!(
                            "upload exceeds the {} byte limit",
                            state.max_bytes
                        )));
                    }

                    file.write_all(&chunk).await.map_err(|err| {
                        AppError::internal(format!("could not store the upload: {err}"))
                    })?;
                }

                file.flush().await.map_err(|err| {
                    AppError::internal(format!("could not store the upload: {err}"))
                })?;

                upload = Some((path, size));
            }
            Some(other) => {
                let value = field.text().await.map_err(|err| {
                    AppError::bad_request(format!("invalid field {other}: {err}"))
                })?;
                settings.apply(other, &value);
            }
            None => {}
        }
    }

    let Some((path, size)) = upload else {
        return Err(AppError::bad_request("no file field in the upload"));
    };

    if size == 0 {
        let _ = tokio::fs::remove_file(&path).await;
        return Err(AppError::bad_request("the uploaded file was empty"));
    }

    let opts = settings.to_opts()?;
    let fix_bidi = settings.fix_bidi.unwrap_or(true);

    let mut job = JobData::new(id.clone(), filename, fix_bidi);
    job.upload_path = Some(path.clone());

    let shared = state.jobs.insert(job);
    let snapshot = jobs::lock(&shared).snapshot();

    let permits = Arc::clone(&state.permits);
    let upload_path = path;
    let job_handle = Arc::clone(&shared);

    tokio::spawn(async move {
        let Ok(_permit) = permits.acquire_owned().await else {
            return;
        };

        let probe_path = upload_path.clone();
        let duration =
            tokio::task::spawn_blocking(move || jobs::probe_duration_seconds(&probe_path))
                .await
                .ok()
                .flatten()
                .unwrap_or(0.0);

        {
            let mut job = jobs::lock(&job_handle);
            job.duration_seconds = duration;
            job.state = JobState::Running;
            job.stage = "transcribing";
        }

        let encoder_job = Arc::clone(&job_handle);
        let input_path = upload_path.clone();

        let result = tokio::task::spawn_blocking(move || -> Result<()> {
            let mut encoder = JobEncoder::new(encoder_job);
            let input = std::fs::File::open(&input_path).context("re-open the uploaded file")?;

            scribble.transcribe_to_encoder(input, &opts, &mut encoder)?;

            Ok(())
        })
        .await;

        {
            let mut job = jobs::lock(&job_handle);
            job.upload_path = None;

            match result {
                Ok(Ok(())) => {
                    job.state = JobState::Done;
                    job.stage = "done";
                }
                Ok(Err(err)) => {
                    job.state = JobState::Failed;
                    job.stage = "failed";
                    job.error = Some(format!("{err:#}"));
                }
                Err(err) => {
                    job.state = JobState::Failed;
                    job.stage = "failed";
                    job.error = Some(format!("transcription thread stopped unexpectedly: {err}"));
                }
            }
        }

        let _ = tokio::fs::remove_file(&upload_path).await;
    });

    Ok(Json(snapshot))
}

async fn job_status(
    State(state): State<AppState>,
    UrlPath(id): UrlPath<String>,
) -> std::result::Result<Json<JobSnapshot>, AppError> {
    let job = state
        .jobs
        .get(&id)
        .ok_or_else(|| AppError::not_found("unknown job"))?;

    Ok(Json(jobs::lock(&job).snapshot()))
}

#[derive(Debug, Serialize)]
struct CuesResponse {
    filename: String,
    duration_seconds: f64,
    fix_bidi: bool,
    cues: Vec<Cue>,
}

async fn job_cues(
    State(state): State<AppState>,
    UrlPath(id): UrlPath<String>,
) -> std::result::Result<Json<CuesResponse>, AppError> {
    let job = state
        .jobs
        .get(&id)
        .ok_or_else(|| AppError::not_found("unknown job"))?;

    let data = jobs::lock(&job);

    Ok(Json(CuesResponse {
        filename: data.filename.clone(),
        duration_seconds: data.duration_seconds,
        fix_bidi: data.fix_bidi,
        cues: data.cues.clone(),
    }))
}

async fn delete_job(
    State(state): State<AppState>,
    UrlPath(id): UrlPath<String>,
) -> std::result::Result<StatusCode, AppError> {
    let job = state
        .jobs
        .remove(&id)
        .ok_or_else(|| AppError::not_found("unknown job"))?;

    let upload_path = jobs::lock(&job).upload_path.clone();

    if let Some(path) = upload_path {
        let _ = tokio::fs::remove_file(path).await;
    }

    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
struct ExportCue {
    #[serde(default)]
    start: f32,
    #[serde(default)]
    end: f32,
    #[serde(default)]
    text: String,
    #[serde(default)]
    language: String,
}

#[derive(Debug, Deserialize)]
struct ExportRequest {
    #[serde(default)]
    fix_bidi: Option<bool>,
    #[serde(default)]
    cues: Vec<ExportCue>,
}

async fn export(
    UrlPath(format): UrlPath<String>,
    Json(request): Json<ExportRequest>,
) -> std::result::Result<Response, AppError> {
    let format = ExportFormat::parse(&format).ok_or_else(|| {
        AppError::bad_request("unknown export format (use srt, vtt, json or txt)")
    })?;

    if request.cues.is_empty() {
        return Err(AppError::bad_request("no cues to export"));
    }

    let cues: Vec<Cue> = request
        .cues
        .iter()
        .enumerate()
        .map(|(index, cue)| {
            let start = cue.start.max(0.0);

            Cue {
                index: index + 1,
                start,
                end: cue.end.max(start),
                text: cue.text.clone(),
                language: cue.language.clone(),
            }
        })
        .collect();

    let bytes = jobs::render(&cues, format, request.fix_bidi.unwrap_or(true))
        .map_err(|err| AppError::internal(format!("{err:#}")))?;

    let disposition = HeaderValue::from_str(&format!(
        "attachment; filename=\"transcript.{}\"",
        format.extension()
    ))
    .map_err(|err| AppError::internal(err.to_string()))?;

    Ok((
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static(format.content_type()),
            ),
            (header::CONTENT_DISPOSITION, disposition),
        ],
        bytes,
    )
        .into_response())
}

async fn transcribe(
    State(state): State<AppState>,
    Query(query): Query<TranscribeQuery>,
    body: Body,
) -> std::result::Result<Response, AppError> {
    let Some(scribble) = state.engine.scribble.clone() else {
        return Err(AppError::service_unavailable(
            state
                .engine
                .init_error
                .clone()
                .unwrap_or_else(|| "no whisper model is loaded".to_owned()),
        ));
    };

    // We want request bodies to be streaming (for very long/live uploads), but we still want to
    // fail fast for obviously unsupported inputs. We do a small, bounded probe against the
    // initial prefix and then replay that prefix into the decoder so transcription starts at
    // byte 0 without buffering the whole upload.
    const MAX_PROBE_BYTES: usize = 512 * 1024;
    let body_stream: BodyDataStream = body.into_data_stream().boxed();
    let (prefix_bytes, prefix_chunks, body_stream) =
        get_prefix_bytes(body_stream, MAX_PROBE_BYTES).await?;

    validate_media_prefix(&prefix_bytes)?;

    let output_type = parse_output_type(query.output.as_deref())
        .map_err(|err| AppError::bad_request(err.to_string()))?;

    let language_mode = match query.lang_mode.as_deref() {
        Some(raw) => Some(
            raw.parse::<LanguageMode>()
                .map_err(|err| AppError::bad_request(err.to_string()))?,
        ),
        None => None,
    };

    let defaults = Opts::default();
    let opts = Opts {
        model_key: query.model_key,
        enable_translate_to_english: query.translate_to_english.unwrap_or(false),
        enable_voice_activity_detection: query.enable_vad.unwrap_or(false),
        language: query.language,
        language_mode,
        initial_prompt: query.prompt,
        fix_bidi: query.fix_bidi.unwrap_or(defaults.fix_bidi),
        resegment_subtitles: defaults.resegment_subtitles,
        segmenter: SegmenterConfig {
            max_words_per_line: query
                .max_words
                .unwrap_or(defaults.segmenter.max_words_per_line),
            max_chars_per_line: query
                .max_chars
                .unwrap_or(defaults.segmenter.max_chars_per_line),
            max_duration_ms: query
                .max_duration_ms
                .unwrap_or(defaults.segmenter.max_duration_ms),
        },
        output_type,
        ..Opts::default()
    };

    let content_type = HeaderValue::from_static(opts.output_type.content_type());

    let prefix_stream =
        futures_util::stream::iter(prefix_chunks.into_iter().map(Ok::<Bytes, axum::Error>));
    let input_stream = prefix_stream.chain(body_stream);
    let input_reader =
        tokio_util::io::StreamReader::new(input_stream.map_err(std::io::Error::other));

    let (out_tx, out_rx) = tokio::io::duplex(64 * 1024);
    let (done_tx, done_rx) = oneshot::channel::<std::result::Result<(), String>>();

    tokio::task::spawn_blocking(move || {
        let mut writer = SyncIoBridge::new(out_tx);
        let input = SyncIoBridge::new(input_reader);
        let res = scribble
            .transcribe(input, &mut writer, &opts)
            .map_err(|err| err.to_string());
        let _ = done_tx.send(res);
    });

    tokio::spawn(async move {
        if let Ok(Err(msg)) = done_rx.await {
            error!(%msg, "transcription failed");
        }
    });

    let body = Body::from_stream(ReaderStream::new(out_rx));
    Ok(([(header::CONTENT_TYPE, content_type)], body).into_response())
}

async fn get_prefix_bytes(
    mut body_stream: BodyDataStream,
    max_probe_bytes: usize,
) -> std::result::Result<(Vec<u8>, Vec<Bytes>, BodyDataStream), AppError> {
    let mut prefix_bytes = Vec::<u8>::new();
    let mut prefix_chunks = Vec::<Bytes>::new();

    while prefix_bytes.len() < max_probe_bytes {
        let Some(chunk) = body_stream.next().await else {
            break;
        };
        let chunk = chunk.map_err(|err| AppError::bad_request(err.to_string()))?;
        if chunk.is_empty() {
            continue;
        }

        let remaining = max_probe_bytes - prefix_bytes.len();
        if chunk.len() <= remaining {
            prefix_bytes.extend_from_slice(&chunk);
            prefix_chunks.push(chunk);
            continue;
        }

        // Split the chunk so we only buffer up to the probe limit.
        prefix_bytes.extend_from_slice(&chunk[..remaining]);
        prefix_chunks.push(chunk.slice(..remaining));

        // Put the tail back into the stream for transcription.
        let tail = chunk.slice(remaining..);
        let tail_stream: BodyDataStream =
            futures_util::stream::once(async move { Ok::<Bytes, axum::Error>(tail) }).boxed();
        body_stream = tail_stream.chain(body_stream).boxed();
        break;
    }

    if prefix_bytes.is_empty() {
        return Err(AppError::bad_request("request body was empty"));
    }

    Ok((prefix_bytes, prefix_chunks, body_stream))
}

fn validate_media_prefix(prefix: &[u8]) -> std::result::Result<(), AppError> {
    let source = ReadOnlySource::new(Cursor::new(prefix.to_vec()));
    if let Err(err) = probe_source_and_pick_default_track(Box::new(source), None) {
        return Err(AppError::unsupported_media(format!(
            "unsupported or unrecognized media container: {err}"
        )));
    }
    Ok(())
}

fn probe_source_and_pick_default_track(
    source: Box<dyn symphonia::core::io::MediaSource>,
    hint_extension: Option<&str>,
) -> Result<(
    Box<dyn symphonia::core::formats::FormatReader>,
    symphonia::core::formats::Track,
)> {
    use symphonia::core::codecs::audio::CODEC_ID_NULL_AUDIO;
    use symphonia::core::formats::probe::Hint;
    use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
    use symphonia::core::meta::MetadataOptions;

    let mss_opts = MediaSourceStreamOptions {
        buffer_len: 256 * 1024,
    };

    let mss = MediaSourceStream::new(source, mss_opts);

    let mut hint = Hint::new();
    if let Some(ext) = hint_extension {
        hint.with_extension(ext);
    }

    let format_opts: symphonia::core::formats::FormatOptions = Default::default();
    let metadata_opts: MetadataOptions = Default::default();

    let format = symphonia::default::get_probe()
        .probe(&hint, mss, format_opts, metadata_opts)
        .map_err(|e| anyhow!(e))
        .context("failed to probe media stream")?;

    let track = format
        .tracks()
        .iter()
        .find(|track| {
            track
                .codec_params
                .as_ref()
                .and_then(|params| params.audio())
                .is_some_and(|params| {
                    params.codec != CODEC_ID_NULL_AUDIO && params.sample_rate.is_some()
                })
        })
        .cloned()
        .ok_or_else(|| anyhow!("no audio track found"))?;

    Ok((format, track))
}

fn parse_output_type(output: Option<&str>) -> Result<OutputType> {
    match output {
        None => Ok(OutputType::Vtt),
        Some(raw) => raw
            .parse::<OutputType>()
            .map_err(|err| anyhow!(err.to_string())),
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        signal::ctrl_c()
            .await
            .expect("failed to install Ctrl+C handler");
    };

    #[cfg(unix)]
    let terminate = async {
        signal::unix::signal(signal::unix::SignalKind::terminate())
            .expect("failed to install signal handler")
            .recv()
            .await;
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::{StreamExt, TryStreamExt};

    fn stream_from_chunks(chunks: Vec<&'static [u8]>) -> BodyDataStream {
        futures_util::stream::iter(
            chunks
                .into_iter()
                .map(|c| Ok::<Bytes, axum::Error>(Bytes::from_static(c))),
        )
        .boxed()
    }

    #[test]
    fn parse_output_type_defaults_to_vtt() -> anyhow::Result<()> {
        assert!(matches!(parse_output_type(None)?, OutputType::Vtt));
        Ok(())
    }

    #[test]
    fn parse_output_type_accepts_known_values_case_insensitively() -> anyhow::Result<()> {
        assert!(matches!(
            parse_output_type(Some(" json "))?,
            OutputType::Json
        ));
        assert!(matches!(parse_output_type(Some("VTT"))?, OutputType::Vtt));
        Ok(())
    }

    #[test]
    fn parse_output_type_rejects_unknown_value() {
        let err = parse_output_type(Some("nope")).unwrap_err();
        assert!(err.to_string().contains("unknown output type"));
    }

    #[test]
    fn settings_map_form_fields_onto_opts() {
        let mut settings = JobSettings::default();
        settings.apply("lang_mode", "mixed-segment");
        settings.apply("max_words", "5");
        settings.apply("fix_bidi", "false");
        settings.apply("prompt", "  ");

        let opts = settings.to_opts().expect("opts");

        assert_eq!(opts.language_mode, Some(LanguageMode::MixedBySegment));
        assert_eq!(opts.segmenter.max_words_per_line, 5);
        assert!(!opts.fix_bidi);
        assert!(opts.initial_prompt.is_none());
        // VAD defaults to on for the studio, where speech-only audio is the norm.
        assert!(opts.enable_voice_activity_detection);
    }

    #[test]
    fn settings_reject_an_unknown_language_mode() {
        let mut settings = JobSettings::default();
        settings.apply("lang_mode", "klingon");

        assert!(settings.to_opts().is_err());
    }

    #[test]
    fn parse_bool_accepts_the_usual_spellings() {
        assert!(parse_bool("true"));
        assert!(parse_bool(" ON "));
        assert!(parse_bool("1"));
        assert!(!parse_bool("false"));
        assert!(!parse_bool(""));
    }

    #[tokio::test]
    async fn get_prefix_bytes_errors_on_empty_body() {
        let res = get_prefix_bytes(stream_from_chunks(vec![]), 16).await;
        assert!(res.is_err());
        let err = res.err().expect("expected AppError");
        assert!(err.message.contains("request body was empty"));
    }

    #[tokio::test]
    async fn get_prefix_bytes_skips_empty_chunks() {
        let (prefix_bytes, prefix_chunks, _tail) =
            match get_prefix_bytes(stream_from_chunks(vec![b"", b"abc"]), 16).await {
                Ok(v) => v,
                Err(err) => panic!("unexpected error: {}", err.message),
            };
        assert_eq!(prefix_bytes, b"abc");
        assert_eq!(prefix_chunks.len(), 1);
        assert_eq!(prefix_chunks[0].as_ref(), b"abc");
    }

    #[tokio::test]
    async fn get_prefix_bytes_splits_large_chunk_and_replays_tail() {
        let (prefix_bytes, prefix_chunks, tail) =
            match get_prefix_bytes(stream_from_chunks(vec![b"helloWORLD"]), 5).await {
                Ok(v) => v,
                Err(err) => panic!("unexpected error: {}", err.message),
            };

        assert_eq!(prefix_bytes, b"hello");
        assert_eq!(prefix_chunks.len(), 1);
        assert_eq!(prefix_chunks[0].as_ref(), b"hello");

        let tail_chunks: Vec<Bytes> = match tail.try_collect().await {
            Ok(v) => v,
            Err(err) => panic!("unexpected tail stream error: {err}"),
        };
        assert_eq!(tail_chunks.len(), 1);
        assert_eq!(tail_chunks[0].as_ref(), b"WORLD");
    }

    #[test]
    fn validate_media_prefix_accepts_wav_fixture() {
        let bytes = std::fs::read("tests/fixtures/jfk.wav").expect("read wav fixture");
        if let Err(err) = validate_media_prefix(&bytes) {
            panic!(
                "expected WAV fixture to probe successfully: {}",
                err.message
            );
        }
    }
}
