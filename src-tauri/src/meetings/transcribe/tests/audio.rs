use super::*;

#[test]
fn retry_and_local_fallback_receive_the_same_audio() {
    struct Clip;
    impl ChunkSource for Clip {
        fn samples(&self, _: Track, _: u64, _: u64, samples: &mut Vec<f32>) -> anyhow::Result<()> {
            samples.clear();
            samples.extend([0.1, -0.5, 0.3, 0.0]);
            Ok(())
        }

        fn split(&self, _: Track, _: u64, _: u64) -> Option<u64> {
            None
        }
    }

    struct Attempts(Mutex<Vec<Vec<f32>>>);
    impl Transcriber for Attempts {
        fn transcribe<'a>(
            &'a self,
            samples: &'a [f32],
            _: Option<&'a str>,
            _: &'a ProcessingOperation,
        ) -> TranscribeFuture<'a> {
            Box::pin(async move {
                let mut calls = self.0.lock().unwrap();
                calls.push(samples.to_vec());
                match calls.len() {
                    1 => Err(TranscriptionError::new(FailureKind::Timeout, "retry")),
                    2 => Err(TranscriptionError::new(FailureKind::Rejected, "use local")),
                    _ => Ok("local".into()),
                }
            })
        }
    }

    let attempts = Arc::new(Attempts(Mutex::default()));
    let recorder = Arc::new(Recorder::default());
    let runner = Runner {
        transcriber: attempts.clone(),
        local: Some(attempts.clone()),
        on_device: false,
        source: Arc::new(Clip),
        observer: recorder.clone(),
        policy: quick_policy(),
        language: None,
        local_language: None,
    };
    let end = tauri::async_runtime::block_on(runner.run(jobs(1, 1_000), operation()));
    assert_eq!(end, RunEnd::Finished);
    assert_eq!(
        *attempts.0.lock().unwrap(),
        vec![vec![0.1, -0.5, 0.3, 0.0]; 3]
    );
    assert_eq!(
        recorder.finished.lock().unwrap()[0].1,
        Outcome::DoneLocally {
            text: "local".into(),
            codex: FailureKind::Rejected,
        }
    );
}
