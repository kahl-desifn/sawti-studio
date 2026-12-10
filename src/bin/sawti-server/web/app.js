// sawti studio — upload, pick a language, transcribe, review, download.

const el = (id) => document.getElementById(id);

const state = {
  status: null,
  file: null,
  objectUrl: null,
  jobId: null,
  cues: [],
  duration: 0,
  poll: null,
  busy: false,
  activeIndex: -1,
};

// ── formatting helpers ────────────────────────────────────────────────────

function formatTime(seconds) {
  const clamped = Math.max(0, Number(seconds) || 0);
  const ms = Math.round(clamped * 1000);
  const hours = Math.floor(ms / 3600000);
  const minutes = Math.floor((ms % 3600000) / 60000);
  const secs = Math.floor((ms % 60000) / 1000);
  const millis = ms % 1000;

  return (
    String(hours).padStart(2, '0') +
    ':' +
    String(minutes).padStart(2, '0') +
    ':' +
    String(secs).padStart(2, '0') +
    '.' +
    String(millis).padStart(3, '0')
  );
}

function formatClock(seconds) {
  const total = Math.max(0, Math.round(Number(seconds) || 0));
  const minutes = Math.floor(total / 60);
  const secs = total % 60;

  return String(minutes).padStart(2, '0') + ':' + String(secs).padStart(2, '0');
}

function parseTime(text) {
  const raw = String(text || '').trim().replace(',', '.');
  if (!raw) return null;

  const parts = raw.split(':');
  if (parts.length > 3) return null;

  let seconds = 0;
  for (const part of parts) {
    const value = Number(part);
    if (!Number.isFinite(value)) return null;
    seconds = seconds * 60 + value;
  }

  return seconds >= 0 ? seconds : null;
}

function formatBytes(bytes) {
  if (bytes < 1024) return bytes + ' B';
  if (bytes < 1024 * 1024) return (bytes / 1024).toFixed(1) + ' KB';
  return (bytes / (1024 * 1024)).toFixed(1) + ' MB';
}

function currentLangMode() {
  const checked = document.querySelector('input[name="lang-mode"]:checked');

  return checked ? checked.value : 'mixed-segment';
}

// ── interface language ───────────────────────────────────────────────────
//
// The studio ships in Arabic first, because that is who reads it, with an
// English switch for everyone else. `dir` follows the language, so the whole
// layout mirrors instead of just the text.

const STRINGS = {
  ar: {
    'pill.checking': 'جارٍ فحص المحرك…',
    'pill.unreachable': 'المحرك غير متاح',
    'pill.ready': '{count} موديل جاهز',
    'pill.noModels': 'لا يوجد موديل',
    'setup.title': 'أضف موديلاً للبدء',
    'setup.folder': 'مجلد الموديلات',
    'step.upload': 'الرفع',
    'drop.title': 'اسحب ملف فيديو أو صوت هنا',
    'drop.change': 'تغيير',
    'step.language': 'اللغة',
    'lang.arabic': 'عربي',
    'lang.english': 'إنجليزي',
    'lang.mixed': 'مختلط <em>في نفس الجملة</em>',
    'lang.auto': 'تلقائي <em>لكل مقطع</em>',
    'step.transcribe': 'النسخ',
    'action.transcribe': 'ابدأ النسخ',
    'progress.idle': 'جاهز',
    'progress.queued': 'في الانتظار',
    'progress.uploading': 'جارٍ الرفع',
    'progress.left': 'باقي {time}',
    'adv.title': 'إعدادات متقدمة',
    'adv.hint': 'الموديل · البرومبت · حجم السطر · BiDi · VAD',
    'field.model': 'الموديل',
    'model.defaultHint': 'المتوازن هو الافتراضي؛ الدقيق أبطأ ~5×.',
    'field.maxWords': 'أقصى عدد كلمات في السطر',
    'field.maxChars': 'أقصى عدد حروف في السطر',
    'field.prompt': 'برومبت مبدئي <em>اختياري</em>',
    'field.bidi': 'إصلاح اتجاه العربي/الإنجليزي',
    'field.vad': 'كشف الكلام (VAD)',
    'transcript.title': 'النص',
    'transcript.hint': 'اضغط على سطر للانتقال · عدّل النص أو التوقيت · التنزيل يشمل تعديلاتك',
    'cues.count': '{count} سطر',
    'noModels': 'لا يوجد موديل',
    'failed': 'فشل: {message}',
    'stage.transcribing': 'جارٍ النسخ',
    'stage.decoding': 'جارٍ فك الترميز',
    'stage.segmenting': 'جارٍ التقسيم',
    'stage.uploading': 'جارٍ الرفع',
  },
  en: {
    'pill.checking': 'checking engine…',
    'pill.unreachable': 'engine unreachable',
    'pill.ready': '{count} models ready',
    'pill.noModels': 'no models',
    'setup.title': 'Add a model to get started',
    'setup.folder': 'models folder',
    'step.upload': 'Upload',
    'drop.title': 'Drop a video or audio file',
    'drop.change': 'change',
    'step.language': 'Language',
    'lang.arabic': 'Arabic',
    'lang.english': 'English',
    'lang.mixed': 'Mixed <em>same sentence</em>',
    'lang.auto': 'Auto <em>per segment</em>',
    'step.transcribe': 'Transcribe',
    'action.transcribe': 'Transcribe',
    'progress.idle': 'idle',
    'progress.queued': 'queued',
    'progress.uploading': 'uploading',
    'progress.left': '{time} left',
    'adv.title': 'Advanced settings',
    'adv.hint': 'model · prompt · cue size · BiDi · VAD',
    'field.model': 'Model',
    'model.defaultHint': 'balanced is the default; accurate is about 5x slower.',
    'field.maxWords': 'Max words per line',
    'field.maxChars': 'Max characters per line',
    'field.prompt': 'Initial prompt <em>optional</em>',
    'field.bidi': 'Fix Arabic/English BiDi',
    'field.vad': 'Voice activity detection',
    'transcript.title': 'Transcript',
    'transcript.hint': 'Click a cue to seek · edit text or timings inline · downloads include your edits',
    'cues.count': '{count} cues',
    'noModels': 'no models found',
    'failed': 'failed: {message}',
    'stage.transcribing': 'transcribing',
    'stage.decoding': 'decoding',
    'stage.segmenting': 'segmenting',
    'stage.uploading': 'uploading',
  },
};

let uiLanguage = 'ar';

function t(key, vars) {
  const table = STRINGS[uiLanguage] || STRINGS.en;
  let text = table[key] !== undefined ? table[key] : (STRINGS.en[key] !== undefined ? STRINGS.en[key] : key);
  Object.keys(vars || {}).forEach((name) => {
    text = text.split('{' + name + '}').join(String(vars[name]));
  });
  return text;
}

/// Server stage names are English identifiers; translate the ones we know.
function stageLabel(stage) {
  const table = STRINGS[uiLanguage] || STRINGS.en;
  const key = 'stage.' + String(stage || '').toLowerCase();
  return table[key] !== undefined ? t(key) : String(stage || '');
}

function applyLanguage(language) {
  uiLanguage = language === 'en' ? 'en' : 'ar';
  const root = document.documentElement;
  root.lang = uiLanguage;
  root.dir = uiLanguage === 'ar' ? 'rtl' : 'ltr';

  document.querySelectorAll('[data-i18n]').forEach((node) => {
    node.textContent = t(node.getAttribute('data-i18n'));
  });
  document.querySelectorAll('[data-i18n-html]').forEach((node) => {
    node.innerHTML = t(node.getAttribute('data-i18n-html'));
  });

  const toggle = el('ui-lang');
  if (toggle) toggle.textContent = uiLanguage === 'ar' ? 'EN' : 'ع';

  // The cue counter carries a number, so it is filled here instead of through
  // data-i18n, which would leave the raw {count} template on screen.
  const counter = el('cue-count');
  if (counter) counter.textContent = t('cues.count', { count: state.cues.length });

  updateModelHint();
}

// ── engine status ─────────────────────────────────────────────────────────

// Model levels shown next to the file name. The wording matches the numbers in
// `bench/`: small is the default, the accurate models cost several times more
// time for the same English result.
const MODEL_LEVELS = [
  {
    files: ['ggml-tiny.bin', 'ggml-base.bin'],
    label: 'fast',
    labelAr: 'سريع',
    hint: 'fast: quickest, and it makes more mistakes, especially in Arabic.',
    hintAr: 'سريع: الأسرع، وأخطاؤه أكثر، خصوصاً في العربي.',
  },
  {
    files: ['ggml-small.bin'],
    label: 'balanced',
    labelAr: 'متوازن',
    hint: 'balanced: the default. Clean English and usable Arabic.',
    hintAr: 'متوازن: الافتراضي. إنجليزي نظيف وعربي مقبول.',
  },
  {
    files: ['ggml-medium.bin'],
    label: 'accurate',
    labelAr: 'دقيق',
    hint: 'accurate: about 4x slower than balanced, and it is not better at English.',
    hintAr: 'دقيق: أبطأ ~4× من المتوازن، ومش أحسن في الإنجليزي.',
  },
  {
    files: ['ggml-large-v3-turbo.bin'],
    label: 'accurate',
    labelAr: 'دقيق',
    hint: 'accurate: about 5x slower than balanced. Best Arabic of the four.',
    hintAr: 'دقيق: أبطأ ~5× من المتوازن. أحسن عربي في الأربعة.',
  },
];

function modelLevel(name) {
  return MODEL_LEVELS.find((level) => level.files.includes(name)) || null;
}

function levelLabel(level) {
  return uiLanguage === 'ar' ? level.labelAr : level.label;
}

function levelHint(level) {
  return uiLanguage === 'ar' ? level.hintAr : level.hint;
}

function modelOptionLabel(name) {
  const level = modelLevel(name);
  return level ? name + ' — ' + levelLabel(level) : name;
}

// Settings survive a reload. Everything here is local to the browser: the
// server keeps no per-user state, so the studio reopens the way you left it.
const SETTINGS_KEY = 'sawti.settings.v1';

function readSettings() {
  try {
    return JSON.parse(window.localStorage.getItem(SETTINGS_KEY) || '{}') || {};
  } catch (err) {
    return {};
  }
}

function writeSettings() {
  const data = {
    prompt: el('prompt').value,
    'max-words': el('max-words').value,
    'max-chars': el('max-chars').value,
    'model-key': el('model-key').value,
    'fix-bidi': el('fix-bidi').checked,
    'use-vad': el('use-vad').checked,
    'ui-lang': uiLanguage,
  };
  try {
    window.localStorage.setItem(SETTINGS_KEY, JSON.stringify(data));
  } catch (err) {
    // Private mode or a full quota: the studio still works, it just forgets.
  }
}

/// Restore the text fields that exist before the model list arrives.
function restoreTextSettings() {
  const saved = readSettings();
  if (typeof saved.prompt === 'string') el('prompt').value = saved.prompt;
  if (saved['max-words']) el('max-words').value = saved['max-words'];
  if (saved['max-chars']) el('max-chars').value = saved['max-chars'];
  if (typeof saved['fix-bidi'] === 'boolean') el('fix-bidi').checked = saved['fix-bidi'];
  return saved;
}

/// Pick the saved model when it is installed, otherwise the server default.
function restoreModelSetting(saved) {
  const select = el('model-key');
  const wanted = saved && saved['model-key'];
  if (!wanted) return;
  const has = Array.prototype.some.call(select.options, (option) => option.value === wanted);
  if (has) select.value = wanted;
}

function updateModelHint() {
  const hint = el('model-hint');
  if (!hint) return;

  const select = el('model-key');
  const level = select && select.value ? modelLevel(select.value) : null;
  hint.textContent = level ? levelHint(level) : t('model.defaultHint');
}

async function refreshStatus() {
  try {
    const res = await fetch('/api/status');
    state.status = await res.json();
  } catch (err) {
    setPill(t('pill.unreachable'), 'pill-warn');
    showSetup('Could not reach the server: ' + err);
    return;
  }

  const status = state.status;
  const models = status.models || [];

  el('model-key').innerHTML = '';
  if (models.length === 0) {
    const option = document.createElement('option');
    option.value = '';
    option.textContent = t('noModels');
    el('model-key').appendChild(option);
  } else {
    models.forEach((name) => {
      const option = document.createElement('option');
      option.value = name;
      option.textContent = modelOptionLabel(name);
      if (name === status.default_model) option.selected = true;
      el('model-key').appendChild(option);
    });
  }

  restoreModelSetting(readSettings());
  updateModelHint();

  if (status.ready) {
    setPill(t('pill.ready', { count: models.length }), 'pill-ok');
    el('setup-banner').classList.add('hidden');
    el('use-vad').disabled = !status.vad_available;
    if (!status.vad_available) el('use-vad').checked = false;
    else if (readSettings()['use-vad'] === true) el('use-vad').checked = true;
  } else {
    setPill(t('pill.noModels'), 'pill-warn');
    showSetup(status.error || 'No whisper model found.');
    el('models-dir').textContent = status.models_dir || './models';
  }

  updateTranscribeState();
}

function setPill(text, variant) {
  const pill = el('engine-pill');
  pill.textContent = text;
  pill.className = 'pill ' + (variant || '');
}

function showSetup(message) {
  el('setup-banner').classList.remove('hidden');
  el('setup-error').textContent = message;
}

// ── file selection ────────────────────────────────────────────────────────

function setFile(file) {
  if (!file) return;

  state.file = file;
  state.cues = [];

  if (state.objectUrl) URL.revokeObjectURL(state.objectUrl);
  state.objectUrl = URL.createObjectURL(file);

  const player = el('player');
  player.src = state.objectUrl;
  player.load();

  const chip = el('file-chip');
  chip.querySelector('.file-chip-name').textContent = file.name;
  chip.querySelector('.file-chip-size').textContent = formatBytes(file.size);
  chip.classList.remove('hidden');
  el('drop-zone').querySelector('.drop-inner').classList.add('hidden');

  el('studio').classList.remove('hidden');
  el('studio')
    .querySelector('.player-card')
    .classList.toggle('audio-only', Boolean(file.type && file.type.startsWith('audio/')));

  el('cue-count').textContent = t('cues.count', { count: 0 });
  el('media-duration').textContent = '';
  renderTranscript([]);
  setProgress(0, 'ready');

  updateTranscribeState();
}

function updateTranscribeState() {
  const ready = Boolean(state.status && state.status.ready);
  el('transcribe').disabled = !ready || !state.file || state.busy;
}

// ── job lifecycle ─────────────────────────────────────────────────────────

function setBusy(busy) {
  state.busy = busy;
  el('drop-zone').classList.toggle('busy', busy);
  updateTranscribeState();
}

function setProgress(ratio, label, indeterminate) {
  const bar = el('progress-bar');
  const clamped = Math.max(0, Math.min(1, Number(ratio) || 0));

  bar.classList.toggle('indeterminate', Boolean(indeterminate));
  if (!indeterminate) bar.style.width = Math.round(clamped * 100) + '%';
  el('progress-label').textContent = label;
}

function failJob(message) {
  if (state.poll) {
    clearInterval(state.poll);
    state.poll = null;
  }

  setBusy(false);
  setProgress(0, 'failed');
  el('progress-label').title = message || '';
  el('progress-label').textContent = t('failed', { message: message || 'unknown error' });
}

function startJob() {
  if (!state.file || state.busy) return;

  setBusy(true);
  setProgress(0, t('progress.uploading'));

  const form = new FormData();
  form.append('file', state.file, state.file.name);
  form.append('lang_mode', currentLangMode());
  form.append('model_key', el('model-key').value);
  form.append('prompt', el('prompt').value);
  form.append('max_words', el('max-words').value);
  form.append('max_chars', el('max-chars').value);
  form.append('fix_bidi', el('fix-bidi').checked ? 'true' : 'false');
  form.append('enable_vad', el('use-vad').checked ? 'true' : 'false');

  const request = new XMLHttpRequest();
  request.open('POST', '/api/jobs');

  request.upload.onprogress = (event) => {
    if (!event.lengthComputable) return;
    const ratio = event.loaded / event.total;
    setProgress(ratio, 'uploading ' + Math.round(ratio * 100) + '%');
  };

  request.onload = () => {
    let payload = null;
    try {
      payload = JSON.parse(request.responseText);
    } catch (err) {
      payload = null;
    }

    if (request.status < 200 || request.status >= 300) {
      failJob((payload && payload.error) || 'server returned ' + request.status);
      return;
    }

    state.jobId = payload.id;
    setProgress(0, t('progress.queued'), true);
    pollJob();
  };

  request.onerror = () => failJob('upload failed');
  request.send(form);
}

function pollJob() {
  if (state.poll) clearInterval(state.poll);

  const tick = async () => {
    if (!state.jobId) return;

    let job = null;
    try {
      const res = await fetch('/api/jobs/' + encodeURIComponent(state.jobId));
      job = await res.json();
      if (!res.ok) {
        failJob((job && job.error) || 'job lookup failed');
        return;
      }
    } catch (err) {
      failJob('lost contact with the server');
      return;
    }

    if (job.duration_seconds > 0) {
      state.duration = job.duration_seconds;
      el('media-duration').textContent = formatClock(job.duration_seconds);
    }

    if (job.state === 'failed') {
      failJob(job.error || 'transcription failed');
      return;
    }

    if (job.state === 'done') {
      clearInterval(state.poll);
      state.poll = null;
      setProgress(1, t('cues.count', { count: job.cue_count }) + ' · ' + Math.round(job.elapsed_seconds) + 's');
      setBusy(false);
      loadCues();
      el('studio').scrollIntoView({ behavior: 'smooth', block: 'start' });
      return;
    }

    setProgress(job.progress, progressLabel(job), job.progress <= 0);
  };

  tick();
  state.poll = setInterval(tick, 800);
}

/// "transcribing 42% · 1:20 left", so the wait has a size.
function progressLabel(job) {
  if (job.state === 'queued') return t('progress.queued');
  const percent = Math.round((Number(job.progress) || 0) * 100);
  const left = estimateRemaining(job);
  const suffix = left ? ' · ' + t('progress.left', { time: left }) : '';
  return stageLabel(job.stage) + ' ' + percent + '%' + suffix;
}

function estimateRemaining(job) {
  const progress = Number(job.progress) || 0;
  const elapsed = Number(job.elapsed_seconds) || 0;
  // Below a few percent the rate is mostly upload noise, so no estimate.
  if (progress < 0.05 || elapsed < 2) return '';
  const remaining = (elapsed / progress) * (1 - progress);
  if (!Number.isFinite(remaining) || remaining <= 0) return '';
  return formatClock(remaining);
}

async function loadCues() {
  try {
    const res = await fetch('/api/jobs/' + encodeURIComponent(state.jobId) + '/cues');
    const payload = await res.json();
    if (!res.ok) {
      failJob((payload && payload.error) || 'could not read cues');
      return;
    }

    state.cues = payload.cues || [];
    state.duration = payload.duration_seconds || state.duration;
    if (state.duration > 0) el('media-duration').textContent = formatClock(state.duration);
    renderTranscript(state.cues);
  } catch (err) {
    failJob('could not read cues');
  }
}

// ── transcript ────────────────────────────────────────────────────────────

function renderTranscript(cues) {
  const host = el('transcript');
  host.innerHTML = '';
  el('cue-count').textContent = t('cues.count', { count: cues.length });

  if (!cues.length) {
    const empty = document.createElement('p');
    empty.className = 'empty';
    empty.textContent = 'No cues yet. Pick a file and press Transcribe.';
    host.appendChild(empty);
    return;
  }

  const fragment = document.createDocumentFragment();

  cues.forEach((cue, index) => {
    const row = document.createElement('div');
    row.className = 'cue';
    row.dataset.index = String(index);

    const head = document.createElement('div');
    head.className = 'cue-head';

    const number = document.createElement('span');
    number.className = 'cue-index';
    number.textContent = String(index + 1);

    const start = document.createElement('input');
    start.className = 'cue-time';
    start.value = formatTime(cue.start);
    start.spellcheck = false;

    const separator = document.createElement('span');
    separator.className = 'cue-sep';
    separator.textContent = '→';

    const end = document.createElement('input');
    end.className = 'cue-time';
    end.value = formatTime(cue.end);
    end.spellcheck = false;

    const text = document.createElement('div');
    text.className = 'cue-text';
    text.dir = 'auto';
    text.spellcheck = false;
    text.contentEditable = 'plaintext-only';
    text.textContent = cue.text;

    start.addEventListener('change', () => commitTime(index, 'start', start));
    end.addEventListener('change', () => commitTime(index, 'end', end));
    text.addEventListener('input', () => {
      state.cues[index].text = text.textContent;
    });

    row.addEventListener('click', (event) => {
      if (event.target === text || event.target === start || event.target === end) return;
      seekToCue(index);
    });

    head.append(number, start, separator, end);
    row.append(head, text);
    fragment.appendChild(row);
  });

  host.appendChild(fragment);
}

function commitTime(index, field, input) {
  const cue = state.cues[index];
  if (!cue) return;

  const parsed = parseTime(input.value);
  if (parsed === null) {
    input.value = formatTime(cue[field]);
    return;
  }

  cue[field] = parsed;
  if (cue.end < cue.start) cue.end = cue.start;

  const row = el('transcript').children[index];
  if (row) {
    const inputs = row.querySelectorAll('.cue-time');
    inputs[0].value = formatTime(cue.start);
    inputs[1].value = formatTime(cue.end);
  }
}

function seekToCue(index) {
  const cue = state.cues[index];
  if (!cue) return;

  const player = el('player');
  player.currentTime = cue.start;
  const playing = player.play();
  if (playing && typeof playing.catch === 'function') playing.catch(() => {});
  highlight(index);
}

function highlight(index) {
  if (index === state.activeIndex) return;

  const rows = el('transcript').children;
  if (state.activeIndex >= 0 && rows[state.activeIndex]) {
    rows[state.activeIndex].classList.remove('active');
  }

  state.activeIndex = index;

  if (index >= 0 && rows[index]) {
    rows[index].classList.add('active');
    rows[index].scrollIntoView({ block: 'nearest', behavior: 'smooth' });
  }
}

function syncHighlight() {
  if (!state.cues.length) return;

  const time = el('player').currentTime;
  let active = -1;

  for (let index = 0; index < state.cues.length; index += 1) {
    const cue = state.cues[index];
    if (time >= cue.start && time < cue.end) {
      active = index;
      break;
    }
    if (cue.start > time) break;
  }

  highlight(active);
}

// ── downloads ─────────────────────────────────────────────────────────────

function baseName() {
  const name = state.file ? state.file.name : 'transcript';
  return name.replace(/\.[^.]+$/, '') || 'transcript';
}

async function download(format) {
  if (!state.cues.length) return;

  const payload = {
    fix_bidi: el('fix-bidi').checked,
    cues: state.cues.map((cue) => ({
      start: cue.start,
      end: cue.end,
      text: cue.text,
      language: cue.language || '',
    })),
  };

  const res = await fetch('/api/export/' + format, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(payload),
  });

  if (!res.ok) {
    let message = 'export failed';
    try {
      const body = await res.json();
      if (body && body.error) message = body.error;
    } catch (err) {
      /* keep the default message */
    }
    failJob(message);
    return;
  }

  const blob = await res.blob();
  const url = URL.createObjectURL(blob);
  const link = document.createElement('a');
  link.href = url;
  link.download = baseName() + '.' + format;
  document.body.appendChild(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 2000);
}

// ── wiring ────────────────────────────────────────────────────────────────

function wire() {
  const dropZone = el('drop-zone');
  const input = el('file-input');

  dropZone.addEventListener('click', () => input.click());
  dropZone.addEventListener('keydown', (event) => {
    if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault();
      input.click();
    }
  });

  input.addEventListener('change', () => {
    if (input.files && input.files[0]) setFile(input.files[0]);
  });

  ['dragenter', 'dragover'].forEach((type) => {
    dropZone.addEventListener(type, (event) => {
      event.preventDefault();
      dropZone.classList.add('dragging');
    });
  });

  ['dragleave', 'dragend'].forEach((type) => {
    dropZone.addEventListener(type, () => dropZone.classList.remove('dragging'));
  });

  dropZone.addEventListener('drop', (event) => {
    event.preventDefault();
    dropZone.classList.remove('dragging');
    const file = event.dataTransfer && event.dataTransfer.files && event.dataTransfer.files[0];
    if (file) setFile(file);
  });

  document.addEventListener('dragover', (event) => event.preventDefault());
  document.addEventListener('drop', (event) => event.preventDefault());

  el('transcribe').addEventListener('click', startJob);
  el('model-key').addEventListener('change', () => {
    updateModelHint();
    writeSettings();
  });

  restoreTextSettings();

  const toggle = el('ui-lang');
  if (toggle) {
    toggle.addEventListener('click', () => {
      applyLanguage(uiLanguage === 'ar' ? 'en' : 'ar');
      writeSettings();
    });
  }
  applyLanguage(readSettings()['ui-lang'] || 'ar');
  ['prompt', 'max-words', 'max-chars'].forEach((id) => {
    el(id).addEventListener('input', writeSettings);
  });
  ['fix-bidi', 'use-vad'].forEach((id) => {
    el(id).addEventListener('change', writeSettings);
  });
  el('player').addEventListener('timeupdate', syncHighlight);
  el('player').addEventListener('seeked', syncHighlight);
  el('player').addEventListener('loadedmetadata', () => {
    const player = el('player');
    if (Number.isFinite(player.duration) && player.duration > 0) {
      el('media-duration').textContent = formatClock(player.duration);
    }
  });

  document.querySelectorAll('[data-format]').forEach((button) => {
    button.addEventListener('click', () => download(button.dataset.format));
  });
}

wire();
refreshStatus();
