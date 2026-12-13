use anyhow::{bail, Result};
use hound::{WavReader, WavSpec, WavWriter};
use log::debug;
use std::io::{Seek, Write};
use std::path::Path;

/// Read a WAV file and return normalised f32 samples.
pub fn read_wav_samples<P: AsRef<Path>>(file_path: P) -> Result<Vec<f32>> {
    let reader = WavReader::open(file_path.as_ref())?;
    let sample_count = reader.len() as usize;
    ensure_wav_sample_count_within_limit(sample_count)?;
    let samples = reader
        .into_samples::<i16>()
        .map(|s| s.map(|v| v as f32 / i16::MAX as f32))
        .collect::<Result<Vec<f32>, _>>()?;
    Ok(samples)
}

fn ensure_wav_sample_count_within_limit(sample_count: usize) -> Result<()> {
    if sample_count > crate::audio_toolkit::constants::MAX_RECORDING_SAMPLES {
        bail!(
            "WAV contains {sample_count} samples; the maximum is {}",
            crate::audio_toolkit::constants::MAX_RECORDING_SAMPLES
        );
    }
    Ok(())
}

/// Verify a WAV file by reading it back and checking the sample count.
pub fn verify_wav_file<P: AsRef<Path>>(file_path: P, expected_samples: usize) -> Result<()> {
    let reader = WavReader::open(file_path.as_ref())?;
    let actual_samples = reader.len() as usize;
    if actual_samples != expected_samples {
        anyhow::bail!(
            "WAV sample count mismatch: expected {}, got {}",
            expected_samples,
            actual_samples
        );
    }
    Ok(())
}

/// Write mono 16-bit PCM in blocks. Hound reuses its buffer, even for
/// the shorter final block. Each caller keeps its own clipping rule.
pub(crate) fn write_pcm16<W: Write + Seek>(
    writer: &mut WavWriter<W>,
    samples: &[f32],
    encode: impl Fn(f32) -> i16,
) -> hound::Result<()> {
    for block in samples.chunks(4096) {
        let mut pcm = writer.get_i16_writer(block.len() as u32);
        for &sample in block {
            pcm.write_sample(encode(sample));
        }
        pcm.flush()?;
    }
    Ok(())
}

/// Save audio samples as a WAV file.
pub fn save_wav_file<P: AsRef<Path>>(file_path: P, samples: &[f32]) -> Result<()> {
    let spec = WavSpec {
        channels: 1,
        sample_rate: 16000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };

    let mut writer = WavWriter::create(file_path.as_ref(), spec)?;

    write_pcm16(&mut writer, samples, |sample| {
        (sample * i16::MAX as f32) as i16
    })?;

    writer.finalize()?;
    debug!("Saved WAV file: {:?}", file_path.as_ref());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_wav_keeps_the_last_partial_block_and_saturates_out_of_range_samples() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("recording.wav");
        let mut samples = vec![0.5; 16_000];
        samples.extend([-2.0, -1.0, 0.0, 1.0, 2.0]);
        save_wav_file(&path, &samples).unwrap();
        let pcm = WavReader::open(path)
            .unwrap()
            .into_samples::<i16>()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert!(pcm[..16_000].iter().all(|&sample| sample == 16_383));
        assert_eq!(&pcm[16_000..], &[-32_768, -32_767, 0, 32_767, 32_767]);
    }

    #[test]
    fn validates_wav_sample_limit_before_collecting() {
        assert!(ensure_wav_sample_count_within_limit(
            crate::audio_toolkit::constants::MAX_RECORDING_SAMPLES
        )
        .is_ok());
        assert!(ensure_wav_sample_count_within_limit(
            crate::audio_toolkit::constants::MAX_RECORDING_SAMPLES + 1
        )
        .is_err());
    }
}
