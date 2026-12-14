use super::*;

// The marker is the commit point. Simulate a failed fetch and a crash
// after the new marker, before Windows releases a mapped Ultra file.
#[cfg(target_arch = "x86_64")]
#[test]
fn ultra_stays_available_until_nano_is_ready_and_cleanup_retries_on_restart() {
    if !manifest::uses_nano() {
        return;
    }
    let fixture = fixture();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("models");
    let ultra = path.join(manifest::ultra_folder());
    std::fs::create_dir_all(&ultra).unwrap();
    let marker = manifest::id(super::pinned::INTEL_13);
    std::fs::write(path.join(READY_MARKER), marker).unwrap();
    let host = Arc::new(FakeHost::default());
    tauri::async_runtime::block_on(async {
        let (base, _) = test_server::start(Arc::new(|_, _| Reply::NotFound)).await;
        let old = models(&path, &fixture, &base, &host);
        old.resume_on_launch(false);
        old.fetched().await;
        assert!(old.is_ready() && !old.status().cohere && ultra.is_dir());
        assert_eq!(asr_in_use(&path), Asr::LegacyUltra);
        // A crash before publication may leave an abandoned staging file.
        std::fs::write(path.join(".murmur-ready.0.0.tmp"), "incomplete").unwrap();
        let (base, _) = test_server::start(fixture.serving()).await;
        let retry = models(&path, &fixture, &base, &host);
        retry.resume_on_launch(false);
        retry.fetched().await;
        assert!(retry.status().cohere && !ultra.exists());
        std::fs::create_dir_all(&ultra).unwrap();
        let recovered = models_after_restart(&path, &fixture, &host);
        recovered.resume_on_launch(false);
        assert!(recovered.is_ready() && !ultra.exists());
    });
}

#[tokio::test(start_paused = true)]
async fn the_switch_waits_for_stream_and_final_pieces_without_blocking_a_new_reader() {
    let dir = tempfile::tempdir().unwrap();
    let fixture = fixture();
    let path = dir.path();
    let previous = write_ready_with_the_previous_model(&fixture, path);
    let models = models_after_restart(path, &fixture, &Arc::new(FakeHost::default()));
    let recording = models.try_pin_recognizer().unwrap();
    let operation = ProcessingOperation::new(OperationId(1));
    let publish = async {
        let _guard = models.wait_to_switch(&operation).await.unwrap();
        models.publish_ready().unwrap();
    };
    tokio::pin!(publish);
    assert!(tokio::time::timeout(Duration::from_secs(1), &mut publish)
        .await
        .is_err());
    let last_piece = models.pin_recognizer().await;
    drop(recording);
    assert!(tokio::time::timeout(Duration::from_secs(1), &mut publish)
        .await
        .is_err());
    assert_eq!(asr_in_use(path), Asr::Previous);
    assert!(previous.is_dir());
    drop(last_piece);
    publish.await;
    assert_eq!(asr_in_use(path), Asr::Current);
}

#[tokio::test(start_paused = true)]
async fn cancelling_a_waiting_upgrade_keeps_the_old_recognizer() {
    let dir = tempfile::tempdir().unwrap();
    let fixture = fixture();
    let path = dir.path();
    write_ready_with_the_previous_model(&fixture, path);
    let models = models_after_restart(path, &fixture, &Arc::new(FakeHost::default()));
    let _recording = models.pin_recognizer().await;
    let operation = ProcessingOperation::new(OperationId(1));
    let wait = models.wait_to_switch(&operation);
    tokio::pin!(wait);
    assert!(tokio::time::timeout(Duration::from_secs(1), &mut wait)
        .await
        .is_err());
    operation.cancel();
    assert!(matches!(wait.await, Err(Stopped::Cancelled)));
    assert_eq!(asr_in_use(path), Asr::Previous);
}
