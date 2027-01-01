//! The operations, each as three steps: read a record, run the shipped code
//! on it, write what it returned. Only the middle one is timed.

use crate::audio_toolkit::gain::{frame_levels, normalize_quiet_speech, GainProfile, FRAME};
use crate::audio_toolkit::pauses::{is_silent, speech_frames, speech_pieces, split_at_pauses};
use crate::audio_toolkit::release_tail::{
    ended_quiet, threshold_for, ReleaseTail, Step, TailConfig,
};
use crate::audio_toolkit::text::{apply_custom_words_counted, normalize_transcription_output};
use crate::audio_toolkit::text_passes::{
    after_cleanup, before_cleanup, detect, raw_only, FrenchVariant, PassLanguage,
};
use crate::engine::local::session::Heard;
use crate::engine::local::{holes, seams, unknown};
use crate::wire::{push_record, records, Reader, FIELD, ITEM};
use std::hint::black_box;
use std::ops::Range;
use std::time::Instant;

/// `default_word_correction_threshold` in `settings.rs`.
const THRESHOLD: f64 = 0.18;

trait Op {
    type Input;
    type Output;
    fn read(record: &[u8]) -> Self::Input;
    fn apply(input: &Self::Input) -> Self::Output;
    fn write(output: &Self::Output, out: &mut Vec<u8>);
}

fn run_op<O: Op>(corpus: &[u8], out: &str) -> Result<(), String> {
    let mut bytes = Vec::new();
    let mut record_out = Vec::new();
    for record in records(corpus)? {
        record_out.clear();
        O::write(&O::apply(&O::read(record)), &mut record_out);
        push_record(&mut bytes, &record_out);
    }
    std::fs::write(out, bytes).map_err(|error| error.to_string())
}

fn bench_op<O: Op>(corpus: &[u8], rounds: usize) -> Result<(), String> {
    let inputs: Vec<O::Input> = records(corpus)?.into_iter().map(O::read).collect();
    let mut times = Vec::with_capacity(rounds);
    for _ in 0..rounds {
        let start = Instant::now();
        for input in &inputs {
            black_box(O::apply(black_box(input)));
        }
        times.push(start.elapsed().as_nanos());
    }
    #[cfg(feature = "count-allocs")]
    {
        let before = crate::counting::counts();
        for input in &inputs {
            black_box(O::apply(black_box(input)));
        }
        let after = crate::counting::counts();
        println!("allocs {} {}", after.0 - before.0, after.1 - before.1);
    }
    for time in times {
        println!("{time}");
    }
    Ok(())
}

macro_rules! dispatch {
    ($op:expr, $call:ident ( $($arg:expr),* )) => {
        match $op {
            "normalize" => $call::<Normalize>($($arg),*),
            "custom_words" => $call::<CustomWords>($($arg),*),
            "detect" => $call::<Detect>($($arg),*),
            "before_cleanup" => $call::<BeforeCleanup>($($arg),*),
            "raw_only" => $call::<RawOnly>($($arg),*),
            "after_cleanup" => $call::<AfterCleanup>($($arg),*),
            "seams" => $call::<Seams>($($arg),*),
            "unknown" => $call::<Unknown>($($arg),*),
            "pipeline" => $call::<Pipeline>($($arg),*),
            "levels" => $call::<Levels>($($arg),*),
            "gain" => $call::<Gain>($($arg),*),
            "split" => $call::<Split>($($arg),*),
            "speech_pieces" => $call::<SpeechPieces>($($arg),*),
            "speech_frames" => $call::<SpeechFrames>($($arg),*),
            "is_silent" => $call::<IsSilent>($($arg),*),
            "release_tail" => $call::<Tail>($($arg),*),
            "holes" => $call::<Holes>($($arg),*),
            "chars" => $call::<Chars>($($arg),*),
            other => Err(format!("unknown operation {other}")),
        }
    };
}

pub fn run(op: &str, corpus: &str, out: &str) -> Result<(), String> {
    let corpus = std::fs::read(corpus).map_err(|error| error.to_string())?;
    dispatch!(op, run_op(&corpus, out))
}

pub fn bench(op: &str, corpus: &str, rounds: &str) -> Result<(), String> {
    let corpus = std::fs::read(corpus).map_err(|error| error.to_string())?;
    let rounds = rounds.parse().map_err(|_| "rounds is a number")?;
    dispatch!(op, bench_op(&corpus, rounds))
}

fn text(record: &[u8]) -> String {
    String::from_utf8(record.to_vec()).expect("UTF-8 record")
}

fn fields<const N: usize>(record: &[u8]) -> [String; N] {
    let text = text(record);
    let fields: Vec<String> = text.split(FIELD).map(str::to_string).collect();
    fields.try_into().expect("a field is missing")
}

fn items(field: &str) -> Vec<String> {
    if field.is_empty() {
        return Vec::new();
    }
    field.split(ITEM).map(str::to_string).collect()
}

fn language(code: &str) -> PassLanguage {
    match code {
        "en" => PassLanguage::En,
        "fr" => PassLanguage::FR,
        "fr-CA" => PassLanguage::Fr(FrenchVariant::Canada),
        "fr-CH" => PassLanguage::Fr(FrenchVariant::Switzerland),
        other => panic!("unknown pass language {other}"),
    }
}

fn code(language: Option<PassLanguage>) -> &'static str {
    match language {
        None => "none",
        Some(PassLanguage::En) => "en",
        Some(PassLanguage::Fr(FrenchVariant::Standard)) => "fr",
        Some(PassLanguage::Fr(FrenchVariant::Canada)) => "fr-CA",
        Some(PassLanguage::Fr(FrenchVariant::Switzerland)) => "fr-CH",
    }
}

fn write_ranges(ranges: &[Range<usize>], out: &mut Vec<u8>) {
    for range in ranges {
        out.extend((range.start as u32).to_le_bytes());
        out.extend((range.end as u32).to_le_bytes());
    }
}

fn write_f32s(values: &[f32], out: &mut Vec<u8>) {
    for value in values {
        out.extend(value.to_le_bytes());
    }
}

/// Text to text.
struct Normalize;
impl Op for Normalize {
    type Input = String;
    type Output = String;
    fn read(record: &[u8]) -> String {
        text(record)
    }
    fn apply(input: &String) -> String {
        normalize_transcription_output(input)
    }
    fn write(output: &String, out: &mut Vec<u8>) {
        out.extend(output.as_bytes());
    }
}

/// Custom words, text. Gives the text and the number of replacements.
struct CustomWords;
impl Op for CustomWords {
    type Input = (Vec<String>, String);
    type Output = (String, u32);
    fn read(record: &[u8]) -> Self::Input {
        let [words, text] = fields(record);
        (items(&words), text)
    }
    fn apply((words, text): &Self::Input) -> Self::Output {
        apply_custom_words_counted(text, words, THRESHOLD)
    }
    fn write((text, count): &Self::Output, out: &mut Vec<u8>) {
        out.extend(format!("{text}{FIELD}{count}").as_bytes());
    }
}

/// Language setting, text. Gives the pass language's code.
struct Detect;
impl Op for Detect {
    type Input = [String; 2];
    type Output = Option<PassLanguage>;
    fn read(record: &[u8]) -> Self::Input {
        fields(record)
    }
    fn apply([setting, text]: &Self::Input) -> Self::Output {
        detect(setting, text)
    }
    fn write(output: &Self::Output, out: &mut Vec<u8>) {
        out.extend(code(*output).as_bytes());
    }
}

macro_rules! pass {
    ($name:ident, $function:ident) => {
        /// Pass language, text.
        struct $name;
        impl Op for $name {
            type Input = (PassLanguage, String);
            type Output = String;
            fn read(record: &[u8]) -> Self::Input {
                let [code, text] = fields(record);
                (language(&code), text)
            }
            fn apply((language, text): &Self::Input) -> String {
                $function(text, *language)
            }
            fn write(output: &String, out: &mut Vec<u8>) {
                out.extend(output.as_bytes());
            }
        }
    };
}

pass!(BeforeCleanup, before_cleanup);
pass!(RawOnly, raw_only);
pass!(AfterCleanup, after_cleanup);

/// The pieces' texts.
struct Seams;
impl Op for Seams {
    type Input = Vec<String>;
    type Output = String;
    fn read(record: &[u8]) -> Self::Input {
        items(&text(record))
    }
    fn apply(input: &Self::Input) -> String {
        seams::join(input.clone())
    }
    fn write(output: &String, out: &mut Vec<u8>) {
        out.extend(output.as_bytes());
    }
}

/// Text to text.
struct Unknown;
impl Op for Unknown {
    type Input = String;
    type Output = String;
    fn read(record: &[u8]) -> String {
        text(record)
    }
    fn apply(input: &String) -> String {
        unknown::text_without_unknown(input)
    }
    fn write(output: &String, out: &mut Vec<u8>) {
        out.extend(output.as_bytes());
    }
}

/// Language setting, custom words, text: every text step of a dictation AI
/// cleanup does not edit, in the order of `shape_transcript`
/// (`managers/transcription.rs`) and `deliver` (`actions/output.rs`).
struct Pipeline;
impl Op for Pipeline {
    type Input = (String, Vec<String>, String);
    type Output = (String, u32);
    fn read(record: &[u8]) -> Self::Input {
        let [setting, words, text] = fields(record);
        (setting, items(&words), text)
    }
    fn apply((setting, words, text): &Self::Input) -> Self::Output {
        let (processed, fixes) =
            apply_custom_words_counted(&normalize_transcription_output(text), words, THRESHOLD);
        let Some(language) = detect(setting, &processed) else {
            return (processed, fixes);
        };
        let processed = before_cleanup(&processed, language);
        (
            after_cleanup(&raw_only(&processed, language), language),
            fixes,
        )
    }
    fn write((text, count): &Self::Output, out: &mut Vec<u8>) {
        out.extend(format!("{text}{FIELD}{count}").as_bytes());
    }
}

/// f32 samples to f32 levels.
struct Levels;
impl Op for Levels {
    type Input = Vec<f32>;
    type Output = Vec<f32>;
    fn read(record: &[u8]) -> Vec<f32> {
        Reader(record).rest_f32s()
    }
    fn apply(input: &Vec<f32>) -> Vec<f32> {
        frame_levels(input)
    }
    fn write(output: &Vec<f32>, out: &mut Vec<u8>) {
        write_f32s(output, out);
    }
}

/// u32 whisper mode, f32 samples. Gives the raised samples, or nothing.
struct Gain;
impl Op for Gain {
    type Input = (bool, Vec<f32>);
    type Output = Option<Vec<f32>>;
    fn read(record: &[u8]) -> Self::Input {
        let mut reader = Reader(record);
        (reader.u32() != 0, reader.rest_f32s())
    }
    fn apply((whisper, samples): &Self::Input) -> Self::Output {
        normalize_quiet_speech(samples, GainProfile::new(*whisper))
    }
    fn write(output: &Self::Output, out: &mut Vec<u8>) {
        if let Some(samples) = output {
            write_f32s(samples, out);
        }
    }
}

macro_rules! cut {
    ($name:ident, $function:ident) => {
        /// u32 longest piece, f32 samples. Gives u32 starts and ends.
        struct $name;
        impl Op for $name {
            type Input = (usize, Vec<f32>);
            type Output = Vec<Range<usize>>;
            fn read(record: &[u8]) -> Self::Input {
                let mut reader = Reader(record);
                (reader.u32(), reader.rest_f32s())
            }
            fn apply((max_len, samples): &Self::Input) -> Self::Output {
                $function(samples, *max_len)
            }
            fn write(output: &Self::Output, out: &mut Vec<u8>) {
                write_ranges(output, out);
            }
        }
    };
}

cut!(Split, split_at_pauses);
cut!(SpeechPieces, speech_pieces);

/// f32 samples to one byte a frame.
struct SpeechFrames;
impl Op for SpeechFrames {
    type Input = Vec<f32>;
    type Output = Vec<bool>;
    fn read(record: &[u8]) -> Vec<f32> {
        Reader(record).rest_f32s()
    }
    fn apply(input: &Vec<f32>) -> Vec<bool> {
        speech_frames(input)
    }
    fn write(output: &Vec<bool>, out: &mut Vec<u8>) {
        out.extend(output.iter().map(|speech| u8::from(*speech)));
    }
}

/// f32 samples to one byte.
struct IsSilent;
impl Op for IsSilent {
    type Input = Vec<f32>;
    type Output = bool;
    fn read(record: &[u8]) -> Vec<f32> {
        Reader(record).rest_f32s()
    }
    fn apply(input: &Vec<f32>) -> bool {
        is_silent(input)
    }
    fn write(output: &bool, out: &mut Vec<u8>) {
        out.push(u8::from(*output));
    }
}

struct TailInput {
    config: (u64, u64),
    recorded: Vec<f32>,
    after: Vec<f32>,
}

/// u32 shortest tail in ms, u32 stop sound guard in ms, u32 samples before
/// the release, then the f32 samples before and after it. Gives the f32
/// threshold and the tail's u32 length in frames, or nothing for a tap.
struct Tail;
impl Op for Tail {
    type Input = TailInput;
    type Output = Option<(f32, u32)>;
    fn read(record: &[u8]) -> TailInput {
        let mut reader = Reader(record);
        let config = (reader.u32() as u64, reader.u32() as u64);
        let before = reader.u32();
        TailInput {
            config,
            recorded: reader.f32s(before),
            after: reader.rest_f32s(),
        }
    }
    fn apply(input: &TailInput) -> Self::Output {
        let threshold = threshold_for(&input.recorded)?;
        let config = TailConfig::new(input.config.0, input.config.1);
        let quiet = ended_quiet(&input.recorded, threshold);
        let mut tail = ReleaseTail::new(config, threshold, quiet);
        let mut frames = 0;
        for level in frame_levels(&input.after[..input.after.len() / FRAME * FRAME]) {
            frames += 1;
            if tail.push_frame(level) == Step::Finish {
                break;
            }
        }
        Some((threshold, frames))
    }
    fn write(output: &Self::Output, out: &mut Vec<u8>) {
        if let Some((threshold, frames)) = output {
            out.extend(threshold.to_le_bytes());
            out.extend(frames.to_le_bytes());
        }
    }
}

struct HolesInput {
    heard: Heard,
    piece_len: usize,
    speech: Vec<bool>,
}

/// u32 text length, the text, u32 word count, each word's f64 start and end
/// in seconds, u32 samples of the piece, one byte a frame. Gives each hole's
/// u32 start, end and words before, then the text with the holes filled.
struct Holes;
impl Op for Holes {
    type Input = HolesInput;
    type Output = (Vec<holes::Hole>, String);
    fn read(record: &[u8]) -> HolesInput {
        let mut reader = Reader(record);
        let len = reader.u32();
        let text = text(reader.take(len));
        let words = (0..reader.u32())
            .map(|_| reader.f64()..reader.f64())
            .collect();
        HolesInput {
            heard: Heard { text, words },
            piece_len: reader.u32(),
            speech: reader.0.iter().map(|byte| *byte != 0).collect(),
        }
    }
    fn apply(input: &HolesInput) -> Self::Output {
        let found = holes::find(&input.heard, input.piece_len, &input.speech);
        let fills: Vec<(usize, String)> = found
            .iter()
            .map(|hole| (hole.words_before, " heard  again ".to_string()))
            .collect();
        let filled = holes::fill(&input.heard.text, &fills);
        (found, filled)
    }
    fn write((found, filled): &Self::Output, out: &mut Vec<u8>) {
        for hole in found {
            write_ranges(std::slice::from_ref(&hole.audio), out);
            out.extend((hole.words_before as u32).to_le_bytes());
        }
        out.extend(filled.as_bytes());
    }
}

/// u32 first and u32 end of a range of scalar values. For each, a byte of
/// class bits, then its lowercase, its uppercase and its canonical
/// decomposition without combining marks. This checks the Unicode tables the
/// two languages carry against each other.
struct Chars;
impl Op for Chars {
    type Input = Range<u32>;
    type Output = Vec<u8>;
    fn read(record: &[u8]) -> Range<u32> {
        let mut reader = Reader(record);
        reader.u32() as u32..reader.u32() as u32
    }
    fn apply(input: &Range<u32>) -> Vec<u8> {
        use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};
        let mut out = String::new();
        for c in input.clone().filter_map(char::from_u32) {
            let bits = u8::from(c.is_alphabetic())
                | u8::from(c.is_alphanumeric()) << 1
                | u8::from(c.is_whitespace()) << 2
                | u8::from(c.is_uppercase()) << 3
                | u8::from(c.is_lowercase()) << 4
                | u8::from(is_combining_mark(c)) << 5;
            out.push(char::from(bits + b' '));
            out.extend(c.to_lowercase());
            out.push('|');
            out.extend(c.to_uppercase());
            out.push('|');
            out.extend(c.to_string().nfd());
            out.push('\n');
        }
        out.into_bytes()
    }
    fn write(output: &Vec<u8>, out: &mut Vec<u8>) {
        out.extend(output);
    }
}
