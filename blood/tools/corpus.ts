import { Random } from "./random";
import { oddClip, seconds, speech, Writer } from "./sounds";
import {
  CORNER_WORDS,
  CUSTOM_WORDS,
  dictation,
  fenced,
  FIELD,
  FULL_DICTIONARY,
  fuzzText,
  ITEM,
  misheard,
  type Voice,
} from "./texts";

const encoder = new TextEncoder();
const PASS_LANGUAGES = ["en", "fr", "fr-CA", "fr-CH"];
const SETTINGS = [
  "auto",
  "en",
  "en-US",
  "EN",
  "fr",
  "fr-FR",
  "fr-BE",
  "fr_ca",
  "fr-Latn-CA",
  "fr-CH",
  "fr-419-CH",
  "fr-FR-u-ca-gregory",
  "zh-Hans",
  "",
];
/** `MAX_PIECE` of the app: on Apple silicon, then elsewhere. */
const MAX_PIECES = [(16_000 * 29) / 2, 16_000 * 20];

/** A corpus file: each record after its length in bytes. */
export function corpus(records: Iterable<string | Uint8Array>): Uint8Array {
  const out = new Writer();
  for (const record of records) {
    const bytes = typeof record === "string" ? encoder.encode(record) : record;
    out.u32(bytes.length).raw(bytes);
  }
  return out.done();
}

export function recordsOf(file: Uint8Array): Uint8Array[] {
  const view = new DataView(file.buffer, file.byteOffset, file.byteLength);
  const records: Uint8Array[] = [];
  for (let at = 0; at < file.length;) {
    const end = at + 4 + view.getUint32(at, true);
    records.push(file.subarray(at + 4, end));
    at = end;
  }
  return records;
}

type Records = Generator<string | Uint8Array>;

/** What the comparison gives each operation: `size` sets how much of it. */
export function comparisonCorpora(
  literals: string[],
  size: number,
): Record<string, () => Records> {
  const words = [
    ...new Set(literals.flatMap((text) => text.split(/\s+/)).filter(Boolean)),
  ];
  const phrases = literals.filter((text) => text.length < 40);
  const vocabulary = [...words, ...phrases];
  const custom = [
    ...new Set([...CUSTOM_WORDS, ...words.filter((word) => word.length > 2)]),
  ];
  const texts = function* (seed: number, count: number) {
    const random = new Random(seed);
    yield* literals;
    for (let made = 0; made < count; made++)
      yield fuzzText(random, vocabulary, literals);
  };
  const each = function* (
    seed: number,
    count: number,
    prefixes: string[],
  ): Records {
    const random = new Random(seed);
    for (const text of literals) {
      for (const prefix of prefixes) yield prefix + FIELD + text;
    }
    for (const text of texts(seed + 1, count)) {
      const wrapped = random.chance(0.03) ? fenced(random, text) : text;
      yield random.pick(prefixes) + FIELD + wrapped;
    }
  };
  const chooseWords = (random: Random) =>
    Array.from({ length: random.int(0, 12) }, () =>
      random.chance(0.5) ? random.pick(CUSTOM_WORDS) : random.pick(custom),
    );
  const withCustomWords = function* (
    seed: number,
    count: number,
  ): Generator<string> {
    const random = new Random(seed);
    for (let made = 0; made < count; made++) {
      const chosen = chooseWords(random);
      let text = "";
      for (let left = random.int(1, 9); left > 0; left--) {
        text +=
          chosen.length > 0 && random.chance(0.5)
            ? misheard(random, random.pick(chosen))
            : fuzzText(random, vocabulary, literals);
        if (random.chance(0.02)) {
          const [word, spoken] = random.pick(CORNER_WORDS);
          chosen.push(word);
          text += " " + random.pick(spoken);
        }
        text += random.pick([" ", " ", " ", ", ", ". ", "\u00a0", "-", ""]);
      }
      yield chosen.join(ITEM) + FIELD + text;
    }
  };
  const clips = function* (seed: number): Generator<Float32Array> {
    const random = new Random(seed);
    for (const samples of [0, 1, 159, 319, 320, 321, 640, 3999, 4000, 4001]) {
      yield speech(random, samples, -20, -60);
      yield oddClip(random, samples);
    }
    for (let made = 0; made < size * 60; made++) {
      yield oddClip(random, random.int(0, seconds(4)));
      yield speech(
        random,
        random.int(0, 5_000),
        random.int(-60, -5),
        random.int(-90, -30),
      );
    }
    for (let made = 0; made < size * 100; made++) {
      yield speech(
        random,
        random.int(0, seconds(8)),
        random.int(-65, -3),
        random.int(-95, -35),
      );
    }
    for (let made = 0; made < size * 8; made++) {
      yield speech(
        random,
        random.int(seconds(20), seconds(60)),
        random.int(-45, -10),
        random.int(-80, -45),
      );
    }
  };
  const samplesOnly = (seed: number) =>
    function* (): Records {
      for (const clip of clips(seed)) yield new Writer().f32s(clip).done();
    };
  const sized = (
    seed: number,
    choose: (random: Random, clip: Float32Array) => number,
  ) =>
    function* (): Records {
      const random = new Random(seed);
      for (const clip of clips(seed)) {
        yield new Writer().u32(choose(random, clip)).f32s(clip).done();
      }
    };
  const maxLength = (random: Random, clip: Float32Array) => {
    const roll = random.next();
    if (roll < 0.45) return random.pick(MAX_PIECES);
    if (roll < 0.5) return Math.max(1, clip.length);
    return random.int(1, seconds(6));
  };
  const many = size * 30_000;

  return {
    chars: function* () {
      // Every code point, one a record; a surrogate gives nothing.
      for (let code = 0; code < 0x110000; code++) {
        yield new Writer()
          .u32(code)
          .u32(code + 1)
          .done();
      }
    },
    normalize: () => texts(1, many),
    unknown: function* () {
      const random = new Random(2);
      for (const text of texts(3, many)) {
        yield text;
        yield text.replace(/ /g, () =>
          random.pick([" ", " ", " <unk>", "<unk> ", "<unk>"]),
        );
      }
    },
    custom_words: () => withCustomWords(4, many),
    detect: () => each(5, many, SETTINGS),
    before_cleanup: () => each(6, many * 2, PASS_LANGUAGES),
    raw_only: () => each(7, many * 2, PASS_LANGUAGES),
    after_cleanup: () => each(8, many * 2, PASS_LANGUAGES),
    seams: function* () {
      const random = new Random(9);
      for (let made = 0; made < many; made++) {
        yield Array.from({ length: random.int(0, 6) }, () =>
          random.chance(0.6)
            ? fuzzText(random, vocabulary, literals)
            : dictation(
                random,
                random.pick<Voice>(["en", "fr"]),
                random.int(1, 12),
              ) + random.pick(["", ".", ",", "...", "?"]),
        ).join(ITEM);
      }
    },
    pipeline: function* () {
      const random = new Random(10);
      for (const record of withCustomWords(11, many)) {
        yield random.pick(SETTINGS) + FIELD + record;
      }
    },
    levels: samplesOnly(12),
    is_silent: samplesOnly(12),
    speech_frames: samplesOnly(12),
    gain: sized(13, (random) => random.int(0, 2)),
    split: sized(14, maxLength),
    speech_pieces: sized(15, maxLength),
    release_tail: function* () {
      const random = new Random(16);
      for (const clip of clips(17)) {
        const before = random.int(0, clip.length + 1);
        yield new Writer()
          .u32(random.pick([0, 0, 0, 150, 1_000]))
          .u32(random.pick([0, 0, 160, 410]))
          .u32(before)
          .f32s(clip)
          .done();
      }
    },
    holes: function* () {
      const random = new Random(18);
      for (let made = 0; made < many; made++) {
        const pieceLength = random.int(0, seconds(20));
        const text = dictation(
          random,
          random.pick<Voice>(["en", "fr"]),
          random.int(0, 20),
        );
        const heard = text.split(/\s+/).filter(Boolean).length;
        const bytes = encoder.encode(text);
        const out = new Writer().u32(bytes.length).raw(bytes);
        const words = random.chance(0.95) ? heard : random.int(0, 20);
        out.u32(words);
        let time = 0;
        for (let word = 0; word < words; word++) {
          time += random.chance(0.2) ? random.next() * 6 : random.next() * 0.2;
          const start = random.chance(0.3) ? Math.round(time) : time;
          time = start + random.next() * 0.5 - (random.chance(0.05) ? 1 : 0);
          out.f64(start).f64(time);
        }
        out.u32(pieceLength);
        const speaking = random.next();
        out.raw(
          Uint8Array.from({ length: Math.floor(pieceLength / 320) }, () =>
            random.chance(speaking) ? 1 : 0,
          ),
        );
        yield out.done();
      }
    },
  };
}

/** What a bench runs: `about` names the load, `corpus` holds it. */
export interface Load {
  op: string;
  about: string;
  records: () => Records;
}

/** The dictations and recordings the app meets in real use. */
export function benchLoads(): Load[] {
  const dictations = (words: number, count: number) => {
    const random = new Random(words);
    return Array.from({ length: count }, (_, at) => {
      const voice: Voice = at % 2 ? "en" : "fr";
      return { voice, text: dictation(random, voice, words) };
    });
  };
  const terms = CUSTOM_WORDS.join(ITEM);
  const clip = (length: number, count: number) => {
    const random = new Random(length);
    return Array.from({ length: count }, () =>
      speech(random, seconds(length), -32, -62),
    );
  };
  const texts = (
    words: number,
    count: number,
    prefix: (voice: Voice) => string,
  ) =>
    function* (): Records {
      for (const { voice, text } of dictations(words, count))
        yield prefix(voice) + text;
    };
  const passed = (voice: Voice) => voice + FIELD;
  const audio = (length: number, count: number, first?: number) =>
    function* (): Records {
      for (const samples of clip(length, count)) {
        const out = new Writer();
        if (first !== undefined) out.u32(first);
        yield out.f32s(samples).done();
      }
    };
  return [
    {
      op: "pipeline",
      about: "15 words, 30 custom words",
      records: texts(15, 100, () => "auto" + FIELD + terms + FIELD),
    },
    {
      op: "pipeline",
      about: "150 words, 30 custom words",
      records: texts(150, 20, () => "auto" + FIELD + terms + FIELD),
    },
    {
      op: "pipeline",
      about: "1,500 words, 200 custom words",
      records: texts(
        1500,
        2,
        () => "auto" + FIELD + FULL_DICTIONARY.join(ITEM) + FIELD,
      ),
    },
    {
      op: "pipeline",
      about: "150 words, none",
      records: texts(150, 40, () => "auto" + FIELD + FIELD),
    },
    {
      op: "custom_words",
      about: "150 words, 30 custom words",
      records: texts(150, 20, () => terms + FIELD),
    },
    { op: "normalize", about: "150 words", records: texts(150, 100, () => "") },
    {
      op: "detect",
      about: "150 words",
      records: texts(150, 100, () => "auto" + FIELD),
    },
    {
      op: "before_cleanup",
      about: "150 words",
      records: texts(150, 100, passed),
    },
    { op: "raw_only", about: "150 words", records: texts(150, 100, passed) },
    {
      op: "after_cleanup",
      about: "150 words",
      records: texts(150, 100, passed),
    },
    { op: "levels", about: "10 s of audio", records: audio(10, 10) },
    { op: "gain", about: "10 s of audio", records: audio(10, 10, 0) },
    { op: "gain", about: "2 min of audio", records: audio(120, 2, 0) },
    { op: "gain", about: "15 min of audio", records: audio(900, 1, 0) },
    {
      op: "speech_pieces",
      about: "15 min of audio",
      records: audio(900, 1, MAX_PIECES[0]),
    },
    {
      op: "split",
      about: "2 min of audio",
      records: audio(120, 2, MAX_PIECES[0]),
    },
    {
      op: "speech_pieces",
      about: "2 min of audio",
      records: audio(120, 2, MAX_PIECES[0]),
    },
    { op: "speech_frames", about: "2 min of audio", records: audio(120, 2) },
  ];
}
