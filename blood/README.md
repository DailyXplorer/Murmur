# Murmur in Blood

[Blood](https://github.com/anomalyco/blood) is a compiled language close to Rust. This folder holds the start of a rewrite of Murmur in it: the dictation core, with the proof that it answers what the app's Rust does and the measurements of both.

Nothing here ships. The app does not build it, link it or read it.

## Where it stands

**Blood cannot carry Murmur today, and the port paid for itself anyway.** It showed where the app's Rust did needless work. Those fixes are in `src-tauri/src`, with the same output to the byte, and they are what a user gets.

The port is about 3,000 of the app's 125,000 lines of Rust: all the text work of a dictation and the audio decisions around it.

| Port (`murmur/`)                                            | Rust (`src-tauri/src/`)                       |
| ----------------------------------------------------------- | --------------------------------------------- |
| `text`, `common_words`                                      | `audio_toolkit/text.rs`                       |
| `passes`, `words`, `fillers`, `breaks`, `symbols`, `quotes` | `audio_toolkit/text_passes/`                  |
| `punctuation`, `typography`, `verbatim`                     | `audio_toolkit/text_passes/`                  |
| `gain`, `pauses`, `tail`                                    | `audio_toolkit/{gain,pauses,release_tail}.rs` |
| `seams`, `holes`, `unknown`                                 | `engine/local/`                               |
| `unicode`, `unicode_data`                                   | what Rust gets from its crates                |

`murmur` declares `caps: []`: the compiler refuses it any file, network, clock or native code.

## What went back to the Rust

- **Custom words.** Each group of words of a dictation was compared with each custom word by edit distance and Soundex. A 64-bit set of the letters of both gives a number of edits they cannot be closer than, and nearly every pair stops there.
- **Text passes.** Each pass lowercased each word again, several times. A word now keeps its lowercase form.
- **Cutting audio at pauses.** The noise floor was read again at each cut, by sorting every level of the clip. It is read once, by selection instead of a sort. This matters for a long dictation, and on Windows, where the analysis of a meeting cuts the whole track.
- **`normalize_transcription_output`** ran a regular expression that could no longer match anything.

## Measurements

Medians on one core of a 2.3 GHz Xeon under Linux, with the release profile of the app. Read the ratios, not the times: a Mac was not measured.

| Work                                                | Rust before | Rust now       | Blood          |
| --------------------------------------------------- | ----------- | -------------- | -------------- |
| Text of 15 words, 30 custom words                   | 116 µs      | 41.5 µs (÷2.8) | 36.2 µs (÷3.2) |
| Text of 150 words, 30 custom words                  | 1.16 ms     | 0.42 ms (÷2.8) | 0.31 ms (÷3.8) |
| Text of 150 words, no custom word                   | 180 µs      | 76 µs (÷2.4)   | 50 µs (÷3.6)   |
| Text of 1,500 words, 200 custom words               | 157 ms      | 23.1 ms (÷6.8) | 11.7 ms (÷13)  |
| French spacing of 150 words                         | 3.6 µs      | 3.7 µs         | 5.0 µs (×1.4)  |
| Gain of a 10 s clip                                 | 214 µs      | 205 µs         | 214 µs         |
| Cutting 2 min of audio, with silent pieces left out | 1.88 ms     | 0.98 ms (÷1.9) | 1.15 ms (÷1.6) |
| Cutting 15 min of audio                             | 77 ms       | 15.1 ms (÷5.1) | 15.4 ms (÷5.0) |
| Cutting 1 h of audio                                | 740 ms      | 65 ms (÷11)    | 63 ms (÷12)    |

What they do not say:

- **An ordinary dictation does not feel faster.** The text comes about 600 ms after the key is released, and for 150 words its processing went from 1.2 ms to 0.4 ms. A long dictation with a full dictionary gains over 100 ms, and the analysis of a meeting on Windows, which takes minutes, about 0.7 s for each hour of a track.
- **Most of the gain is the algorithms, not the language.** The first port, line for line, was 1.6 to 1.7 times slower than the Rust on the text. The remaining lead of Blood on the text is partly its allocator: Rust with mimalloc takes 0.35 ms where Rust takes 0.42 and Blood 0.31. The rest is mostly the edit distance, which the port does on a fixed array whose bounds a contract lets the compiler drop. On audio the two are even, or Rust leads by up to 17 %.
- Peak memory is the same for the three. The processor's newer instructions (`x86-64-v3`, the default in Blood) change Rust by 4 % at most.

## How equality is proven

`oracle/` is a Rust program that compiles the app's own files by path, never a copy. `driver/` runs the port by the same protocol. `tools/compare.ts` gives both the same generated corpora and compares the answers byte for byte: 18 operations on 2.1 million texts, 1,160 audio clips and each of Unicode's 1,114,112 code points.

- **Rust before and now:** no difference.
- **Rust and Blood:** two kinds of difference, each checked and counted by the tool, and no other.
  - Blood has the tables of Unicode 18 and Rust 1.96 those of Unicode 17: 12,837 code points are classed differently.
  - Blood's own `log10` differs from the system's in the last bits. The levels of half of the clips show it, and 9 answers of the operations that read them change. The same port built with the system's function answers what Rust does on each of them.

The app's own Rust tests of these modules run in the oracle on Linux (109), and the port has 68 of its own. Ten mistakes put in the new Rust on purpose were caught by one or the other, but for one that changes no output (the lowercase form of a word after its first letter is capitalized).

## Why the rewrite stops here for now

Checked with Blood 0.0.28, in December 2026:

| Murmur needs                              | Blood today                                                                                                                                                                          |
| ----------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| macOS 10.15 and later, Intel included     | macOS 15 on Apple silicon. Intel Macs only as a cross-compilation target                                                                                                             |
| Windows x86-64                            | "Experimental" for all of 0.x                                                                                                                                                        |
| Tauri: the webview, tray icon and updater | None of the three. `pkg/ui` draws its own windows and has global shortcuts, so the React interface would be rewritten too                                                            |
| Full-text search of History and Meetings  | `pkg/bsqlite` refuses the app's own FTS5 tables (`remove_diacritics`, `prefix`), `highlight()`, `snippet()` and `'rebuild'`: a dictation cannot be added to an existing `history.db` |
| Reviewed TLS for the ChatGPT session      | Its own TLS is unaudited. AWS-LC, in C, can take its place                                                                                                                           |
| A compiler that refuses unsafe programs   | Its ownership checker "still accepts some unsafe programs", says its security page                                                                                                   |
| A stable language                         | "Early pre-alpha", no compatibility before 1.0                                                                                                                                       |

The first two alone would leave users without an update.

### To take it up again

In this order, each step with the same proof as this one:

1. Blood runs natively on the Macs and the Windows versions Murmur supports, and its ownership checker has no known hole.
2. This core, linked into the Rust app as a static library behind a switch, compared with the Rust on real dictations.
3. The engine's routing, the Codex clients and the settings, with AWS-LC for TLS.
4. History and Meetings, with SQLite itself through FFI rather than `pkg/bsqlite`.
5. The windows and the system integration, last: they are most of the app and gain nothing in speed.

## Run it

Blood 0.0.28 ([install](https://github.com/anomalyco/blood#readme)), Bun, and the Rust toolchain of the repository.

```bash
cd blood
blood check .
blood lint .
blood test .
(cd oracle && cargo test --locked)
```

```bash
sh tools/build.sh out
bun tools/compare.ts out/rust-before out/rust
bun tools/compare.ts --system-math out/blood-system-math out/rust-before out/blood
bun tools/bench.ts before=out/rust-before now=out/rust blood=out/blood
```

`compare.ts` takes a size (5 gives the counts above) and the operations to run. All of it was run on Linux only, where the app itself does not build.

A change to one of the Rust files above does not have to follow here. Run `compare.ts` with `out/rust-before` built from the commit before it (`before` in `tools/build.sh`) to prove it keeps the output.
