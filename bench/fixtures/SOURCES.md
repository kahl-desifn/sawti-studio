# Benchmark fixtures

| File | Source | License |
| --- | --- | --- |
| `jfk.wav` | whisper.cpp sample (Kennedy moon speech) | public domain speech |
| `ar_fatiha.wav` | Al-Fatiha recitation, 12s | recitation of a public text |
| `ar_maroc.wav` | First 24s of [File:Maroc 1.ogg](https://commons.wikimedia.org/wiki/File:Maroc_1.ogg), a reading of ar.wikipedia oldid 4124188 | CC BY-SA 3.0 |

`ar_maroc.wav` is mono 16 kHz PCM, trimmed with `ffmpeg -t 24 -ac 1 -ar 16000`.
The reference text in `bench/refs/ar_maroc.txt` is the lead paragraph of that
revision, so it matches the read audio rather than the current article.
