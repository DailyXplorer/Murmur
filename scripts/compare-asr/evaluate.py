"""Compare warmed local speech engines with no cloud calls or real recordings."""
from contextlib import contextmanager
import itertools
import json
import os
from pathlib import Path
import statistics
import subprocess
import sys
import time

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[1] / "src-tauri/swift/MurmurMeetingsHelper/smoke"))
from compare_helpers import edits, tokens


@contextmanager
def worker(args):
    with subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          encoding="utf-8") as proc:
        try:
            yield proc
        finally:
            proc.stdin.close()
            if proc.wait(timeout=60):
                raise RuntimeError(f"Worker exited with {proc.returncode}")


def exchange(proc, request):
    proc.stdin.write(json.dumps(request) + "\n")
    proc.stdin.flush()
    reply = proc.stdout.readline()
    if not reply:
        raise RuntimeError(f"Closed pipe from {proc.args[0]}")
    return reply.strip()


def rss(pid):
    if os.name == "nt":
        cmd = ["powershell", "-NoProfile", "-Command", f"(Get-Process -Id {pid}).WorkingSet64"]
        return round(int(subprocess.check_output(cmd)) / 1048576)
    return round(int(subprocess.check_output(["ps", "-o", "rss=", "-p", str(pid)])) / 1024)


def score_speakers(call, transcribe):
    # Freeze diarization across engines. Match each timed word against a
    # speaker segment, then align with the spoken script. An omission, a
    # wrong word or a wrong speaker costs one edit. Include insertions.
    reference = [(speaker, token) for speaker, text in call["turns"] for token in tokens(text)]
    segments = call["segments"]
    ids = sorted({t["spk"] for t in segments})
    heard = []
    for path, offset in call["pieces"]:
        result = transcribe(path, meeting=True)
        if not result.get("words"):
            raise ValueError(f"No times for {path}")
        for word in result["words"]:
            mid = (word["s"] + word["e"]) / 2 + offset
            label = min(segments, key=lambda t: max(0, t["s"] - mid, mid - t["e"]))["spk"]
            heard.extend((label, token) for token in tokens(word["w"]))
    plain = edits([t for _, t in reference], [t for _, t in heard])
    labelled = min(edits(reference, [(perm.index(s), t) for s, t in heard])
                   for perm in itertools.permutations(ids))
    return len(reference), plain, labelled


def run(folder, cases, engine, paste, name, clean):
    numbers = {lang: [0, 0] for lang in ("fr", "en")}
    correct = exact = 0

    def request(path, language=None, term=None, meeting=False):
        msg = dict(type="transcribe", wav=str(folder / path), id=1, terms=[term] if term else [],
                   language=language, words=True, clean=clean, meeting=meeting)
        reply = json.loads(exchange(engine, msg))
        if reply.get("id") != 1 or "text" not in reply:
            raise ValueError(reply)
        return reply

    # Compile and exercise the full path, including the receiving control,
    # before the first timed iteration.
    def deliver(paths):
        start = time.perf_counter()
        text = " ".join(request(path, "en")["text"] for path in paths).strip()
        if not text or exchange(paste, text) != "ok":
            raise ValueError("Paste failed")
        return (time.perf_counter() - start) * 1000

    short = ["timing5-3.wav"]
    long = ["timing10-4.wav", "timing10-3.wav", "timing10-4.wav"]
    deliver(short)
    memory = rss(engine.pid)
    timings = [(round(deliver(short)), round(deliver(long))) for _ in range(5)]
    for clip in cases["clips"]:
        lang, term = clip["language"], clip["term"]
        reply = request(clip["wav"], lang, term)
        expected = tokens(clip["text"])
        actual = tokens(reply["text"])
        numbers[lang][0] += edits(expected, actual)
        numbers[lang][1] += len(expected)
        if term:
            correct += term.casefold() in actual
        if clip["command"]:
            exact += expected == actual
    scores = [score_speakers(c, request) for c in cases["calls"]]
    result = dict(name=name, clean=clean, wer_counts=numbers, terms=correct, passes=exact,
                  speaker_counts=list(map(sum, zip(*scores))), rss_mib=memory, ms=timings,
                  median_ms=[statistics.median(column) for column in zip(*timings)])
    print("MEASURE " + json.dumps(result), flush=True)


def main(folder, models, paste_tool, ultra, candidate, backend):
    cases = json.loads((folder / "cases.json").read_text())
    paste_cmd = ([paste_tool] if os.name != "nt" else
                 ["powershell", "-NoProfile", "-Sta", "-File", paste_tool])
    failed = []
    for name in ("ultra", "nano", "2b"):
        if backend == "gguf":
            weights = (models / "parakeet-ultra/parakeet-ultra-Q8_0.gguf"
                       if name == "ultra" else models / (name + ".gguf"))
            cmd = [candidate, weights, name]
        elif name == "ultra":
            cmd = [ultra, "serve", "--asr", "ultra", "--models-dir", models]
        else:
            cmd = [candidate, models / name, name]
        print("Starting", name, flush=True)
        try:
            with worker(cmd) as engine, worker(paste_cmd) as paste:
                if json.loads(engine.stdout.readline())["type"] != "ready":
                    raise RuntimeError("Engine not ready")
                for clean in ([False] if name == "ultra" else [False, True]):
                    run(folder, cases, engine, paste, name, clean)
        except Exception as error:
            print("FAILED", name, repr(error), flush=True)
            failed.append(name)
    if failed:
        raise RuntimeError(f"Missing measurements for {failed}")


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]), *sys.argv[3:])
