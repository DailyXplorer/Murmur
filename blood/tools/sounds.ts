import type { Random } from "./random";

const RATE = 16_000;

/** Bytes of little-endian numbers, written one after the other. */
export class Writer {
  private bytes = new Uint8Array(64);
  private view = new DataView(this.bytes.buffer);
  length = 0;

  private room(count: number): number {
    const at = this.length;
    this.length += count;
    if (this.length > this.bytes.length) {
      const grown = new Uint8Array(this.length * 2);
      grown.set(this.bytes);
      this.bytes = grown;
      this.view = new DataView(grown.buffer);
    }
    return at;
  }

  u32(value: number): this {
    const at = this.room(4);
    this.view.setUint32(at, value, true);
    return this;
  }

  f64(value: number): this {
    const at = this.room(8);
    this.view.setFloat64(at, value, true);
    return this;
  }

  f32s(values: Float32Array): this {
    return this.raw(
      new Uint8Array(values.buffer, values.byteOffset, values.byteLength),
    );
  }

  raw(bytes: Uint8Array): this {
    const at = this.room(bytes.length);
    this.bytes.set(bytes, at);
    return this;
  }

  done(): Uint8Array {
    return this.bytes.subarray(0, this.length);
  }
}

const amplitude = (dbfs: number) => 10 ** (dbfs / 20);

/** Room noise, then phrases of voiced syllables with pauses between them. */
export function speech(
  random: Random,
  samples: number,
  speechDb: number,
  roomDb: number,
): Float32Array {
  const clip = new Float32Array(samples);
  const room = amplitude(roomDb) * Math.sqrt(3);
  for (let at = 0; at < samples; at++)
    clip[at] = (random.next() * 2 - 1) * room;
  let at = random.int(0, RATE / 2);
  while (at < samples) {
    for (
      let syllables = random.int(3, 24);
      syllables > 0 && at < samples;
      syllables--
    ) {
      const length = random.int(RATE * 0.08, RATE * 0.26);
      const pitch = random.int(90, 240);
      const peak = amplitude(speechDb + random.int(-6, 7)) * Math.SQRT2;
      for (let step = 0; step < length && at + step < samples; step++) {
        const envelope = Math.sin((Math.PI * step) / length);
        const time = (at + step) / RATE;
        clip[at + step] +=
          peak *
          envelope *
          (0.7 * Math.sin(2 * Math.PI * pitch * time) +
            0.3 * Math.sin(2 * Math.PI * pitch * 7.3 * time));
      }
      at += length + random.int(0, RATE * 0.05);
    }
    at += random.int(RATE * 0.05, RATE * 1.6);
  }
  for (let index = 0; index < samples; index++) {
    clip[index] = Math.max(-1, Math.min(1, clip[index]));
  }
  return clip;
}

/** Clips a microphone gives now and then, and that break naive code. */
export function oddClip(random: Random, samples: number): Float32Array {
  const clip = new Float32Array(samples);
  const roll = random.next();
  if (roll < 0.2) return clip;
  if (roll < 0.35) return clip.fill(random.next() * 2 - 1);
  if (roll < 0.5) return clip.map(() => (random.chance(0.5) ? 1 : -1));
  if (roll < 0.6) return clip.map(() => (random.next() - 0.5) * 1e-38);
  if (roll < 0.75) {
    // A click in digital silence.
    if (samples > 0) clip[random.int(0, samples)] = random.next();
    return clip;
  }
  // Steps of level, each a whole number of dBFS: many equal frames, and
  // levels that sit on the thresholds.
  // Half of these clips are quiet enough to be raised, with a background that
  // puts the threshold for speech on one of their levels.
  const room = -random.int(60, 80);
  const quiet = [room, room, room + 9, room + 9, room + random.int(20, 30)];
  const levels = random.chance(0.5)
    ? quiet
    : Array.from({ length: 9 }, () => -random.int(0, 90));
  let level = 0;
  return clip.map((_, at) => {
    if (at % 320 === 0 && random.chance(0.2))
      level = amplitude(random.pick(levels));
    return at % 2 ? level : -level;
  });
}

export const seconds = (count: number) => Math.round(count * RATE);
