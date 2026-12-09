# Benchmark fixtures

| File | Source | License |
| --- | --- | --- |
| `jfk.wav` | whisper.cpp sample (Kennedy moon speech) | public domain speech |
| `ar_fatiha.wav` | Al-Fatiha recitation, 12s | recitation of a public text |
| `ar_article.wav` | 22.5s from 64.87s of [File:Airplane article in Arabic Wikipedia.ogg](https://commons.wikimedia.org/wiki/File:Airplane_article_in_Arabic_Wikipedia.ogg), read by Riyad Ismat | public domain |

All clips are mono 16 kHz PCM: `ffmpeg -t 24 -ac 1 -ar 16000 -c:a pcm_s16le`.

`ar_article.wav` reads the lead of the Arabic Wikipedia article "طائرة"; the
reference in `bench/refs/ar_article.txt` is the first sentence of that lead.
The recording is continuous speech from the start (first pause is at 24.9s),
which is why it replaced a draft reading whose first 24 seconds were an
announcement followed by 4.4s of silence.
