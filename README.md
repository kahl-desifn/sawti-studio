![Sawti Studio: local speech-to-text for audio and video](docs/banner.png)

[![CI](https://github.com/kahl-desifn/sawti-studio/actions/workflows/ci.yaml/badge.svg)](https://github.com/kahl-desifn/sawti-studio/actions/workflows/ci.yaml)
[![Latest release](https://img.shields.io/github/v/release/kahl-desifn/sawti-studio)](https://github.com/kahl-desifn/sawti-studio/releases/latest)
[![License: MIT](https://img.shields.io/github/license/kahl-desifn/sawti-studio)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20Linux-blue)](https://github.com/kahl-desifn/sawti-studio/releases/latest)
[![Rust](https://img.shields.io/badge/rust-stable-orange)](https://www.rust-lang.org/)

# Sawti Studio

Local speech-to-text for audio and video. Everything runs on your machine: no
uploads, no account, no API key.

Sawti Studio is a Rust transcription engine built on Whisper, with a browser
studio for editing transcripts, a CLI, an HTTP server and a library you can
embed. It is a fork of [itsmontoya/scribble](https://github.com/itsmontoya/scribble),
renamed and extended with the single-file Windows and Linux builds below.

## Demo

![Sawti Studio: upload a clip, transcribe it, review the cues](docs/demo.gif)

Drop a file, pick the language, press **Transcribe**, then review the cues beside
the player, edit them inline, and export SRT, VTT, JSON or TXT.

The clip is the 7-second JFK sample that ships with whisper.cpp, transcribed with
the `ggml-tiny` model on a single CPU core, which is why the timer reads 47
seconds. On a normal desktop the same file takes a second or two.

## Download & install

Every build below is a single file. Pick one from the
[latest release](https://github.com/kahl-desifn/sawti-studio/releases/latest)
(currently **v0.1.3**):

| Download | Platform | Size | Notes |
| --- | --- | --- | --- |
| [`sawti-studio.exe`](https://github.com/kahl-desifn/sawti-studio/releases/latest/download/sawti-studio.exe) | Windows 10/11, x64 | 12.4 MB | CPU build. Works on any x64 machine. |
| [`sawti-studio-vulkan.exe`](https://github.com/kahl-desifn/sawti-studio/releases/latest/download/sawti-studio-vulkan.exe) | Windows 10/11, x64 | 65.9 MB | GPU build for a graphics card that supports Vulkan. |
| [`sawti-studio_0.1.3_amd64.deb`](https://github.com/kahl-desifn/sawti-studio/releases/download/v0.1.3/sawti-studio_0.1.3_amd64.deb) | Ubuntu 22.04+ / Debian 12+ | 4.2 MB | Installs `sawti-studio` plus a desktop entry and a systemd user unit. |

Checksums (SHA-256) for every file are in the release notes.

### Windows

1. Download `sawti-studio.exe` and double-click it. Nothing is installed, no
   admin rights, no PATH changes; you can move the file anywhere or delete it
   when you are done.
2. The first run downloads the Whisper model (about 1.6 GB) into a `models`
   folder next to the exe, with a progress bar. Later runs start straight away.
3. Your browser opens on <http://127.0.0.1:8080>. Keep the console window open
   while you work; closing it stops the server.

The exe is not code-signed yet, so Windows shows "unknown publisher" on the
first run: choose **More info**, then **Run anyway**.

### Linux (x86_64)

```bash
sudo apt install ./sawti-studio_0.1.3_amd64.deb
```

Then start **Sawti Studio** from your applications menu, or run:

```bash
sawti-studio
```

The first run downloads the models into `~/.local/share/sawti-studio/models`,
then opens the studio on <http://127.0.0.1:8080>. To keep it running in the
background:

```bash
systemctl --user enable --now sawti-studio
```

The package is built against glibc 2.35, so it works on Ubuntu 22.04 or newer
and on Debian 12 or newer.

### Which Windows build?

- `sawti-studio.exe` is the safe choice. It runs on the CPU everywhere.
- `sawti-studio-vulkan.exe` uses your GPU through Vulkan and is noticeably
  faster on long files. Use it if your graphics card supports Vulkan (most
  discrete GPUs from the last decade do). When in doubt, take the CPU build.
- The Vulkan build is newer and has been exercised in CI but not yet on a wide
  range of real graphics cards, so treat it as the faster option rather than the
  default one.

## What it does

- Transcribes audio **or** video: MP4, MKV, WebM, MP3, WAV, M4A, FLAC and more.
  Files are decoded and resampled internally, so there is no preprocessing step.
- Handles Arabic, English and the mixed way people actually talk: pin Arabic,
  pin English, keep Arabic detection with a bilingual prompt so Latin words stay
  in Latin script (`mixed`), or detect the language per segment
  (`mixed-segment`).
- Can translate to English (`--enable-translation-to-english`).
- Exports **SRT**, **VTT**, **JSON** or plain text, with your edits applied.
- Serves a studio in the browser: drag a file in, follow progress, then edit cue
  text and timings beside the player (click a cue to seek), and download the
  result.
- Adds a Right-to-Left Mark to Arabic-dominant lines that mix in Latin letters or
  digits, so Premiere Pro, CapCut and VLC keep the reading order.

## Command line

The released Windows and Linux builds are the studio. The CLI is `sawti-cli`,
built from source (see below):

```bash
sawti-cli \
  --model ./models/ggml-large-v3-turbo.bin \
  --vad-model ./models/ggml-silero-v6.2.0.bin \
  --input ./interview.mp4 \
  --lang-mode mixed \
  --format srt > interview.srt
```

The flags you will reach for most:

| Flag | Meaning |
| --- | --- |
| `-m, --model` | Whisper model file (required) |
| `-v, --vad-model` | Silero VAD model file (required) |
| `-i, --input` | audio/video file, or `-` to read from stdin |
| `-o, --output-type`, `--format` | `srt`, `vtt`, `json` or `txt` |
| `--lang-mode` | `ar`, `en`, `mixed` or `mixed-segment` |
| `-l, --language` | pin the language; auto-detected when omitted |
| `--prompt` | initial prompt (names, technical terms) |
| `--enable-vad` | skip silence (VAD is on by default) |
| `--no-vad` | turn voice activity detection off |
| `-t, --enable-translation-to-english` | translate the transcript to English |
| `--max-words`, `--max-chars`, `--max-duration-ms` | cue re-segmentation (defaults 7 / 42 / 4000) |
| `--no-resegment` | keep the raw ASR segments |
| `--no-fix-bidi` | do not add the RTL mark to mixed Arabic lines |

Output goes to stdout by default. `model-downloader --list` shows the known
model names, and `model-downloader --name large-v3-turbo` downloads one into
`./models`.

## Build from source

Sawti Studio targets Rust **stable** (see `rust-toolchain.toml`).

```bash
cargo build --release --features bin-sawti-server   # the studio
cargo build --release --features bin-sawti-cli      # the CLI
cargo build --release --features bin-model-downloader  # the model downloader
```

The helper scripts wrap the same builds:

```bash
./scripts/build-all.sh
./scripts/build.sh sawti-cli ./dist
```

To package the studio as a `.deb` on Linux:

```bash
bash packaging/linux/build-deb.sh 0.1.3 target/release/sawti-server dist
```

GPU backends are Cargo features passed through to whisper-rs: `cuda`, `metal`,
`hipblas`, `vulkan`, `coreml`. They need the matching system toolchain
installed; see the whisper-rs documentation.

## Requirements

To run a released build:

- Windows 10/11 on x64, or Linux x86_64 with glibc 2.35+ (Ubuntu 22.04+,
  Debian 12+).
- About 2 GB of free disk for the models, and a browser for the studio.

To build from source:

- Rust stable with `rustup`.
- A C/C++ toolchain, `cmake` and `pkg-config` (whisper.cpp is compiled during the
  build).
- `libclang` for bindgen.
- On Linux, `libgomp1` and `libstdc++6` at runtime.

## Library usage

Sawti Studio is also a library you can embed:

```rust
use sawti::{Opts, OutputType, Sawti};
use std::fs::File;

let mut sawti = Sawti::new(
    ["./models/ggml-large-v3-turbo.bin"],
    "./models/ggml-silero-v6.2.0.bin",
)?;

let mut input = File::open("audio.wav")?;
let mut output = Vec::new();

let opts = Opts {
    model_key: None,
    enable_translate_to_english: false,
    enable_voice_activity_detection: true,
    language: None,
    output_type: OutputType::Json,
    incremental_min_window_seconds: 1,
};

sawti.transcribe(&mut input, &mut output, &opts)?;
println!("{}", String::from_utf8(output)?);
```

## Development

See [`STYLEGUIDE.md`](STYLEGUIDE.md) for code style and repo checks, and
[`CONTRIBUTING.md`](CONTRIBUTING.md) for how to propose changes. Release notes
live in [`CHANGELOG.md`](CHANGELOG.md) and on the releases page.

## Credits

Sawti Studio is a fork of [itsmontoya/scribble](https://github.com/itsmontoya/scribble)
by Josh Montoya, which is MIT licensed. The transcription engine, the whisper
backend and the original studio UI come from that project; this fork renames it,
ships single-file Windows and Linux builds, and packages the Linux app as a
`.deb`.

## License

MIT. See [`LICENSE`](LICENSE). The original copyright notice is kept in full.
