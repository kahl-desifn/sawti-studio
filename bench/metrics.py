"""Print one markdown table row for a benchmark run."""
import difflib
import json
import re
import sys

def norm(s: str) -> str:
    s = s.lower()
    s = re.sub(r"[\u064B-\u065F\u0670\u06D6-\u06ED]", "", s)
    s = re.sub(r"[^\w\s\u0600-\u06FF]", " ", s)
    s = re.sub(r"[أإآ]", "ا", s)
    s = re.sub(r"ى", "ي", s)
    s = re.sub(r"ة", "ه", s)
    return re.sub(r"\s+", " ", s).strip()

def errors(ref, hyp):
    sm = difflib.SequenceMatcher(None, ref, hyp)
    return sum(max(i2 - i1, j2 - j1) for tag, i1, i2, j1, j2 in sm.get_opcodes() if tag != "equal")

def main() -> None:
    out_path, ref_path, model, clip, audio_s, elapsed_s = sys.argv[1:7]
    ref = norm(open(ref_path, encoding="utf-8").read())
    cues = json.load(open(out_path, encoding="utf-8"))
    hyp = norm(" ".join(cue["text"] for cue in cues))
    ref_words, hyp_words = ref.split(), hyp.split()
    wer = errors(ref_words, hyp_words) / max(1, len(ref_words))
    cer = errors(list(ref.replace(" ", "")), list(hyp.replace(" ", ""))) / max(1, len(ref.replace(" ", "")))
    audio, elapsed = float(audio_s), float(elapsed_s)
    print(
        f"| {model} | {clip} | {len(cues)} | {elapsed:.1f}s | {elapsed / audio:.2f} | "
        f"{wer * 100:.1f}% | {cer * 100:.1f}% |"
    )

if __name__ == "__main__":
    main()
