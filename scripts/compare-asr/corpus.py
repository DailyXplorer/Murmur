"""Render once on a Mac. Every model sees the same samples and speaker segments."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import wave

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "src-tauri/swift/MurmurMeetingsHelper/smoke"))
from compare_helpers import LINES, RATE, TERMS, dialogue, synthesize

# Exact inputs from text_passes/tests.rs, including literal uses and commands.
# Measure the ability to preserve the spoken words before any cleanup.
PASSES = [
    ("en", "Um, so I think we should go."),
    ("en", "I think, um, we should go."),
    ("en", "first point new line second point"),
    ("en", "We launched a new line of products."),
    ("en", "hello comma how are you question mark"),
    ("en", "red comma green comma blue"),
    ("en", "my underscore variable"),
    ("en", "He said open quote hello world close quote and left"),
    ("fr", "Euh, je pense qu'on peut y aller."),
    ("fr", "Je pense, euh, qu'on peut y aller."),
    ("fr", "premier point nouvelle ligne deuxième point"),
    ("fr", "Une nouvelle ligne de métro ouvre."),
    ("fr", "bonjour virgule ça va point d'interrogation"),
    ("fr", "Le prix est de trois virgule cinq euros."),
    ("fr", "écris à jean arobase exemple maintenant"),
    ("fr", "Il a dit ouvre les guillemets bonjour ferme les guillemets."),
]
ORDINARY = [
    ("en", "The quick brown fox jumps over the lazy dog near the river bank."),
    ("en", "Could you send me the notes after the call tomorrow morning?"),
    ("fr", "Bonjour, je voudrais réserver une table pour quatre personnes jeudi soir."),
    ("fr", "Peux-tu envoyer le compte rendu après la réunion de demain matin ?"),
]


def read(path):
    with wave.open(str(path)) as audio:
        if (audio.getframerate(), audio.getnchannels(), audio.getsampwidth()) != (RATE, 1, 2):
            raise ValueError("Expected 16 kHz mono PCM16")
        return audio.readframes(audio.getnframes())


def write(path, samples):
    with wave.open(str(path), "wb") as out:
        out.setparams((1, 2, RATE, 0, "NONE", "NONE"))
        out.writeframes(samples)


def generate(out, temp):
    out.mkdir(exist_ok=True, parents=True)
    tests = (ROOT / "src-tauri/src/audio_toolkit/text_passes/tests.rs").read_text()
    clips = []
    for index, (lang, term, reference) in enumerate(TERMS + [
            (lang, None, text) for lang, text in PASSES + ORDINARY]):
        command = (lang, reference) in PASSES
        if command and reference not in tests:
            raise ValueError(f"Unknown text-passes case {index}")
        voice = "Samantha" if lang == "en" else "Thomas"
        name = f"clip-{index}.wav"
        write(out / name, read(synthesize(temp, name[:-4], voice, reference)))
        clips.append(dict(wav=name, language=lang, term=term, text=reference, command=command))
    # Three pieces with real pauses. Include file reads, decoding, joining
    # and a verified paste in the timed interval. No streaming head start.
    for seconds, index in [(5, -3), (10, -4), (10, -3)]:
        data = read(out / clips[index]["wav"])
        if seconds == 10:
            data += bytes(RATE // 2) + data
        if len(data) > seconds * RATE * 2:
            raise ValueError("Voice exceeds the timing fixture")
        write(out / f"timing{seconds}-{abs(index)}.wav", data.ljust(seconds * RATE * 2, b"\0"))
    calls = []
    for i, voices in enumerate([("Samantha", "Daniel"), ("Daniel", "Samantha")]):
        wav, spans = dialogue(temp, voices, i)
        pcm = read(wav)
        # Never cut a word in half and stay inside the app's window.
        parts = []
        start = 0
        for _, _, end in spans:
            if end - start >= 9:
                stop = round((end + 0.3) * RATE)
                parts.append((start, stop))
                start = stop / RATE
        if start < spans[-1][2]:
            parts.append((start, len(pcm) // 2))
        pieces = []
        for j, (start, stop) in enumerate(parts):
            if stop / RATE - start > 14.5:
                raise ValueError("Piece too long")
            name = f"call-{i}-{j}.wav"
            write(out / name, pcm[round(start * RATE) * 2:stop * 2])
            pieces.append([name, start])
        write(out / wav.name, pcm)
        calls.append(dict(wav=wav.name, pieces=pieces,
                          turns=[[s, line] for (s, _, _), line in zip(spans, LINES)]))
    (out / "cases.json").write_text(json.dumps(dict(clips=clips, calls=calls)))


def diarize(out, helper, weights):
    cases = json.loads((out / "cases.json").read_text())
    for call in cases["calls"]:
        cmd = [helper, "diarize", "--models-dir", weights, "--asr", "ultra",
               "--system", out / call["wav"]]
        with subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              text=True) as proc:
            for line in proc.stdout:
                event = json.loads(line)
                if event["type"] == "diarization":
                    call["segments"] = event["segments"]
                if event["type"] == "done":
                    break
            if proc.wait(timeout=60) or len({t["spk"] for t in call["segments"]}) != 2:
                raise ValueError("Expected two speaker tracks")
    (out / "cases.json").write_text(json.dumps(cases))


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work:
        generate(Path(sys.argv[1]), Path(work))
    diarize(Path(sys.argv[1]), *sys.argv[2:])
