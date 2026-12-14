//! Build as a temporary example of the pinned Murmur crate on x86_64.
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
use transcribe_cpp::{Backend, Model, ModelOptions, RunOptions, TimestampKind, TranscriptStyle};

fn main() -> anyhow::Result<()> {
    #[cfg(target_os = "windows")]
    transcribe_cpp::init_backends_default()?;
    let path = std::env::args().nth(1).expect("path to GGUF");
    let ultra = std::env::args().nth(2).as_deref() == Some("ultra");
    let model = Model::load_with(
        path,
        &ModelOptions {
            backend: Backend::Cpu,
            no_mmap: false,
            device: None,
            metadata_only: false,
        },
    )?;
    let mut session = model.session()?;
    println!("{}", json!({"type":"ready"}));
    io::stdout().flush()?;
    for line in io::stdin().lock().lines() {
        let request: Value = serde_json::from_str(&line?)?;
        let mut reader = hound::WavReader::open(request["wav"].as_str().unwrap())?;
        assert_eq!(
            (reader.spec().channels, reader.spec().sample_rate),
            (1, 16_000)
        );
        let pcm = reader
            .samples::<i16>()
            .map(|v| v.map(|x| f32::from(x) / 32768.0))
            .collect::<Result<Vec<_>, _>>()?;
        let mut options = RunOptions::default();
        // Keep the actual CPU baseline. Ultra takes neither language nor
        // timestamps for dictation. Both engines time the meeting words.
        if !ultra {
            options.language = request["language"].as_str().map(Into::into);
            options.transcript_style = if request["clean"] == true {
                TranscriptStyle::Clean
            } else {
                TranscriptStyle::Verbatim
            };
        }
        if !ultra || request["meeting"] == true {
            options.timestamps = TimestampKind::Word;
        }
        let result = session.run(&pcm, &options)?;
        let words: Vec<_> = result.words.into_iter().map(|w|
            json!({"w": w.text, "s": w.t0_ms as f64 / 1000.0, "e": w.t1_ms as f64 / 1000.0})
        ).collect();
        println!(
            "{}",
            json!({"id":request["id"], "text":result.text, "words":words})
        );
        io::stdout().flush()?;
    }
    Ok(())
}
