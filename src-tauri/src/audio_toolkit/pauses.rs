//! Cuts a long dictation at pauses so each piece fits one pass of the local
//! engine. Pieces never overlap and never end inside a word: an engine's own
//! long-audio mode overlaps fixed windows, and its seams drop or repeat words.
//! Levels are the 20 ms frame energies meetings already use.

use super::constants::TARGET_SAMPLE_RATE;
use super::gain::{frame_levels, nth_lowest, signal_levels, DIGITAL_SILENCE_DBFS, FRAME};
use crate::meetings::chunking::speech_threshold;
use std::cell::LazyCell;
use std::ops::Range;

/// A cut is searched for in the last 6 s before a piece's maximum length.
const SEARCH_FRAMES: usize = 6 * TARGET_SAMPLE_RATE as usize / FRAME;
/// Frames up to this far above the clip's noise floor are a pause.
pub(crate) const PAUSE_OVER_NOISE_DB: f32 = 6.0;
/// 160 ms, the shortest run of quiet frames that counts as a pause.
pub(crate) const MIN_PAUSE_FRAMES: usize = 8;
/// Without a pause, the cut lands in the quietest 100 ms.
const QUIETEST_FRAMES: usize = 5;
/// Less speech than 200 ms is no speech.
const MIN_SPEECH_FRAMES: usize = 10;
/// 100 ms of unbroken speech is a word, however short; a click is shorter.
const MIN_WORD_FRAMES: usize = 5;

/// The noise floor: the 10th percentile of the frames that hold any signal.
pub(crate) fn noise_floor(levels: &[f32]) -> f32 {
    let mut signal = signal_levels(levels);
    if signal.is_empty() {
        return DIGITAL_SILENCE_DBFS;
    }
    let index = (signal.len() - 1) / 10;
    nth_lowest(&mut signal, index)
}

/// The level under which a frame is a pause.
fn pause_level(levels: &[f32]) -> f32 {
    noise_floor(levels) + PAUSE_OVER_NOISE_DB
}

/// Splits 16 kHz `samples` into contiguous pieces of at most `max_len`
/// samples. A clip that fits is one piece; an empty clip has none.
pub fn split_at_pauses(samples: &[f32], max_len: usize) -> Vec<Range<usize>> {
    split_from(&frame_levels(samples), samples.len(), 0, max_len)
}

/// `split_at_pauses` of `len` samples whose frame levels are `levels`, from
/// `from` on, a cut it made.
fn split_from(levels: &[f32], len: usize, from: usize, max_len: usize) -> Vec<Range<usize>> {
    // Read once, not at every cut: a meeting's track is cut whole, and an hour
    // has 180,000 levels and hundreds of cuts.
    let quiet_below = LazyCell::new(|| pause_level(levels));
    let mut pieces = Vec::new();
    let mut start = from;
    while let Some(cut) = cut_from(levels, len, start, max_len, || *quiet_below) {
        pieces.push(start..cut);
        start = cut;
    }
    if start < len {
        pieces.push(start..len);
    }
    pieces
}

/// Where `split_at_pauses` ends the piece starting at `start`, a cut it
/// made, once the `len` samples whose frame levels are `levels` reach past
/// the piece's maximum length; `None` while the rest fits one piece. Only the
/// frames up to that length are read, so a recording still growing gets the
/// cut the whole clip would, but for its noise floor, read from the audio so
/// far.
pub fn next_cut(levels: &[f32], len: usize, start: usize, max_len: usize) -> Option<usize> {
    cut_from(levels, len, start, max_len, || pause_level(levels))
}

fn cut_from(
    levels: &[f32],
    len: usize,
    start: usize,
    max_len: usize,
    quiet_below: impl Fn() -> f32,
) -> Option<usize> {
    if len.saturating_sub(start) <= max_len {
        return None;
    }
    let max_frames = (max_len / FRAME).max(1);
    Some(cut_frame(levels, quiet_below(), start / FRAME, max_frames) * FRAME)
}

/// The frame boundary that ends the piece starting at frame `first`: the
/// middle of the longest pause in the search window, the latest on ties, or
/// else the middle of its quietest 100 ms. Always after `first` and at most
/// `max_frames` from it.
fn cut_frame(levels: &[f32], quiet_below: f32, first: usize, max_frames: usize) -> usize {
    let end = first + max_frames;
    let from = end.saturating_sub(SEARCH_FRAMES).max(first + 1);

    let mut longest = (0, from);
    let mut run = 0;
    for (frame, level) in levels.iter().enumerate().take(end).skip(from) {
        if *level < quiet_below {
            run += 1;
            if run >= longest.0 {
                longest = (run, frame + 1 - run);
            }
        } else {
            run = 0;
        }
    }
    if longest.0 >= MIN_PAUSE_FRAMES {
        return longest.1 + longest.0 / 2;
    }

    if end < from + QUIETEST_FRAMES {
        return end;
    }
    let mut quietest = (f32::INFINITY, from);
    for window in from..=end - QUIETEST_FRAMES {
        let energy: f32 = levels[window..window + QUIETEST_FRAMES].iter().sum();
        if energy <= quietest.0 {
            quietest = (energy, window);
        }
    }
    quietest.1 + QUIETEST_FRAMES / 2
}

/// Whether a clip holds no speech, judged by the threshold meetings use. The
/// engine is not run on it: a recogniser fed silence invents words.
pub fn is_silent(samples: &[f32]) -> bool {
    speech_level(&frame_levels(samples)).is_none()
}

/// The level speech reaches in a clip, `None` when it holds no speech.
fn speech_level(levels: &[f32]) -> Option<f32> {
    let threshold = speech_threshold(levels)?;
    let speech = levels.iter().filter(|level| **level >= threshold).count();
    (speech >= MIN_SPEECH_FRAMES).then_some(threshold)
}

/// `split_at_pauses`, keeping only the pieces with speech: none for a silent
/// clip, and never the pause a dictation ends on, which the cut leaves on
/// its own, even with a click or a breath in it. A piece is judged by the
/// whole clip's speech level, since its own noise floor would make room
/// noise look like speech, and needs as much speech as a whole clip or one
/// short word, such as a last "Oui." the cut left alone.
pub fn speech_pieces(samples: &[f32], max_len: usize) -> Vec<Range<usize>> {
    speech_pieces_from(samples, 0, max_len)
}

/// `speech_pieces` of the audio from `from` on, a cut `split_at_pauses`
/// made: the rest is cut and judged by the whole clip's levels.
pub fn speech_pieces_from(samples: &[f32], from: usize, max_len: usize) -> Vec<Range<usize>> {
    let levels = frame_levels(samples);
    let speech = speech_frames_of(&levels);
    if speech.is_empty() {
        return Vec::new();
    }
    split_from(&levels, samples.len(), from, max_len)
        .into_iter()
        .filter(|piece| holds_speech(&speech[piece.start / FRAME..piece.end.div_ceil(FRAME)]))
        .collect()
}

/// Whether a piece whose frames are `speech` holds as much speech as a whole
/// clip or one short word.
pub fn holds_speech(speech: &[bool]) -> bool {
    speech.iter().filter(|frame| **frame).count() >= MIN_SPEECH_FRAMES
        || speech
            .windows(MIN_WORD_FRAMES)
            .any(|run| run.iter().all(|frame| *frame))
}

/// Whether each 20 ms frame of `samples` is speech, by the whole clip's
/// speech level as `speech_pieces` judges. Empty for a clip with no speech.
pub fn speech_frames(samples: &[f32]) -> Vec<bool> {
    speech_frames_of(&frame_levels(samples))
}

/// `speech_frames` of the frames whose levels are `levels`.
pub fn speech_frames_of(levels: &[f32]) -> Vec<bool> {
    match speech_level(levels) {
        Some(threshold) => levels.iter().map(|level| *level >= threshold).collect(),
        None => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPEECH: f32 = -22.0;
    const ROOM: f32 = -60.0;
    const SECOND: usize = TARGET_SAMPLE_RATE as usize;

    fn samples_for_ms(ms: usize) -> usize {
        ms * SECOND / 1_000
    }

    /// A 440 Hz tone whose level follows `segments` of `(ms, dBFS)`.
    fn clip(segments: &[(usize, f32)]) -> Vec<f32> {
        let mut samples = Vec::new();
        for (ms, dbfs) in segments {
            let amplitude = std::f32::consts::SQRT_2 * 10f32.powf(dbfs / 20.0);
            for _ in 0..samples_for_ms(*ms) {
                let t = samples.len() as f32 / SECOND as f32;
                samples.push(amplitude * (2.0 * std::f32::consts::PI * 440.0 * t).sin());
            }
        }
        samples
    }

    /// Speech at syllable rhythm, loud then softer frames, with no pause.
    fn talking(ms: usize) -> Vec<(usize, f32)> {
        (0..ms / 60)
            .flat_map(|_| [(40, SPEECH), (20, SPEECH - 10.0)])
            .collect()
    }

    fn at_ms(sample: usize) -> usize {
        sample * 1_000 / SECOND
    }

    fn assert_covers(pieces: &[Range<usize>], len: usize, max_len: usize) {
        assert_eq!(pieces.first().map(|piece| piece.start), Some(0));
        assert_eq!(pieces.last().map(|piece| piece.end), Some(len));
        for pair in pieces.windows(2) {
            assert_eq!(pair[0].end, pair[1].start, "{pieces:?}");
        }
        for piece in pieces {
            assert!(!piece.is_empty(), "{pieces:?}");
            assert!(piece.len() <= max_len, "{pieces:?}");
        }
    }

    #[test]
    fn the_noise_floor_is_the_tenth_percentile_of_the_signal() {
        // Twenty levels from -60 up, out of order, and frames of no signal.
        let mut levels: Vec<f32> = (0..20).map(|at| -60.0 + (at * 7 % 20) as f32).collect();
        levels.extend([-180.0; 5]);
        assert_eq!(noise_floor(&levels), -59.0);
        assert_eq!(noise_floor(&[-180.0; 5]), DIGITAL_SILENCE_DBFS);
        assert_eq!(noise_floor(&[]), DIGITAL_SILENCE_DBFS);
    }

    #[test]
    fn a_clip_under_the_limit_is_one_piece() {
        let samples = clip(&talking(9_000));
        assert_eq!(
            split_at_pauses(&samples, samples_for_ms(14_500)),
            vec![0..samples.len()]
        );
        let exact = samples_for_ms(9_000);
        assert_eq!(split_at_pauses(&samples, exact), vec![0..samples.len()]);
        assert!(split_at_pauses(&[], samples_for_ms(14_500)).is_empty());
    }

    #[test]
    fn the_cut_lands_inside_the_longest_pause_near_the_limit() {
        let mut segments = Vec::new();
        segments.extend(talking(3_000));
        // A long pause, but too early: it would leave a short first piece.
        segments.push((1_000, ROOM));
        segments.extend(talking(6_000));
        segments.push((300, ROOM));
        segments.extend(talking(1_680));
        segments.push((600, ROOM));
        segments.extend(talking(8_040));
        let samples = clip(&segments);

        let pieces = split_at_pauses(&samples, samples_for_ms(14_500));
        assert_covers(&pieces, samples.len(), samples_for_ms(14_500));
        assert_eq!(pieces.len(), 2, "{pieces:?}");
        let cut = at_ms(pieces[0].end);
        assert!((12_000..12_600).contains(&cut), "cut at {cut} ms");
    }

    #[test]
    fn equal_pauses_cut_at_the_latest() {
        let mut segments = Vec::new();
        segments.extend(talking(9_000));
        segments.push((400, ROOM));
        segments.extend(talking(3_000));
        segments.push((400, ROOM));
        segments.extend(talking(6_000));
        let samples = clip(&segments);

        let pieces = split_at_pauses(&samples, samples_for_ms(14_500));
        let cut = at_ms(pieces[0].end);
        assert!((12_400..12_800).contains(&cut), "cut at {cut} ms");
    }

    #[test]
    fn without_a_pause_the_cut_lands_in_the_quietest_moment() {
        let mut segments = Vec::new();
        segments.extend(talking(11_040));
        // A dip shorter than a pause, between two words.
        segments.push((100, SPEECH - 30.0));
        segments.extend(talking(9_000));
        let samples = clip(&segments);

        let pieces = split_at_pauses(&samples, samples_for_ms(14_500));
        assert_covers(&pieces, samples.len(), samples_for_ms(14_500));
        let cut = at_ms(pieces[0].end);
        assert!((11_040..11_140).contains(&cut), "cut at {cut} ms");
    }

    #[test]
    fn no_piece_is_ever_longer_than_the_limit() {
        let mut state: u32 = 11;
        let mut next = move || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            state >> 8
        };
        for _ in 0..30 {
            let max_len = samples_for_ms(1_000 + (next() % 20_000) as usize);
            let segments: Vec<(usize, f32)> = (0..next() % 120)
                .map(|_| {
                    (
                        20 * (1 + next() % 40) as usize,
                        -90.0 + (next() % 80) as f32,
                    )
                })
                .collect();
            let mut samples = clip(&segments);
            samples.extend(std::iter::repeat_n(0.0, (next() % 300) as usize));
            let pieces = split_at_pauses(&samples, max_len);
            if samples.is_empty() {
                assert!(pieces.is_empty());
                continue;
            }
            assert_covers(&pieces, samples.len(), max_len);
            assert_eq!(pieces, split_at_pauses(&samples, max_len));
        }
    }

    #[test]
    fn a_steady_tone_is_still_cut_within_the_limit() {
        let samples = clip(&[(40_000, SPEECH)]);
        let pieces = split_at_pauses(&samples, samples_for_ms(14_500));
        assert_covers(&pieces, samples.len(), samples_for_ms(14_500));
    }

    #[test]
    fn silence_and_room_noise_hold_no_speech() {
        assert!(is_silent(&[]));
        assert!(is_silent(&vec![0.0; 3 * SECOND]));
        assert!(is_silent(&clip(&[(3_000, ROOM)])));
        // A 100 ms click in a quiet room is not a dictation.
        assert!(is_silent(&clip(&[
            (1_500, ROOM),
            (100, SPEECH),
            (1_400, ROOM)
        ])));
    }

    #[test]
    fn a_click_in_the_closing_pause_does_not_make_it_speech() {
        let max_len = samples_for_ms(14_500);
        let ending = |last: (usize, f32)| {
            let mut segments = talking(13_000);
            segments.extend([(1_000, ROOM), last, (1_600, ROOM)]);
            clip(&segments)
        };
        // 40 ms of a click or a breath, well over the speech threshold.
        let click = ending((40, -30.0));
        let pieces = speech_pieces(&click, max_len);
        assert_eq!(pieces.len(), 1, "{pieces:?}");
        assert!(at_ms(pieces[0].end) < 14_500, "{pieces:?}");
        // A last word of 400 ms after the pause is kept.
        let word = ending((400, SPEECH));
        assert_eq!(speech_pieces(&word, max_len).len(), 2);
    }

    #[test]
    fn a_short_word_alone_in_its_piece_is_kept() {
        let max_len = samples_for_ms(14_500);
        // A clipped "Oui." of 160 ms after the closing pause.
        let mut segments = talking(13_000);
        segments.extend([(1_000, ROOM), (160, SPEECH), (1_600, ROOM)]);
        assert_eq!(speech_pieces(&clip(&segments), max_len).len(), 2);
        // An "OK" of 170 ms alone in a long silence.
        let mut segments = talking(13_000);
        segments.extend([(5_000, ROOM), (170, SPEECH), (5_000, ROOM)]);
        assert_eq!(speech_pieces(&clip(&segments), max_len).len(), 2);
    }

    #[test]
    fn short_or_continuous_speech_is_not_silent() {
        assert!(!is_silent(&clip(&[
            (1_000, ROOM),
            (400, SPEECH),
            (1_000, ROOM)
        ])));
        assert!(!is_silent(&clip(&talking(5_000))));
        assert!(!is_silent(&clip(&[(2_000, SPEECH)])));
    }

    #[test]
    fn each_frame_is_speech_by_the_level_of_the_whole_clip() {
        let samples = clip(&[(1_000, ROOM), (2_000, SPEECH), (1_000, ROOM)]);
        let frames = speech_frames(&samples);
        let per_second = SECOND / FRAME;
        assert_eq!(frames.len(), samples.len() / FRAME);
        assert!(frames[..per_second - 2].iter().all(|frame| !frame));
        assert!(frames[per_second + 2..3 * per_second - 2]
            .iter()
            .all(|frame| *frame));
        assert!(frames[3 * per_second + 2..].iter().all(|frame| !frame));
        assert!(speech_frames(&clip(&[(3_000, ROOM)])).is_empty());
    }
}
