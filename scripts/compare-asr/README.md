# Compare local dictation engines

The probes in this directory stay outside the app. They run the shipping Parakeet Ultra helper, FluidAudio's Cohere pipeline or transcribe.cpp on a fixed set of synthetic clips. They never use a real dictation, calendar, account or microphone.

## How to read one MEASURE line

- `wer_counts` gives the number of word insertions, deletions and substitutions together, then the reference word count for each language. Divide the first value by the second for WER. Tokenization ignores case and punctuation. Each language has three custom terms, eight inputs from the text passes tests and two ordinary dictations.
- `terms` counts exact normalized tokens out of six. The Mac helper receives one vocabulary term per clip, as in the paired helper smoke test. The CPU baseline and Cohere receive no vocabulary.
- `passes` counts whole token sequences preserved out of 16. The inputs include commands, fillers and literal uses. This score measures what reaches the cleanup passes. Punctuation, capitalization and whether the app executed a command are outside that score.
- `speaker_counts` gives the number of reference words, plain word errors and speaker-labelled word errors. For two dialogues with opposite voice orders, hold the diarizer output fixed and assign each word to the closest segment at its midpoint. Choose the better of the two speaker ID permutations per call. Subtract the plain errors from the labelled errors to isolate extra edits due to speaker assignment. This tests the sensitivity to word timing before Murmur smooths sentences. It does not measure live meetings or diarization error rate.
- `rss_mib` is the recognizer process's resident size after a warm transcription, including mapped pages. It excludes the clipboard receiver and any separate OS model services. Clean mode follows verbatim in the same process, so compare memory across engines on the first row for each.
- `ms` lists five pairs of elapsed milliseconds for 5 and 30 seconds of English speech. `median_ms` gives their medians. Start with buffered WAVs at simulated release. Read, decode, concatenate and paste the result into a native text control. Stop when the control confirms the text. The 30-second fixture has three ten-second pieces cut at silence. The measurement includes local file and pipe overhead. It excludes live streaming, the recording tail, global shortcut dispatch, app history, text cleanup and focus changes. It cannot predict release-to-paste latency in an arbitrary app.

## Run the comparison

Use a disposable checkout of the same commit on each machine. Run the commands from the repository root in Bash. Prepare several GB of temporary storage, a recent Python 3, curl, the project's Rust toolchain and the normal build prerequisites. No model is downloaded by the app during measurement. The explicit setup commands below fetch the weights.

Run the scoring tests on any host with Python.

```sh
python3 -B -m unittest discover -s scripts/compare-asr -v
```

On an Apple silicon Mac, render and label the clips once with the Samantha, Daniel and Thomas voices. Keep the entire `cases` directory, including its speaker timeline, for both CPU hosts.

```sh
set -euo pipefail
scratch=$(mktemp -d)
scripts=scripts/compare-asr
helper=src-tauri/binaries/murmur-meetings-helper-aarch64-apple-darwin
(cd src-tauri && cargo run --locked --example fetch_models -- "$scratch/models")
test -f "$scratch/models/parakeet-ctc-110m-coreml/vocab.json"
python3 "$scripts/corpus.py" cases "$helper" "$scratch/models"
python3 "$scripts/models.py" "$scratch/models" coreml
swiftc "$scripts/paste.swift" -o "$scratch/paste"
package="$scratch/probe"
mkdir -p "$package/Sources/Helper"
cp src-tauri/swift/MurmurMeetingsHelper/Package.{swift,resolved} "$package/"
cp "$scripts/cohere.swift" "$package/Sources/Helper/main.swift"
swift build --package-path "$package" -c release --arch arm64
bin=$(swift build --package-path "$package" -c release --arch arm64 --show-bin-path)
python3 "$scripts/evaluate.py" cases "$scratch/models" "$scratch/paste" \
  "$helper" "$bin/murmur-meetings-helper" coreml
```

For the CPU run, copy the same `cases` directory into the root of a clean checkout on an Intel Mac or a disposable Windows GitHub runner. The Mac receiver uses a private pasteboard. Windows uses the system clipboard and refuses to run on other hosts. Use Git Bash on Windows.

```sh
set -euo pipefail
scripts=scripts/compare-asr
scratch=$(mktemp -d)
cp "$scripts/cpu.rs" src-tauri/examples/compare_asr.rs
if [[ "$(uname -s)" == Darwin ]]; then
  target=(--target x86_64-apple-darwin)
  paste="$scratch/paste"
  swiftc "$scripts/paste.swift" -o "$paste"
  engine=src-tauri/target/x86_64-apple-darwin/debug/examples/compare_asr
else
  export PYTHONUTF8=1
  target=()
  paste="$scripts/paste.ps1"
  engine=src-tauri/target/debug/compare_asr.exe
fi
(cd src-tauri && cargo run --locked "${target[@]}" --example fetch_models -- "$scratch/models")
(cd src-tauri && cargo build --locked "${target[@]}" --example compare_asr)
if [[ "$engine" == *.exe ]]; then
  cp src-tauri/target/debug/examples/compare_asr.exe "$engine"
fi
python3 "$scripts/models.py" "$scratch/models" gguf
python3 "$scripts/evaluate.py" cases "$scratch/models" "$paste" - "$engine" gguf
```

A missing word timeline, an incomplete model download or a failed paste fails the run. Keep failed runs visible when reporting results. Remove the scratch directory and the disposable checkout after collecting the numbers.
