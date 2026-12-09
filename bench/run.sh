#!/usr/bin/env bash
# Benchmark the transcription models on the reference clips.
# usage: bash bench/run.sh <models-dir> [model ...]
set -uo pipefail

# The benchmark is a diagnostic run: keep whisper's per-window numbers in the log so a
# zero-cue result can be explained instead of guessed at. Set SAWTI_DEBUG_WHISPER=0 to quiet it.
export SAWTI_DEBUG_WHISPER="${SAWTI_DEBUG_WHISPER:-1}"

models_dir=${1:?models dir}
shift || true
models=("$@")
if [ ${#models[@]} -eq 0 ]; then
  models=(ggml-tiny.bin ggml-base.bin ggml-small.bin ggml-medium.bin ggml-large-v3-turbo.bin)
fi

bin=./target/release/sawti-cli
vad="$models_dir/ggml-silero-v6.2.0.bin"

echo "| model | clip | cues | time | RTF | WER | CER |"
echo "| --- | --- | --- | --- | --- | --- | --- |"

run_one() {
  local model=$1 clip=$2 ref=$3 tag=$4 prefix=$5
  local name
  name=$(basename "$model")
  local audio
  audio=$(ffprobe -v error -show_entries format=duration -of csv=p=0 "$clip")
  local out
  out=$(mktemp)
  local start end
  start=$(date +%s%N)
  if ! $prefix "$bin" -m "$models_dir/$name" -v "$vad" -i "$clip" -o json >"$out"; then
    echo "| $name | $tag | - | failed | - | - | - |"
    rm -f "$out"
    return
  fi
  end=$(date +%s%N)
  python3 bench/metrics.py "$out" "$ref" "$name" "$tag" "$audio" "$(python3 -c "print(($end-$start)/1e9)")"
  rm -f "$out"
}

for model in "${models[@]}"; do
  run_one "$model" bench/fixtures/jfk.wav bench/refs/en.txt en ""
  run_one "$model" bench/fixtures/ar_fatiha.wav bench/refs/ar.txt ar ""
done

# Does VAD keep the Arabic clip? A VAD that finds no speech leaves an empty stream, which shows up
# as zero cues, so the cue count with VAD on is printed separately.
if [ -f "$vad" ]; then
  vad_out=$(mktemp)
  if ./target/release/sawti-cli -m "$models_dir/ggml-tiny.bin" -v "$vad" -i bench/fixtures/ar_fatiha.wav -o json --enable-vad >"$vad_out" 2>/dev/null; then
    vad_cues=$(python3 -c "import json;print(len(json.load(open('$vad_out'))))" 2>/dev/null || echo "unreadable")
  else
    vad_cues="failed"
  fi
  echo "vad-cues: tiny ar with --enable-vad -> $vad_cues"
  rm -f "$vad_out"
fi

# One core vs all cores, so the thread scaling is visible next to the model table.
if [ -f "$models_dir/ggml-small.bin" ]; then
  run_one ggml-small.bin bench/fixtures/jfk.wav bench/refs/en.txt en-1core "taskset -c 0"
  run_one ggml-small.bin bench/fixtures/jfk.wav bench/refs/en.txt en-allcores ""
fi
