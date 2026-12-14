"""Run both helper binaries on identical generated speech. No personal recordings.

python3 compare_helpers.py MODELS OLD_HELPER NEW_HELPER
"""
import itertools
import json
import pathlib
import re
import subprocess
import sys
import tempfile
import wave

from make_dialogue import LINES, RATE

TERMS = [
    ("en", "Kubernetes", "The Kubernetes deployment is ready for review."),
    ("en", "PostgreSQL", "We keep the data in PostgreSQL for now."),
    ("en", "TypeScript", "Please update the TypeScript compiler today."),
    ("fr", "Murmur", "Nous utilisons Murmur pour rédiger les comptes rendus."),
    ("fr", "Grafana", "Ouvre le tableau de bord Grafana pour la réunion."),
    ("fr", "GitHub", "La nouvelle version est disponible sur GitHub."),
]


def synthesize(directory, index, voice, text):
    aiff = directory / f"{index}.aiff"
    wav = aiff.with_suffix(".wav")
    subprocess.run(["say", "-v", voice, "-o", aiff, text], check=True)
    subprocess.run(["afconvert", "-f", "WAVE", "-d", f"LEI16@{RATE}", "-c", "1",
                    aiff, wav], check=True)
    return wav


def dialogue(directory, voices, index):
    path = directory / f"call-{index}.wav"
    spans = []
    with wave.open(str(path), "wb") as out:
        out.setparams((1, 2, RATE, 0, "NONE", "NONE"))
        for i, line in enumerate(LINES):
            clip = synthesize(directory, f"{index}-{i}", voices[i % 2], line)
            start = out.getnframes() / RATE
            with wave.open(str(clip)) as reader:
                out.writeframes(reader.readframes(reader.getnframes()))
            spans.append((i % 2, start, out.getnframes() / RATE))
            out.writeframes(bytes(int(RATE * 0.6) * 2))
    return path, spans


def attribution(segments, spans):
    # The helper chooses its own speaker keys. Count missed speech as an
    # error and find the best one-to-one mapping for the two reference voices.
    ids = {turn["spk"] for turn in segments}
    assert ids and len(ids) <= 64
    pairs = itertools.permutations([*ids, None], 2)
    overlap = max(sum(max(0, min(end, t["e"]) - max(start, t["s"]))
                      for speaker, start, end in spans for t in segments
                      if t["spk"] == pair[speaker]) for pair in pairs)
    return overlap, sum(end - start for _, start, end in spans)


def tokens(text):
    return re.findall(r"\w+", text.casefold())


def edits(reference, hypothesis):
    costs = list(range(len(hypothesis) + 1))
    for word in reference:
        row = [costs[0] + 1]
        for j, candidate in enumerate(hypothesis):
            row.append(min(row[-1] + 1, costs[j + 1] + 1, costs[j] + (word != candidate)))
        costs = row
    return costs[-1]


def evaluate(helper, models, requests, calls):
    def command(mode, extra=None):
        return [helper, mode, "--models-dir", models, "--asr", "ultra", *(extra or [])]

    correct = errors = words = 0
    with subprocess.Popen(command("serve"), stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          text=True) as proc:
        assert json.loads(proc.stdout.readline())["type"] == "ready"
        for request, (_, term, expected) in zip(requests, TERMS):
            proc.stdin.write(json.dumps(request) + "\n")
            proc.stdin.flush()
            reply = json.loads(proc.stdout.readline())
            assert reply["type"] == "text" and reply["id"] == request["id"] and reply["text"]
            actual = tokens(reply["text"])
            correct += term.casefold() in actual
            errors += edits(tokens(expected), actual)
            words += len(tokens(expected))
        proc.stdin.close()
        assert proc.wait(timeout=60) == 0
    matched = duration = 0
    for path, spans in calls:
        with subprocess.Popen(command("diarize", ["--system", path]), stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE, text=True) as proc:
            turns = None
            for line in proc.stdout:
                message = json.loads(line)
                assert message["type"] != "error", message
                if message["type"] == "diarization":
                    turns = message["segments"]
                if message["type"] == "done":
                    break
            assert turns and message["type"] == "done" and proc.wait(timeout=60) == 0
            found, total = attribution(turns, spans)
            matched += found
            duration += total
    return {"errors": errors, "words": words, "terms": correct, "clips": len(TERMS), "matched_s": round(matched, 3),
            "reference_s": round(duration, 3), "matched_pct": round(100 * matched / duration, 3)}


def main(models, old, new):
    with tempfile.TemporaryDirectory() as work:
        directory = pathlib.Path(work)
        installed = subprocess.check_output(["say", "-v", "?"], text=True)
        voices = [v for v in ("Samantha", "Daniel", "Fred", "Ralph", "Albert", "Moira")
                  if re.search(rf"^{v}\s+en_", installed, re.M)]
        french = next(v for v in ("Thomas", "Amelie", "Audrey", "Aurelie")
                      if re.search(rf"^{v}\s+fr_FR", installed, re.M))
        assert len(voices) >= 2
        print("Voices:", french, *voices[:2], flush=True)
        requests = []
        for i, (lang, term, text) in enumerate(TERMS):
            voice = french if lang == "fr" else voices[0]
            clip = synthesize(directory, i, voice, text)
            requests.append({"type": "transcribe", "id": i, "wav": str(clip),
                             "terms": [term], "language": lang})
        calls = [dialogue(directory, pair, i) for i, pair in
                 enumerate((voices[:2], voices[:2][::-1]))]
        for trial in range(5):
            for name, helper in [("before", old), ("after", new)]:
                result = evaluate(helper, models, requests, calls)
                print(json.dumps({"trial": trial, "version": name, **result}), flush=True)


if __name__ == "__main__":
    main(*sys.argv[1:])
