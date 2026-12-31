//! What the speech model listens to on a track: everything but its dead air.
//!
//! System audio is digital silence whenever no app plays, often half of a
//! call, and the model takes as long over that as over speech. So it gets a
//! copy without those stretches, and the words it hears are put back at
//! their times on the track. Only frames that hold nothing at all are left
//! out: room noise, however quiet, stays.

use std::ops::Range;
use std::path::{Path, PathBuf};

use super::capture::free_bytes;
use super::coordinator::LOW_DISK_BYTES;
use super::protocol::Word;
use super::track_audio;
use crate::audio_toolkit::constants::TARGET_SAMPLE_RATE;
use crate::audio_toolkit::gain::{DIGITAL_SILENCE_DBFS, FRAME};

/// Left of the silence on each side of a cut, in 20 ms frames: half a
/// second, so the words around it still have their pause.
const PAUSE: usize = 25;
/// The least a cut takes out: a second.
const MIN_CUT: usize = 50;
/// A copy that would leave out less than this is not made.
const MIN_CUT_PERCENT: usize = 10;

/// The stretches of a track to listen to, in 20 ms frames. `None` when there
/// is too little dead air for a copy to save time.
fn listened(levels: &[f32]) -> Option<Vec<Range<usize>>> {
    let mut stretches = Vec::new();
    let mut from = 0;
    let mut dead_from = 0;
    for frame in 0..=levels.len() {
        let holds_nothing = |level: &f32| *level <= DIGITAL_SILENCE_DBFS;
        if levels.get(frame).is_some_and(holds_nothing) {
            continue;
        }
        if frame - dead_from >= 2 * PAUSE + MIN_CUT {
            stretches.push(from..dead_from + PAUSE);
            from = frame - PAUSE;
        }
        dead_from = frame + 1;
    }
    stretches.push(from..levels.len());
    let cut = levels.len() - stretches.iter().map(Range::len).sum::<usize>();
    (cut > 0 && cut * 100 >= levels.len() * MIN_CUT_PERCENT).then_some(stretches)
}

fn seconds(frames: usize) -> f64 {
    (frames * FRAME) as f64 / f64::from(TARGET_SAMPLE_RATE)
}

/// A stretch of the copy, with its times in seconds.
#[derive(Debug, PartialEq)]
struct Stretch {
    in_copy: f64,
    on_track: Range<f64>,
}

fn stretches(listened: &[Range<usize>]) -> Vec<Stretch> {
    let mut copied = 0;
    listened
        .iter()
        .map(|frames| {
            let in_copy = seconds(copied);
            copied += frames.len();
            Stretch {
                in_copy,
                on_track: seconds(frames.start)..seconds(frames.end),
            }
        })
        .collect()
}

/// The file the speech model reads for one track: a copy without the dead
/// air, deleted with this value, or the track itself.
pub struct Heard {
    path: PathBuf,
    /// Empty when `path` is the track itself.
    copied: Vec<Stretch>,
}

impl Heard {
    /// Makes the copy at `copy` when there is dead air to leave out. A copy
    /// that cannot be made only costs the time it would have saved.
    pub fn of(track: &Path, copy: PathBuf) -> Self {
        let free = copy.parent().and_then(free_bytes);
        Self::with_free_bytes(track, copy, free)
    }

    /// No copy when it would leave less than `LOW_DISK_BYTES`: another
    /// meeting may be recording on that disk.
    fn with_free_bytes(track: &Path, copy: PathBuf, free: Option<u64>) -> Self {
        let whole = Self {
            path: track.to_path_buf(),
            copied: Vec::new(),
        };
        let size = std::fs::metadata(track).map_or(0, |file| file.len());
        if free.is_some_and(|free| free < LOW_DISK_BYTES + size) {
            log::info!("Kept a meeting track's dead air: too little free space for a copy");
            return whole;
        }
        let Some(listened) = track_audio::levels(track)
            .ok()
            .and_then(|track| listened(&track.levels))
        else {
            return whole;
        };
        let heard = Self {
            path: copy,
            copied: stretches(&listened),
        };
        match track_audio::copy_frames(track, &listened, &heard.path) {
            Ok(()) => heard,
            Err(error) => {
                log::warn!("Cannot leave out a meeting track's dead air: {error}");
                whole
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Gives words timed on the copy their times on the track. A word ends
    /// in the stretch it starts in: nobody speaks through dead air.
    pub fn put_back(&self, words: &mut [Word]) {
        for word in words {
            let after = self
                .copied
                .partition_point(|stretch| stretch.in_copy <= word.s);
            let Some(stretch) = after.checked_sub(1).map(|index| &self.copied[index]) else {
                continue;
            };
            let moved = stretch.on_track.start - stretch.in_copy;
            word.s += moved;
            word.e = (word.e + moved).min(stretch.on_track.end).max(word.s);
        }
    }
}

impl Drop for Heard {
    fn drop(&mut self) {
        if !self.copied.is_empty() {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPEECH: f32 = -20.0;
    const ROOM: f32 = -85.0;
    const NOTHING: f32 = -180.0;

    fn levels(stretches: &[(f32, usize)]) -> Vec<f32> {
        stretches
            .iter()
            .flat_map(|&(level, frames)| std::iter::repeat_n(level, frames))
            .collect()
    }

    fn word(s: f64, e: f64) -> Word {
        Word {
            w: "mot".into(),
            s,
            e,
        }
    }

    #[test]
    fn dead_air_is_cut_down_to_a_pause_on_each_side() {
        let track = levels(&[(NOTHING, 200), (SPEECH, 100), (NOTHING, 300), (SPEECH, 50)]);
        assert_eq!(listened(&track), Some(vec![0..25, 175..325, 575..650]));
        // The dead air at the end too.
        let track = levels(&[(SPEECH, 100), (NOTHING, 300)]);
        assert_eq!(listened(&track), Some(vec![0..125, 375..400]));
    }

    #[test]
    fn a_silent_track_keeps_enough_to_be_listened_to() {
        assert_eq!(
            listened(&levels(&[(NOTHING, 1_000)])),
            Some(vec![0..25, 975..1_000])
        );
    }

    #[test]
    fn a_track_with_little_dead_air_is_heard_whole() {
        assert_eq!(listened(&[]), None);
        // The quietest room is not dead air.
        assert_eq!(listened(&levels(&[(SPEECH, 100), (ROOM, 900)])), None);
        // Pauses between words, however many.
        let pauses = levels(&[(SPEECH, 50), (NOTHING, 99)].repeat(40));
        assert_eq!(listened(&pauses), None);
        // One gap in an hour.
        let gap = levels(&[(SPEECH, 90_000), (NOTHING, 9_000), (SPEECH, 90_000)]);
        assert_eq!(listened(&gap), None);
    }

    #[test]
    fn words_go_back_to_their_times_on_the_track() {
        let track = levels(&[(NOTHING, 200), (SPEECH, 100), (NOTHING, 300), (SPEECH, 50)]);
        let heard = Heard {
            path: PathBuf::new(),
            copied: stretches(&listened(&track).unwrap()),
        };
        // The copy: 0.5 s of silence, 3 s from 3.5 s on, 1.5 s from 11.5 s on.
        let mut words = vec![
            word(0.2, 0.4),
            word(1.0, 1.4),
            word(3.0, 3.6),
            word(4.0, 4.3),
            word(4.9, 5.4),
        ];
        heard.put_back(&mut words);
        let times: Vec<(f64, f64)> = words
            .iter()
            .map(|word| {
                let ms = |seconds: f64| (seconds * 1000.0).round() / 1000.0;
                (ms(word.s), ms(word.e))
            })
            .collect();
        assert_eq!(
            times,
            [
                (0.2, 0.4),
                (4.0, 4.4),
                // Cut short where the copy leaps over the dead air.
                (6.0, 6.5),
                (12.0, 12.3),
                (12.9, 13.0),
            ]
        );
    }

    fn write(path: &Path, samples: &[i16]) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: TARGET_SAMPLE_RATE,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for sample in samples {
            writer.write_sample(*sample).unwrap();
        }
        writer.finalize().unwrap();
    }

    /// `seconds` of a sound no other place of the track holds.
    fn sound(seconds: usize, seed: i16) -> Vec<i16> {
        (0..seconds * 16_000)
            .map(|at| 4_000 + seed + (at % 997) as i16)
            .collect()
    }

    #[test]
    fn the_copy_holds_the_track_without_its_dead_air_and_goes_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let track = dir.path().join("system.wav");
        let copy = dir.path().join("system.heard.wav");
        let silence = |seconds: usize| vec![0i16; seconds * 16_000];
        // The track ends inside a frame.
        let end = &sound(12, 7)[..12 * 16_000 - 100];
        write(&track, &[&sound(3, 1)[..], &silence(20), end].concat());

        let heard = Heard::of(&track, copy.clone());
        assert_eq!(heard.path(), copy);
        let samples: Vec<i16> = hound::WavReader::open(&copy)
            .unwrap()
            .into_samples()
            .map(Result::unwrap)
            .collect();
        assert!(samples == [&sound(3, 1)[..], &silence(1), end].concat());
        // A sound heard 5 s into the copy was made 24 s into the track.
        let mut words = vec![word(5.0, 5.5)];
        heard.put_back(&mut words);
        assert_eq!(words, [word(24.0, 24.5)]);

        drop(heard);
        assert!(!copy.exists());
        assert!(track.exists());
    }

    #[test]
    fn a_track_heard_whole_is_read_in_place_and_stays() {
        let dir = tempfile::tempdir().unwrap();
        let track = dir.path().join("mic.wav");
        let copy = dir.path().join("mic.heard.wav");
        write(&track, &sound(10, 1));

        let heard = Heard::of(&track, copy.clone());
        assert_eq!(heard.path(), track);
        let mut words = vec![word(5.0, 5.5)];
        heard.put_back(&mut words);
        assert_eq!(words, [word(5.0, 5.5)]);
        drop(heard);
        assert!(track.exists());

        // Nor does a copy that cannot be written lose the track.
        write(&track, &[sound(3, 1), vec![0; 20 * 16_000]].concat());
        let heard = Heard::of(&track, dir.path().join("missing").join("mic.heard.wav"));
        assert_eq!(heard.path(), track);
        drop(heard);
        assert!(track.exists());
        assert!(!copy.exists());
    }

    /// The copy may take hundreds of megabytes, and another meeting may be
    /// recording.
    #[test]
    fn no_copy_takes_the_last_free_space() {
        let dir = tempfile::tempdir().unwrap();
        let track = dir.path().join("mic.wav");
        let copy = dir.path().join("mic.heard.wav");
        write(&track, &[sound(3, 1), vec![0; 20 * 16_000]].concat());
        let needed = LOW_DISK_BYTES + track.metadata().unwrap().len();

        let heard = Heard::with_free_bytes(&track, copy.clone(), Some(needed - 1));
        assert_eq!(heard.path(), track);
        assert!(!copy.exists());

        for free in [Some(needed), None] {
            let heard = Heard::with_free_bytes(&track, copy.clone(), free);
            assert_eq!(heard.path(), copy);
        }
    }
}
