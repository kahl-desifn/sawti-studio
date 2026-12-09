//! Transcription jobs and export rendering for the web UI.
//!
//! A job owns the uploaded file, the cues produced by the backend, and the
//! state the UI polls. The cues are kept in memory so the browser can edit them
//! and post them back for export; the file itself is deleted as soon as the
//! transcription finishes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use scribble::{
    JsonArrayEncoder, Result as ScribbleResult, Segment, SegmentEncoder, SrtEncoder, TxtEncoder,
    VttEncoder,
};
use serde::Serialize;

/// Lifecycle of one transcription job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Queued,
    Running,
    Done,
    Failed,
}

/// One subtitle cue as the UI sees it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Cue {
    pub index: usize,
    pub start: f32,
    pub end: f32,
    pub text: String,
    pub language: String,
}

impl Cue {
    /// Convert back into a library segment so the shared encoders can format it.
    pub fn to_segment(&self) -> Segment {
        Segment {
            start_seconds: self.start,
            end_seconds: self.end,
            text: self.text.clone(),
            tokens: Vec::new(),
            language_code: self.language.clone(),
            next_speaker_turn: false,
        }
    }
}

/// The mutable state behind one job id.
#[derive(Debug)]
pub struct JobData {
    pub id: String,
    pub filename: String,
    pub state: JobState,
    pub stage: &'static str,
    pub error: Option<String>,
    pub cues: Vec<Cue>,
    pub duration_seconds: f64,
    pub fix_bidi: bool,
    pub created: Instant,
    /// Temporary upload, removed once transcription finishes.
    pub upload_path: Option<PathBuf>,
}

impl JobData {
    pub fn new(id: impl Into<String>, filename: impl Into<String>, fix_bidi: bool) -> Self {
        Self {
            id: id.into(),
            filename: filename.into(),
            state: JobState::Queued,
            stage: "queued",
            error: None,
            cues: Vec::new(),
            duration_seconds: 0.0,
            fix_bidi,
            created: Instant::now(),
            upload_path: None,
        }
    }

    /// Fraction of the audio already turned into cues, capped below 1.0 until
    /// the job really finishes.
    pub fn progress(&self) -> f32 {
        if self.state == JobState::Done {
            return 1.0;
        }

        if self.duration_seconds <= 0.0 {
            return 0.0;
        }

        let reached = self.cues.last().map(|cue| cue.end).unwrap_or(0.0) as f64;

        ((reached / self.duration_seconds).clamp(0.0, 0.99)) as f32
    }

    /// The shape the UI polls.
    pub fn snapshot(&self) -> JobSnapshot {
        JobSnapshot {
            id: self.id.clone(),
            filename: self.filename.clone(),
            state: self.state,
            stage: self.stage,
            error: self.error.clone(),
            progress: self.progress(),
            cue_count: self.cues.len(),
            duration_seconds: self.duration_seconds,
            elapsed_seconds: self.created.elapsed().as_secs_f64(),
            fix_bidi: self.fix_bidi,
        }
    }
}

/// A read-only view of one job.
#[derive(Debug, Clone, Serialize)]
pub struct JobSnapshot {
    pub id: String,
    pub filename: String,
    pub state: JobState,
    pub stage: &'static str,
    pub error: Option<String>,
    pub progress: f32,
    pub cue_count: usize,
    pub duration_seconds: f64,
    pub elapsed_seconds: f64,
    pub fix_bidi: bool,
}

/// All jobs the process knows about.
#[derive(Debug, Default)]
pub struct JobStore {
    jobs: Mutex<HashMap<String, Arc<Mutex<JobData>>>>,
}

impl JobStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a job and hand back the shared handle the encoder and the HTTP
    /// handlers both use.
    pub fn insert(&self, job: JobData) -> Arc<Mutex<JobData>> {
        let id = job.id.clone();
        let shared = Arc::new(Mutex::new(job));

        lock(&self.jobs).insert(id, Arc::clone(&shared));

        shared
    }

    pub fn get(&self, id: &str) -> Option<Arc<Mutex<JobData>>> {
        lock(&self.jobs).get(id).cloned()
    }

    pub fn remove(&self, id: &str) -> Option<Arc<Mutex<JobData>>> {
        lock(&self.jobs).remove(id)
    }

    pub fn len(&self) -> usize {
        lock(&self.jobs).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Forget finished jobs older than `max_age` so a long-running server does
    /// not grow without bound.
    pub fn prune(&self, max_age: Duration) {
        let now = Instant::now();

        lock(&self.jobs).retain(|_, shared| {
            let job = lock(shared);

            !(matches!(job.state, JobState::Done | JobState::Failed)
                && now.duration_since(job.created) > max_age)
        });
    }
}

/// Take a lock without letting a poisoned mutex take the server down.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|err| err.into_inner())
}

/// Collects segments from the backend straight into the job.
pub struct JobEncoder {
    job: Arc<Mutex<JobData>>,
}

impl JobEncoder {
    pub fn new(job: Arc<Mutex<JobData>>) -> Self {
        Self { job }
    }
}

impl SegmentEncoder for JobEncoder {
    fn write_segment(&mut self, segment: &Segment) -> ScribbleResult<()> {
        let text = segment.text.trim();

        if text.is_empty() {
            return Ok(());
        }

        let mut job = lock(&self.job);
        let index = job.cues.len() + 1;

        job.cues.push(Cue {
            index,
            start: segment.start_seconds.max(0.0),
            end: segment.end_seconds.max(segment.start_seconds.max(0.0)),
            text: text.to_owned(),
            language: segment.language_code.clone(),
        });
        job.stage = "transcribing";
        job.state = JobState::Running;

        Ok(())
    }

    fn close(&mut self) -> ScribbleResult<()> {
        Ok(())
    }
}

/// Download formats the UI can ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Srt,
    Vtt,
    Json,
    Txt,
}

impl ExportFormat {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "srt" | "subrip" => Some(Self::Srt),
            "vtt" | "webvtt" => Some(Self::Vtt),
            "json" => Some(Self::Json),
            "txt" | "text" => Some(Self::Txt),
            _ => None,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Srt => "srt",
            Self::Vtt => "vtt",
            Self::Json => "json",
            Self::Txt => "txt",
        }
    }

    pub fn content_type(self) -> &'static str {
        match self {
            Self::Srt => "application/x-subrip; charset=utf-8",
            Self::Vtt => "text/vtt; charset=utf-8",
            Self::Json => "application/json; charset=utf-8",
            Self::Txt => "text/plain; charset=utf-8",
        }
    }
}

/// Render edited cues through the same encoders the CLI uses, so a download
/// matches what `scribble-cli` would have written.
pub fn render(cues: &[Cue], format: ExportFormat, fix_bidi: bool) -> ScribbleResult<Vec<u8>> {
    let mut out = Vec::<u8>::new();

    {
        let mut encoder: Box<dyn SegmentEncoder + '_> = match format {
            ExportFormat::Srt => Box::new(SrtEncoder::new(&mut out, fix_bidi)),
            ExportFormat::Vtt => Box::new(VttEncoder::new(&mut out, fix_bidi)),
            ExportFormat::Json => Box::new(JsonArrayEncoder::new(&mut out)),
            ExportFormat::Txt => Box::new(TxtEncoder::new(&mut out, fix_bidi)),
        };

        for cue in cues {
            encoder.write_segment(&cue.to_segment())?;
        }

        encoder.close()?;
    }

    Ok(out)
}

/// Length of the media file in seconds, when the container states it.
pub fn probe_duration_seconds(path: &Path) -> Option<f64> {
    use symphonia::core::codecs::audio::CODEC_ID_NULL_AUDIO;
    use symphonia::core::formats::probe::Hint;
    use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};

    let file = std::fs::File::open(path).ok()?;
    let stream = MediaSourceStream::new(
        Box::new(file),
        MediaSourceStreamOptions {
            buffer_len: 64 * 1024,
        },
    );

    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|ext| ext.to_str()) {
        hint.with_extension(extension);
    }

    let format = symphonia::default::get_probe()
        .probe(&hint, stream, Default::default(), Default::default())
        .ok()?;

    let track = format.tracks().iter().find(|track| {
        track
            .codec_params
            .as_ref()
            .and_then(|params| params.audio())
            .is_some_and(|audio| audio.codec != CODEC_ID_NULL_AUDIO)
    })?;

    let sample_rate = track
        .codec_params
        .as_ref()
        .and_then(|params| params.audio())
        .and_then(|audio| audio.sample_rate)? as f64;

    if sample_rate <= 0.0 {
        return None;
    }

    track.num_frames.map(|frames| frames as f64 / sample_rate)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(index: usize, start: f32, end: f32, text: &str) -> Cue {
        Cue {
            index,
            start,
            end,
            text: text.to_owned(),
            language: "ar".to_owned(),
        }
    }

    #[test]
    fn progress_tracks_the_last_cue() {
        let mut job = JobData::new("job", "clip.mp4", true);
        job.state = JobState::Running;
        job.duration_seconds = 10.0;
        job.cues.push(cue(1, 0.0, 5.0, "hello"));

        assert!((job.progress() - 0.5).abs() < f32::EPSILON);

        job.cues.push(cue(2, 5.0, 10.0, "world"));

        // Never reports completion before the job is actually done.
        assert!(job.progress() < 1.0);

        job.state = JobState::Done;
        assert_eq!(job.progress(), 1.0);
    }

    #[test]
    fn progress_is_zero_without_a_known_duration() {
        let mut job = JobData::new("job", "clip.mp4", false);
        job.cues.push(cue(1, 0.0, 3.0, "hello"));

        assert_eq!(job.progress(), 0.0);
    }

    #[test]
    fn encoder_collects_trimmed_cues() {
        let store = JobStore::new();
        let shared = store.insert(JobData::new("job", "clip.mp4", true));
        let mut encoder = JobEncoder::new(Arc::clone(&shared));

        encoder
            .write_segment(&cue(1, 0.0, 1.5, "  مرحبا ").to_segment())
            .expect("write cue");
        encoder
            .write_segment(&cue(2, 1.5, 2.0, "   ").to_segment())
            .expect("skip blank cue");
        encoder.close().expect("close");

        let job = lock(&shared);

        assert_eq!(job.cues.len(), 1);
        assert_eq!(job.cues[0].text, "مرحبا");
        assert_eq!(job.cues[0].index, 1);
        assert_eq!(job.stage, "transcribing");
    }

    #[test]
    fn render_produces_srt_with_edited_times() {
        let cues = vec![cue(1, 1.25, 2.5, "first line"), cue(2, 2.5, 4.0, "second")];

        let srt = String::from_utf8(render(&cues, ExportFormat::Srt, false).expect("render srt"))
            .expect("utf8");

        assert!(srt.starts_with("1\n00:00:01,250 --> 00:00:02,500\nfirst line\n"));
        assert!(srt.contains("2\n00:00:02,500 --> 00:00:04,000\nsecond\n"));
    }

    #[test]
    fn render_applies_bidi_protection_when_asked() {
        let cues = vec![cue(1, 0.0, 1.0, "مرحبا بكم يا شباب في GitHub")];

        let plain = String::from_utf8(render(&cues, ExportFormat::Srt, false).expect("render"))
            .expect("utf8");
        let protected = String::from_utf8(render(&cues, ExportFormat::Srt, true).expect("render"))
            .expect("utf8");

        assert!(!plain.contains(scribble::bidi::RLM));
        assert!(protected.contains(scribble::bidi::RLM));
    }

    #[test]
    fn render_json_keeps_cue_times() {
        let cues = vec![cue(1, 0.5, 1.5, "hello")];

        let json: serde_json::Value =
            serde_json::from_slice(&render(&cues, ExportFormat::Json, false).expect("render json"))
                .expect("valid json");

        assert_eq!(json[0]["start_seconds"], 0.5);
        assert_eq!(json[0]["text"], "hello");
    }

    #[test]
    fn export_format_parsing_accepts_aliases() {
        assert_eq!(ExportFormat::parse(" SRT "), Some(ExportFormat::Srt));
        assert_eq!(ExportFormat::parse("webvtt"), Some(ExportFormat::Vtt));
        assert_eq!(ExportFormat::parse("json"), Some(ExportFormat::Json));
        assert_eq!(ExportFormat::parse("txt"), Some(ExportFormat::Txt));
        assert_eq!(ExportFormat::parse("docx"), None);
    }

    #[test]
    fn store_removes_and_prunes_finished_jobs() {
        let store = JobStore::new();
        let shared = store.insert(JobData::new("done", "clip.mp4", false));
        {
            let mut job = lock(&shared);
            job.state = JobState::Done;
        }
        store.insert(JobData::new("running", "clip.mp4", false));

        assert_eq!(store.len(), 2);
        assert!(store.remove("done").is_some());
        assert!(store.get("done").is_none());

        store.prune(Duration::from_secs(0));

        assert_eq!(store.len(), 1);
        assert!(store.get("running").is_some());
    }

    #[test]
    fn probe_duration_reads_the_wav_fixture() {
        let duration =
            probe_duration_seconds(Path::new("tests/fixtures/jfk.wav")).expect("fixture duration");

        assert!(duration > 5.0 && duration < 15.0, "got {duration}");
    }
}
