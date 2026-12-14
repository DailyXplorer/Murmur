use super::*;

#[test]
fn a_lost_session_stops_every_piece_not_yet_sent() {
    let dir_token = Arc::new(Mutex::new(None::<PathBuf>));
    let auth = Arc::clone(&dir_token);
    let server = serve(Box::new(move |number, _| {
        // Another Codex client refreshed the token: the one-time 401
        // recovery picks it up without the network, and fails again.
        if let Some(dir) = auth.lock().unwrap().as_ref() {
            auth_file(dir, &format!("token-{}", number + 1));
        }
        (401, r#"{"detail":"expired"}"#.into())
    }));
    let dir = tempfile::tempdir().unwrap();
    auth_file(dir.path(), "token-0");
    *dir_token.lock().unwrap() = Some(dir.path().to_path_buf());
    let recorder = Arc::new(Recorder::default());
    let runner = Runner {
        transcriber: Arc::new(CodexTranscriber {
            url: server.url.clone(),
            auth_path: Some(dir.path().join("auth.json")),
        }),
        local: None,
        on_device: false,
        source: Arc::new(Silence),
        observer: Arc::clone(&recorder) as Arc<dyn RunObserver>,
        policy: quick_policy(),
        language: None,
        local_language: None,
    };
    let end = tauri::async_runtime::block_on(runner.run(jobs(9, 1_000), operation()));

    assert_eq!(end, RunEnd::SignedOut);
    let finished = recorder.finished.lock().unwrap();
    assert!(finished.len() <= MAX_PARALLEL, "{finished:?}");
    assert!(finished
        .iter()
        .all(|(_, outcome)| *outcome == Outcome::Failed(FailureKind::SessionExpired)));
    assert!(server.requests.lock().unwrap().len() <= 2 * MAX_PARALLEL);
}

#[test]
fn a_refreshed_session_is_used_after_one_unauthorized_answer() {
    let dir = tempfile::tempdir().unwrap();
    let auth_dir = dir.path().to_path_buf();
    let server = serve(Box::new(move |_, request| {
        if request.token == "token-0" {
            auth_file(&auth_dir, "token-1");
            (401, r#"{"detail":"expired"}"#.into())
        } else {
            ok("Rebonjour.")
        }
    }));
    auth_file(dir.path(), "token-0");
    let recorder = Arc::new(Recorder::default());
    let runner = Runner {
        transcriber: Arc::new(CodexTranscriber {
            url: server.url.clone(),
            auth_path: Some(dir.path().join("auth.json")),
        }),
        local: None,
        on_device: false,
        source: Arc::new(Silence),
        observer: Arc::clone(&recorder) as Arc<dyn RunObserver>,
        policy: quick_policy(),
        language: None,
        local_language: None,
    };
    let end = tauri::async_runtime::block_on(runner.run(jobs(1, 1_000), operation()));
    assert_eq!(end, RunEnd::Finished);
    assert_eq!(
        recorder.finished.lock().unwrap()[0].1,
        Outcome::Done("Rebonjour.".into())
    );
    let tokens: Vec<String> = server
        .requests
        .lock()
        .unwrap()
        .iter()
        .map(|request| request.token.clone())
        .collect();
    assert_eq!(tokens, ["token-0", "token-1"]);
}
