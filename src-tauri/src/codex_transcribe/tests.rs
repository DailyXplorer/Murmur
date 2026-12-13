use super::*;
use crate::{OperationId, ProcessingOperation};
use std::io::Read;
use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

#[test]
fn parse_json_text_field() {
    assert_eq!(
        parse_transcript(r#"{"text":"Bonjour"}"#).unwrap(),
        "Bonjour"
    );
}

#[test]
fn parse_json_transcript_field() {
    assert_eq!(
        parse_transcript(r#"{"transcript":"Hello"}"#).unwrap(),
        "Hello"
    );
}

#[test]
fn parse_plain_text_response() {
    assert_eq!(
        parse_transcript("  Bonjour le monde  ").unwrap(),
        "Bonjour le monde"
    );
}

#[test]
fn reject_json_without_transcript() {
    assert!(parse_transcript(r#"{"status":"ok"}"#).is_err());
}

#[test]
fn normalizes_regional_language_for_request() {
    assert_eq!(api_language("fr-FR"), "fr");
    assert_eq!(api_language("zh-Hant"), "zh");
}

#[test]
fn encode_wav_has_header_and_samples() {
    let mut samples = vec![0.5; 16_000];
    samples.extend([-2.0, -1.0, 0.0, 1.0, 2.0]);
    let wav = pcm_f32_to_wav_bytes(&samples).unwrap();
    assert_eq!(wav.len(), upload_size_for_samples(samples.len()));
    assert_eq!(&wav[0..4], b"RIFF");
    assert_eq!(&wav[8..12], b"WAVE");
    let pcm = hound::WavReader::new(Cursor::new(wav))
        .unwrap()
        .into_samples::<i16>()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    // Uploads clip before scaling, so a negative peak stops at -32_767.
    assert!(pcm[..16_000].iter().all(|&sample| sample == 16_383));
    assert_eq!(&pcm[16_000..], &[-32_767, -32_767, 0, 32_767, 32_767]);
}

#[test]
fn timeout_scales_with_upload_size() {
    assert_eq!(request_timeout(100_000, 1), Duration::from_secs(61));
    let fifteen_minutes = upload_size_for_samples(15 * 60 * SAMPLE_RATE as usize);
    assert_eq!(
        request_timeout(fifteen_minutes, 1),
        Duration::from_secs(499)
    );
}

#[test]
fn parallel_uploads_each_get_their_share_of_the_uplink() {
    let five_minutes = upload_size_for_samples(5 * 60 * SAMPLE_RATE as usize);
    let alone = request_timeout(five_minutes, 1);
    let shared = request_timeout(five_minutes, 3);
    assert_eq!(alone, Duration::from_secs(206));
    // Three at once on the same uplink take three times as long to send.
    assert_eq!(shared, Duration::from_secs(499));
    assert_eq!(request_timeout(five_minutes, 0), alone);
}

/// A dictation sent while meeting pieces upload shares the uplink with
/// them, so its timeout counts them.
#[test]
fn an_upload_counts_the_uploads_already_in_flight() {
    let meeting_pieces: Vec<Upload> = (0..3).map(|_| Upload::begin()).collect();
    let dictation = Upload::begin();
    // Other tests may be uploading too.
    assert!(dictation.sharing >= 4, "{}", dictation.sharing);
    drop(meeting_pieces);
}

#[test]
fn soft_limit_is_reached_after_about_thirteen_minutes() {
    let samples_per_minute = 60 * SAMPLE_RATE as usize;
    assert!(upload_size_for_samples(13 * samples_per_minute) < UPLOAD_SOFT_LIMIT_BYTES);
    assert!(upload_size_for_samples(14 * samples_per_minute) > UPLOAD_SOFT_LIMIT_BYTES);
}

fn reply_once(status_line: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    thread::spawn(move || {
        use std::io::Write;
        let (mut peer, _) = listener.accept().unwrap();
        let mut buffer = [0_u8; 8192];
        let _ = peer.read(&mut buffer);
        let body = r#"{"detail":"nope"}"#;
        let _ = write!(
            peer,
            "HTTP/1.1 {status_line}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
    });
    endpoint
}

fn failure_kind_for(status_line: &'static str) -> FailureKind {
    let endpoint = reply_once(status_line);
    let session = Session {
        access_token: "test-token".to_string(),
        account_id: None,
    };
    let operation = ProcessingOperation::new(OperationId(3));
    match tauri::async_runtime::block_on(transcribe_with_session_at(
        &endpoint,
        &session,
        RequestIdentity::Codex,
        Bytes::from_static(b"wav"),
        None,
        request_timeout(3, 1),
        &operation,
    )) {
        Err(RequestError::Failed(error)) => error.kind,
        _ => panic!("{status_line} must fail"),
    }
}

#[test]
fn http_failures_are_classified() {
    assert_eq!(
        failure_kind_for("401 Unauthorized"),
        FailureKind::SessionExpired
    );
    assert_eq!(
        failure_kind_for("429 Too Many Requests"),
        FailureKind::RateLimited
    );
    assert_eq!(
        failure_kind_for("502 Bad Gateway"),
        FailureKind::ServerError
    );
    assert_eq!(
        failure_kind_for("413 Payload Too Large"),
        FailureKind::TooLarge
    );
}

const CODEX_QUOTA_SPENT: (&str, &str) = (
    "429 Too Many Requests",
    r#"{"detail":"Codex dictation usage limit reached"}"#,
);
const CHATGPT_QUOTA_SPENT: (&str, &str) = (
    "429 Too Many Requests",
    r#"{"detail":"Dictation usage limit reached"}"#,
);
const TRANSCRIBED: (&str, &str) = ("200 OK", r#"{"text":"Hello"}"#);
const DICTATION: &[f32] = &[0.2, -0.5, 0.0, 0.8, -1.0, 1.0];

/// Answers one connection per reply, in order, and sends back each
/// request's head, lowercased.
fn serve(replies: &'static [(&'static str, &'static str)]) -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let (heads_tx, heads_rx) = mpsc::channel();
    thread::spawn(move || {
        use std::io::Write;
        for (status_line, body) in replies {
            let (mut peer, _) = listener.accept().unwrap();
            heads_tx.send(read_request_head(&mut peer)).unwrap();
            let _ = write!(
                peer,
                "HTTP/1.1 {status_line}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (endpoint, heads_rx)
}

fn read_request_head(peer: &mut std::net::TcpStream) -> String {
    let mut request = Vec::new();
    let mut buffer = [0_u8; 4096];
    loop {
        let read = peer.read(&mut buffer).unwrap();
        request.extend_from_slice(&buffer[..read]);
        let text = String::from_utf8_lossy(&request).to_ascii_lowercase();
        let Some(end) = text.find("\r\n\r\n") else {
            assert!(read > 0, "request ended before its head");
            continue;
        };
        let head = &text[..end];
        let body_length = head
            .lines()
            .find_map(|line| line.strip_prefix("content-length:"))
            .and_then(|length| length.trim().parse::<usize>().ok())
            .expect("multipart uploads must still have a known length");
        if request.len() >= end + 4 + body_length {
            // The multipart boundary can change on a retry. The complete
            // WAV, including its header, must reach every attempt intact.
            let body = &request[end + 4..];
            assert_eq!(body.len(), body_length);
            let wav = pcm_f32_to_wav_bytes(DICTATION).unwrap();
            assert!(body.windows(wav.len()).any(|part| part == wav));
            return head.to_string();
        }
        assert!(read > 0, "truncated multipart body");
    }
}

fn signed_in(directory: &Path) -> std::path::PathBuf {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
    let token = format!(
        "header.{}.signature",
        URL_SAFE_NO_PAD.encode(
            serde_json::json!({"exp": jiff::Timestamp::now().as_second() + 3600}).to_string()
        )
    );
    let path = directory.join("auth.json");
    std::fs::write(
        &path,
        serde_json::json!({"tokens": {"access_token": token, "refresh_token": "rt"}}).to_string(),
    )
    .unwrap();
    path
}

fn quota() -> DictationQuota {
    DictationQuota {
        codex_spent_at: Mutex::new(None),
    }
}

fn codex_quota_spent_at(at: SystemTime) -> DictationQuota {
    let quota = quota();
    assert!(quota.codex_spent(at));
    quota
}

fn dictate(endpoint: &str, auth_path: &Path, quota: &DictationQuota) -> Result<String> {
    let operation = ProcessingOperation::new(OperationId(9));
    tauri::async_runtime::block_on(transcribe_with_quota(
        endpoint,
        Some(auth_path),
        DICTATION,
        None,
        1,
        &operation,
        quota,
    ))
}

fn sent_as_codex(head: &str) -> bool {
    head.contains("\r\noriginator: codex desktop") && head.contains("\r\noai-product-sku: codex")
}

fn sent_as_chatgpt(head: &str) -> bool {
    head.contains("\r\nauthorization: bearer ")
        && !head.contains("\r\noriginator:")
        && !head.contains("\r\noai-product-sku:")
}

#[test]
fn spent_codex_dictation_quota_resends_on_the_chatgpt_quota() {
    let directory = tempfile::tempdir().unwrap();
    let auth_path = signed_in(directory.path());
    let (endpoint, heads) = serve(&[CODEX_QUOTA_SPENT, TRANSCRIBED]);
    let quota = quota();

    assert_eq!(dictate(&endpoint, &auth_path, &quota).unwrap(), "Hello");
    let heads: Vec<String> = heads.try_iter().collect();
    assert_eq!(heads.len(), 2);
    assert!(sent_as_codex(&heads[0]), "first try as Codex: {}", heads[0]);
    assert!(
        sent_as_chatgpt(&heads[1]),
        "resent as ChatGPT: {}",
        heads[1]
    );

    let (endpoint, heads) = serve(&[TRANSCRIBED]);
    assert_eq!(dictate(&endpoint, &auth_path, &quota).unwrap(), "Hello");
    let head = heads.recv().unwrap();
    assert!(sent_as_chatgpt(&head), "next dictation skips Codex: {head}");
}

#[test]
fn other_rate_limits_keep_the_codex_identity() {
    let directory = tempfile::tempdir().unwrap();
    let auth_path = signed_in(directory.path());
    let (endpoint, heads) = serve(&[("429 Too Many Requests", r#"{"detail":"nope"}"#)]);

    let error = dictate(&endpoint, &auth_path, &quota()).unwrap_err();
    assert_eq!(
        TranscriptionError::kind_of(&error),
        FailureKind::RateLimited
    );
    let heads: Vec<String> = heads.try_iter().collect();
    assert_eq!(heads.len(), 1);
    assert!(sent_as_codex(&heads[0]), "{}", heads[0]);
}

#[test]
fn a_remembered_codex_quota_goes_straight_to_chatgpt_until_it_ends() {
    let directory = tempfile::tempdir().unwrap();
    let auth_path = signed_in(directory.path());

    let (endpoint, heads) = serve(&[TRANSCRIBED]);
    let spent = codex_quota_spent_at(SystemTime::now());
    assert_eq!(dictate(&endpoint, &auth_path, &spent).unwrap(), "Hello");
    let head = heads.recv().unwrap();
    assert!(sent_as_chatgpt(&head), "{head}");

    let (endpoint, heads) = serve(&[TRANSCRIBED]);
    let ended = codex_quota_spent_at(SystemTime::now() - CODEX_QUOTA_BACKOFF);
    assert_eq!(dictate(&endpoint, &auth_path, &ended).unwrap(), "Hello");
    let head = heads.recv().unwrap();
    assert!(sent_as_codex(&head), "{head}");
}

#[test]
fn the_codex_quota_is_skipped_for_one_backoff() {
    let quota = quota();
    let start = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
    assert!(quota.codex_spent(start));
    // A parallel upload hitting the same quota does not restart the window.
    assert!(!quota.codex_spent(start + Duration::from_secs(1)));
    // Windows clocks count in 100 ns steps: a nanosecond earlier is
    // the same instant there.
    let last = start + CODEX_QUOTA_BACKOFF - Duration::from_micros(1);
    assert_eq!(quota.identity(last), RequestIdentity::ChatGpt);
    assert_eq!(
        quota.identity(start + CODEX_QUOTA_BACKOFF),
        RequestIdentity::Codex
    );
}

#[test]
fn a_clock_set_back_ends_the_codex_quota_window() {
    let start = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
    let quota = codex_quota_spent_at(start);
    let set_back = start - Duration::from_secs(1);
    assert_eq!(quota.identity(set_back), RequestIdentity::Codex);
    assert!(quota.codex_spent(set_back), "a new window opens");
    assert_eq!(quota.identity(set_back), RequestIdentity::ChatGpt);
}

#[test]
fn only_a_dictation_usage_limit_429_is_a_spent_quota() {
    let codex = CODEX_QUOTA_SPENT.1;
    assert!(is_dictation_quota_spent(429, codex));
    assert!(is_dictation_quota_spent(
        429,
        r#"{"detail":"DICTATION USAGE LIMIT reached"}"#
    ));
    assert!(!is_dictation_quota_spent(403, codex));
    assert!(!is_dictation_quota_spent(429, r#"{"detail":"nope"}"#));
    assert!(!is_dictation_quota_spent(429, "dictation usage limit"));
}

#[test]
fn both_dictation_quotas_spent_is_rate_limited() {
    let directory = tempfile::tempdir().unwrap();
    let auth_path = signed_in(directory.path());
    let (endpoint, heads) = serve(&[CODEX_QUOTA_SPENT, CHATGPT_QUOTA_SPENT]);

    let error = dictate(&endpoint, &auth_path, &quota()).unwrap_err();
    assert_eq!(
        TranscriptionError::kind_of(&error),
        FailureKind::RateLimited
    );
    assert!(error.to_string().contains("Dictation usage limit reached"));
    let heads: Vec<String> = heads.try_iter().collect();
    assert_eq!(heads.len(), 2);
    assert!(sent_as_chatgpt(&heads[1]), "{}", heads[1]);
}

#[test]
fn a_spent_chatgpt_quota_goes_back_to_codex() {
    let directory = tempfile::tempdir().unwrap();
    let auth_path = signed_in(directory.path());
    let (endpoint, heads) = serve(&[CHATGPT_QUOTA_SPENT, TRANSCRIBED]);
    let quota = codex_quota_spent_at(SystemTime::now());

    assert_eq!(dictate(&endpoint, &auth_path, &quota).unwrap(), "Hello");
    let heads: Vec<String> = heads.try_iter().collect();
    assert_eq!(heads.len(), 2);
    assert!(sent_as_chatgpt(&heads[0]), "{}", heads[0]);
    assert!(sent_as_codex(&heads[1]), "resent as Codex: {}", heads[1]);

    let (endpoint, heads) = serve(&[TRANSCRIBED]);
    assert_eq!(dictate(&endpoint, &auth_path, &quota).unwrap(), "Hello");
    let head = heads.recv().unwrap();
    assert!(sent_as_codex(&head), "the window is cleared: {head}");
}

#[test]
fn both_quotas_spent_from_chatgpt_reopens_the_window() {
    let directory = tempfile::tempdir().unwrap();
    let auth_path = signed_in(directory.path());
    let (endpoint, heads) = serve(&[CHATGPT_QUOTA_SPENT, CODEX_QUOTA_SPENT]);
    let quota = codex_quota_spent_at(SystemTime::now());

    let error = dictate(&endpoint, &auth_path, &quota).unwrap_err();
    assert_eq!(
        TranscriptionError::kind_of(&error),
        FailureKind::RateLimited
    );
    let heads: Vec<String> = heads.try_iter().collect();
    assert_eq!(heads.len(), 2);
    assert!(sent_as_codex(&heads[1]), "{}", heads[1]);

    let (endpoint, heads) = serve(&[TRANSCRIBED]);
    assert_eq!(dictate(&endpoint, &auth_path, &quota).unwrap(), "Hello");
    let head = heads.recv().unwrap();
    assert!(sent_as_chatgpt(&head), "the window is open again: {head}");
}

#[test]
fn unreachable_service_is_a_network_failure() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let session = Session {
        access_token: "test-token".to_string(),
        account_id: None,
    };
    let operation = ProcessingOperation::new(OperationId(4));
    match tauri::async_runtime::block_on(transcribe_with_session_at(
        &endpoint,
        &session,
        RequestIdentity::Codex,
        Bytes::from_static(b"wav"),
        None,
        request_timeout(3, 1),
        &operation,
    )) {
        Err(RequestError::Failed(error)) => assert_eq!(error.kind, FailureKind::Network),
        _ => panic!("a closed port must fail"),
    }
}

#[test]
fn cancellation_closes_a_stalled_codex_http_peer() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let (accepted_tx, accepted_rx) = mpsc::channel();
    let (closed_tx, closed_rx) = mpsc::channel();
    let server = thread::spawn(move || {
        let (mut peer, _) = listener.accept().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut buffer = [0_u8; 4096];
        let _ = peer.read(&mut buffer);
        accepted_tx.send(()).unwrap();
        loop {
            match peer.read(&mut buffer) {
                Ok(0) => {
                    closed_tx.send(true).unwrap();
                    return;
                }
                Ok(_) => {}
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                    ) =>
                {
                    closed_tx.send(false).unwrap();
                    return;
                }
                Err(error) => panic!("stalled peer read failed: {error}"),
            }
        }
    });

    let operation = ProcessingOperation::new(OperationId(7));
    let session = Session {
        access_token: "test-token".to_string(),
        account_id: None,
    };
    let request_operation = operation.clone();
    let request = tauri::async_runtime::spawn(async move {
        transcribe_with_session_at(
            &endpoint,
            &session,
            RequestIdentity::Codex,
            Bytes::from_static(b"test wav"),
            None,
            request_timeout(8, 1),
            &request_operation,
        )
        .await
    });

    accepted_rx.recv_timeout(Duration::from_secs(1)).unwrap();
    assert!(operation.cancel());
    let result = tauri::async_runtime::block_on(request).unwrap();
    assert!(matches!(result, Err(RequestError::Cancelled)));
    assert!(closed_rx.recv_timeout(Duration::from_secs(1)).unwrap());
    server.join().unwrap();
}

#[test]
fn cancellation_stops_waiting_for_a_token_refresh() {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("auth.json");
    // Expires within the refresh window: the request refreshes first.
    let expiring = format!(
        "header.{}.signature",
        URL_SAFE_NO_PAD.encode(
            serde_json::json!({"exp": jiff::Timestamp::now().as_second() + 60}).to_string()
        )
    );
    let auth = |access_token: &str| {
        serde_json::json!({"tokens": {"access_token": access_token, "refresh_token": "rt"}})
            .to_string()
    };
    std::fs::write(&path, auth(&expiring)).unwrap();
    let operation = ProcessingOperation::new(OperationId(8));
    let request_operation = operation.clone();
    let request_path = path.clone();

    tauri::async_runtime::block_on(async {
        // Another refresh is under way.
        let other_refresh = codex_auth::REFRESH_LOCK.lock().await;
        let request = tauri::async_runtime::spawn(async move {
            transcribe_at(
                "http://127.0.0.1:9",
                Some(&request_path),
                &[0.1; 160],
                None,
                1,
                &request_operation,
            )
            .await
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(operation.cancel());
        let result = tokio::time::timeout(Duration::from_secs(1), request)
            .await
            .expect("a cancel must not wait for the refresh")
            .unwrap();
        assert!(result.unwrap_err().to_string().contains("cancelled"));
        // The other refresh saved new tokens, so the queued one ends offline.
        std::fs::write(&path, auth("fresh")).unwrap();
        drop(other_refresh);
    });
    assert!(codex_auth::wait_for_refreshes(Duration::from_secs(5)));
}

#[test]
#[ignore]
fn live_codex_session_transcribes() {
    let sample_rate = SAMPLE_RATE as f32;
    let samples: Vec<f32> = (0..SAMPLE_RATE)
        .map(|i| {
            let t = i as f32 / sample_rate;
            (2.0 * std::f32::consts::PI * 440.0 * t).sin() * 0.2
        })
        .collect();
    let operation = ProcessingOperation::new(OperationId(1));
    let result = tauri::async_runtime::block_on(transcribe(&samples, Some("fr"), &operation));
    assert!(
        result.is_ok(),
        "Codex transcription failed: {:?}",
        result.err()
    );
}
