//! Reads a meeting track from disk a block at a time: a three-hour track is
//! about 350 MB of samples and never sits in memory whole.

use anyhow::{anyhow, Context, Result};
use std::io::Read;
use std::ops::Range;
use std::path::Path;

use crate::audio_toolkit::constants::TARGET_SAMPLE_RATE;
use crate::audio_toolkit::gain::{frame_levels, FRAME};

const SAMPLES_PER_MS: u64 = TARGET_SAMPLE_RATE as u64 / 1000;
/// Ten seconds of samples, a whole number of 20 ms frames.
const BLOCK: usize = FRAME * 500;

pub struct TrackLevels {
    pub duration_ms: u64,
    /// One level in dBFS per 20 ms.
    pub levels: Vec<f32>,
}

fn open(path: &Path) -> Result<hound::WavReader<std::io::BufReader<std::fs::File>>> {
    let reader =
        hound::WavReader::open(path).with_context(|| format!("Cannot open {}", path.display()))?;
    let spec = reader.spec();
    if spec.channels != 1
        || spec.sample_rate != TARGET_SAMPLE_RATE
        || spec.bits_per_sample != 16
        || spec.sample_format != hound::SampleFormat::Int
    {
        return Err(anyhow!("{} is not a 16 kHz mono track", path.display()));
    }
    Ok(reader)
}

fn to_f32(sample: i16) -> f32 {
    f32::from(sample) / f32::from(i16::MAX)
}

/// Appends the next `count` samples of a track `open` accepted, 16-bit little
/// endian on disk. hound's own iterator goes through the reader once per
/// sample, which is most of the time a long track takes. A track cut short is
/// an error, as with hound.
fn append(
    track: &mut impl Read,
    bytes: &mut Vec<u8>,
    count: usize,
    samples: &mut Vec<f32>,
) -> Result<()> {
    let mut left = count;
    while left > 0 {
        let now = left.min(BLOCK);
        bytes.resize(now * 2, 0);
        track.read_exact(bytes)?;
        samples.extend(
            bytes
                .chunks_exact(2)
                .map(|sample| to_f32(i16::from_le_bytes([sample[0], sample[1]]))),
        );
        left -= now;
    }
    Ok(())
}

pub fn levels(path: &Path) -> Result<TrackLevels> {
    let reader = open(path)?;
    let total = u64::from(reader.duration());
    let mut track = reader.into_inner();
    let mut levels = Vec::with_capacity((total / FRAME as u64 + 1) as usize);
    let mut bytes = Vec::with_capacity(BLOCK * 2);
    let mut block = Vec::with_capacity(BLOCK);
    let mut left = total as usize;
    while left > 0 {
        let now = left.min(BLOCK);
        block.clear();
        append(&mut track, &mut bytes, now, &mut block)?;
        levels.extend(frame_levels(&block));
        left -= now;
    }
    Ok(TrackLevels {
        duration_ms: total / SAMPLES_PER_MS,
        levels,
    })
}

/// Replace the buffer with `[start_ms, end_ms)`, clipped to the track.
pub fn read_range(path: &Path, start_ms: u64, end_ms: u64, samples: &mut Vec<f32>) -> Result<()> {
    samples.clear();
    let mut reader = open(path)?;
    let total = u64::from(reader.duration());
    let start = (start_ms * SAMPLES_PER_MS).min(total);
    let end = (end_ms * SAMPLES_PER_MS).clamp(start, total);
    reader.seek(start as u32)?;
    // Without the reservation a ten-minute piece grows to 64 MiB, while three
    // uploads can be in flight.
    let count = (end - start) as usize;
    samples.try_reserve_exact(count)?;
    append(
        &mut reader.into_inner(),
        &mut Vec::with_capacity(BLOCK.min(count) * 2),
        count,
        samples,
    )
}

/// Writes `ranges` of a track, in 20 ms frames, in order and with nothing in
/// between, to a track of its own. A range past the end stops there.
pub fn copy_frames(path: &Path, ranges: &[Range<usize>], to: &Path) -> Result<()> {
    let reader = open(path)?;
    let spec = reader.spec();
    let total = reader.duration() as usize;
    let mut track = reader.into_inner();
    let mut copy = hound::WavWriter::create(to, spec)
        .with_context(|| format!("Cannot write {}", to.display()))?;
    let mut bytes = Vec::with_capacity(BLOCK * 2);
    let mut at = 0;
    for range in ranges {
        let start = (range.start * FRAME).clamp(at, total);
        let end = (range.end * FRAME).clamp(start, total);
        track.seek_relative(((start - at) * 2) as i64)?;
        at = start;
        while at < end {
            let now = (end - at).min(BLOCK);
            bytes.resize(now * 2, 0);
            track.read_exact(&mut bytes)?;
            let mut block = copy.get_i16_writer(now as u32);
            for sample in bytes.chunks_exact(2) {
                block.write_sample(i16::from_le_bytes([sample[0], sample[1]]));
            }
            block.flush()?;
            at += now;
        }
    }
    copy.finalize()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn levels_cover_the_track_in_20_ms_frames() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mic.wav");
        // 12.5 s: one second of loud audio, then silence.
        let mut samples = vec![0i16; 200_000];
        for (index, sample) in samples[..16_000].iter_mut().enumerate() {
            *sample = if index % 2 == 0 { 16_000 } else { -16_000 };
        }
        write(&path, &samples);

        let track = levels(&path).unwrap();
        assert_eq!(track.duration_ms, 12_500);
        assert_eq!(track.levels.len(), 625);
        assert!(track.levels[..50].iter().all(|level| *level > -10.0));
        assert!(track.levels[50..].iter().all(|level| *level < -100.0));
    }

    #[test]
    fn a_range_is_read_from_its_position() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("system.wav");
        let samples: Vec<i16> = (0..48_000).map(|index| (index / 16) as i16).collect();
        write(&path, &samples);

        let mut range = Vec::new();
        read_range(&path, 2_900, 9_000, &mut range)?;
        assert_eq!(range.len(), 1_600);
        let capacity = range.capacity();

        // A shorter piece in the same slot must not send the previous tail.
        read_range(&path, 1_000, 1_002, &mut range)?;
        assert_eq!(range.len(), 32);
        assert_eq!(range.capacity(), capacity);
        assert_eq!(range[0], to_f32(1_000));
        assert_eq!(range[31], to_f32(1_001));
        read_range(&path, 5_000, 6_000, &mut range)?;
        assert!(range.is_empty());
        assert!(read_range(&dir.path().join("missing.wav"), 0, 1, &mut range).is_err());
        Ok(())
    }

    /// Around the edges of the blocks a track is read in, against hound's own
    /// reading of the same file.
    #[test]
    fn blocks_give_the_samples_hound_reads() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("mic.wav");
        for count in [0, 1, FRAME, BLOCK - 1, BLOCK, BLOCK + 1, 2 * BLOCK + 777] {
            let written: Vec<i16> = (0..count).map(|i| (i * 7_919) as u16 as i16).collect();
            write(&path, &written);
            let expected: Vec<f32> = hound::WavReader::open(&path)?
                .into_samples::<i16>()
                .map(|sample| to_f32(sample.unwrap()))
                .collect();

            let mut read = Vec::new();
            read_range(&path, 0, u64::from(u32::MAX), &mut read)?;
            assert_eq!(read, expected, "{count} samples");
            let by_block: Vec<f32> = expected.chunks(BLOCK).flat_map(frame_levels).collect();
            assert_eq!(levels(&path)?.levels, by_block, "{count} samples");
        }
        Ok(())
    }

    #[test]
    fn a_truncated_track_does_not_turn_into_a_shorter_upload() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("mic.wav");
        write(&path, &[123; 16_000]);
        let file = std::fs::OpenOptions::new().write(true).open(&path)?;
        file.set_len(file.metadata()?.len() - 2)?;
        drop(file);

        let mut range = Vec::new();
        read_range(&path, 0, 500, &mut range)?;
        assert_eq!(range.len(), 8_000);
        assert!(read_range(&path, 500, 1_000, &mut range).is_err());
        assert!(levels(&path).is_err());
        Ok(())
    }
}
