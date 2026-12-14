use super::*;

fn recording_stage(deadline: Instant) -> Stage {
    recording_stage_started(
        deadline
            .checked_sub(MAX_RECORDING_DURATION)
            .unwrap_or(deadline),
        deadline,
    )
}

fn recording_stage_started(started_at: Instant, deadline: Instant) -> Stage {
    Stage::Recording(ActiveRecording {
        binding_id: "transcribe".to_string(),
        hotkey_string: "CLI".to_string(),
        started_at,
        deadline,
        limit_warned: false,
        cancel_confirm: None,
    })
}

fn processing_stage(id: u64, confirm_cancel: bool) -> Stage {
    Stage::Processing {
        operation: ProcessingOperation::new(OperationId(id)),
        confirm_cancel,
        cancel_confirm: None,
    }
}

fn pending_start(deadline: Instant) -> PendingStart {
    PendingStart {
        binding_id: "transcribe".to_string(),
        hotkey_string: "Option+Space".to_string(),
        deadline,
    }
}

#[test]
fn remote_cancel_after_toggle_returns_the_coordinator_to_idle() {
    let mut stage = recording_stage(Instant::now() + MAX_RECORDING_DURATION);
    let mut pending = Some(pending_start(Instant::now()));

    finish_cancel(&mut stage, &mut pending);

    assert!(matches!(stage, Stage::Idle));
    assert!(pending.is_none());
}

#[test]
fn processing_cancel_returns_to_idle_while_audio_is_still_stopping() {
    let mut stage = processing_stage(1, false);

    finish_cancel(&mut stage, &mut None);

    assert!(matches!(stage, Stage::Idle));
}

#[test]
fn late_cancel_waits_for_paste_release_before_admitting_another_recording() {
    let operation = ProcessingOperation::new(OperationId(1));
    assert!(operation.try_enter_paste().is_some());
    let stage = Stage::Processing {
        operation,
        confirm_cancel: false,
        cancel_confirm: None,
    };

    assert!(!request_cancel(&stage));
    assert!(matches!(stage, Stage::Processing { .. }));
}

#[test]
fn restore_is_ignored_unless_the_coordinator_is_idle() {
    let operation = ProcessingOperation::new(OperationId(1));
    assert!(operation.try_enter_paste().is_some());

    assert!(admits_restore(&Stage::Idle));
    assert!(!admits_restore(&recording_stage(Instant::now())));
    assert!(!admits_restore(&processing_stage(2, false)));
    assert!(!admits_restore(&Stage::Processing {
        operation,
        confirm_cancel: false,
        cancel_confirm: None,
    }));
}

/// `begin_shutdown` needs a live app, so this pins its calls instead: the
/// tray's Quit closes the cancelled-dictation slot before its cancel can
/// make a pipeline keep its audio.
#[test]
fn the_tray_quit_closes_the_cancelled_dictation_before_it_cancels() {
    let begin_shutdown = include_str!("../transcription_coordinator.rs")
        .split("pub fn begin_shutdown")
        .nth(1)
        .expect("the coordinator begins the shutdown");
    let close = begin_shutdown
        .find("recently_cancelled::close(&app)")
        .expect("the quit closes the cancelled dictation");
    let cancel = begin_shutdown
        .find("Command::Shutdown")
        .expect("the quit cancels the running dictation");
    assert!(close < cancel);
}

#[test]
fn quit_waits_for_a_fake_modifier_release_receipt() {
    let operation = ProcessingOperation::new(OperationId(1));
    assert!(operation.try_enter_paste().is_some());
    let stage = Stage::Processing {
        operation,
        confirm_cancel: false,
        cancel_confirm: None,
    };
    assert!(!request_cancel(&stage));

    let drain = Arc::new(ShutdownDrain::new());
    assert!(drain.begin());
    let waiting_drain = Arc::clone(&drain);
    let (tx, rx) = mpsc::channel();
    let waiter = thread::spawn(move || {
        tx.send(waiting_drain.wait_bounded(Duration::from_secs(5)))
            .unwrap();
    });

    assert!(matches!(
        rx.recv_timeout(Duration::from_millis(10)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    drain.finish();
    assert!(rx.recv().unwrap());
    waiter.join().unwrap();
}

#[test]
fn stale_completion_cannot_finish_a_later_operation() {
    let first = OperationId(1);
    let second = OperationId(2);
    let stage = processing_stage(second.0, false);

    assert!(!is_current_processing(&stage, first));
    assert!(is_current_processing(&stage, second));
}

#[test]
fn receiver_wakes_for_the_earliest_gesture_start_or_recording_deadline() {
    let now = Instant::now();
    let stage = recording_stage(now + Duration::from_secs(600));
    let waiting = Gesture::AwaitingSecondTap {
        deadline: now + Duration::from_millis(350),
    };
    assert_eq!(
        next_deadline(&stage, waiting, None),
        Some(now + Duration::from_millis(350))
    );
    let retry = pending_start(now + Duration::from_millis(25));
    assert_eq!(
        next_deadline(&stage, waiting, Some(&retry)),
        Some(now + Duration::from_millis(25))
    );
    assert_eq!(next_deadline(&Stage::Idle, Gesture::Idle, None), None);
}

#[test]
fn recording_warns_a_minute_before_the_cap_then_stops_at_it() {
    let now = Instant::now();
    let deadline = now + Duration::from_secs(600);
    let mut stage = recording_stage(deadline);
    let warn_at = deadline - LIMIT_WARNING_LEAD;

    assert_eq!(
        next_deadline(&stage, Gesture::HandsFree { key_down: false }, None),
        Some(warn_at)
    );
    assert!(!take_due_limit_warning(
        &mut stage,
        warn_at - Duration::from_millis(1)
    ));
    assert!(take_due_limit_warning(&mut stage, warn_at));
    assert!(
        !take_due_limit_warning(&mut stage, warn_at),
        "the warning is shown once"
    );
    assert_eq!(
        next_deadline(&stage, Gesture::HandsFree { key_down: false }, None),
        Some(deadline)
    );
    assert_eq!(
        take_due_limit_stop(&stage, deadline - Duration::from_millis(1)),
        None
    );
    assert_eq!(
        take_due_limit_stop(&stage, deadline),
        Some(("transcribe".to_string(), "CLI".to_string()))
    );
}

#[test]
fn deferred_start_waits_for_idle_and_never_creates_a_phantom_recording() {
    let now = Instant::now();
    let mut pending = Some(pending_start(now));

    // Cancellation can leave the coordinator Idle while audio is Stopping.
    // Retrying remains a request until the recorder admits it.
    assert_eq!(
        take_due_start(&Stage::Idle, &mut pending, now),
        Some(("transcribe".to_string(), "Option+Space".to_string()))
    );
    assert!(pending.is_none());

    let mut stale = Some(pending_start(now));
    assert_eq!(take_due_start(&recording_stage(now), &mut stale, now), None);
    assert!(stale.is_none());
}

#[test]
fn a_gesture_outlives_neither_its_recording_nor_its_queued_start() {
    let now = Instant::now();
    assert!(gesture_has_recording(&recording_stage(now), None));
    assert!(gesture_has_recording(
        &Stage::Idle,
        Some(&pending_start(now))
    ));
    assert!(!gesture_has_recording(&Stage::Idle, None));
    assert!(!gesture_has_recording(&processing_stage(1, false), None));
}

/// Feeds the queue through `next_step` the way `Worker::run` does, at a
/// fixed `now`, and returns the intents and the final gesture.
fn drain_at(rx: &Receiver<Command>, mut gesture: Gesture, now: Instant) -> (Vec<Intent>, Gesture) {
    let mut intents = Vec::new();
    loop {
        match next_step(rx, gesture, now) {
            Next::Command(Command::Key { key, at, .. }) => {
                let (next, intent) = gesture.on_key(key, at);
                gesture = next;
                intents.push(intent);
            }
            Next::GestureExpired(next) => {
                gesture = next;
                intents.push(Intent::Discard);
            }
            Next::Command(_) => unreachable!("only key commands are queued"),
            Next::Wait | Next::Closed => break,
        }
    }
    intents.retain(|intent| *intent != Intent::None);
    (intents, gesture)
}

fn key_at(key: Key, at: Instant) -> Command {
    Command::Key {
        binding_id: "transcribe".to_string(),
        hotkey_string: "Option+Space".to_string(),
        key,
        at,
    }
}

#[test]
fn a_double_tap_queued_behind_a_slow_microphone_locks_hands_free() {
    let t0 = Instant::now();
    let (tx, rx) = mpsc::channel();
    // The first press started a recording, and opening the microphone
    // held the coordinator until 600 ms while the rest of the double tap
    // queued up.
    for (key, at_ms) in [(Key::Release, 80), (Key::Press, 200), (Key::Release, 260)] {
        tx.send(key_at(key, t0 + Duration::from_millis(at_ms)))
            .unwrap();
    }

    let (intents, gesture) = drain_at(
        &rx,
        Gesture::Pressed { since: t0 },
        t0 + Duration::from_millis(600),
    );

    assert_eq!(intents, [Intent::LockHandsFree]);
    assert_eq!(gesture, Gesture::HandsFree { key_down: false });
}

#[test]
fn a_lone_tap_expires_only_once_the_queue_is_empty() {
    let t0 = Instant::now();
    let (tx, rx) = mpsc::channel();
    tx.send(key_at(Key::Release, t0 + Duration::from_millis(80)))
        .unwrap();

    let (intents, gesture) = drain_at(
        &rx,
        Gesture::Pressed { since: t0 },
        t0 + Duration::from_millis(600),
    );

    assert_eq!(intents, [Intent::Discard]);
    assert_eq!(gesture, Gesture::Idle);
}

#[test]
fn presses_closer_than_the_debounce_are_bounces() {
    let t0 = Instant::now();
    assert!(!is_bounce(None, t0));
    assert!(is_bounce(Some(t0), t0 + Duration::from_millis(29)));
    assert!(!is_bounce(Some(t0), t0 + DEBOUNCE));
}

#[test]
fn local_cancel_queues_once_without_waiting_for_the_coordinator() {
    let (tx, rx) = mpsc::channel();

    // `CancelAction` can call send_cancel from the coordinator thread
    // itself. An mpsc send adds one later command and never waits for that
    // thread to receive it, so there is neither recursive dispatch nor a
    // self-deadlock.
    assert!(queue_local_cancel(&tx).is_ok());
    assert!(matches!(rx.try_recv(), Ok(Command::Cancel)));
    assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)));
}

#[test]
fn raw_binding_shares_the_dictation_coordinator_and_active_recordings_ignore_the_other_shortcut() {
    assert!(is_transcribe_binding("transcribe"));
    assert!(is_transcribe_binding(crate::actions::RAW_BINDING_ID));
    assert!(!is_transcribe_binding("cancel"));

    let now = Instant::now();
    // Idle and Processing admit either dictation shortcut.
    assert!(accepts_key(&Stage::Idle, None, "transcribe"));
    assert!(accepts_key(
        &Stage::Idle,
        None,
        crate::actions::RAW_BINDING_ID
    ));
    let processing = processing_stage(1, false);
    assert!(accepts_key(&processing, None, "transcribe"));
    assert!(accepts_key(
        &processing,
        None,
        crate::actions::RAW_BINDING_ID
    ));

    // While standard recording (or its pending start) is active, raw key events are ignored.
    let standard = recording_stage(now + MAX_RECORDING_DURATION);
    assert!(accepts_key(&standard, None, "transcribe"));
    assert!(!accepts_key(
        &standard,
        None,
        crate::actions::RAW_BINDING_ID
    ));

    let pending = pending_start(now);
    assert!(accepts_key(&Stage::Idle, Some(&pending), "transcribe"));
    assert!(!accepts_key(
        &Stage::Idle,
        Some(&pending),
        crate::actions::RAW_BINDING_ID
    ));

    // While raw recording is active, standard key events are ignored.
    let raw_stage = Stage::Recording(ActiveRecording {
        binding_id: crate::actions::RAW_BINDING_ID.to_string(),
        hotkey_string: "Option+Shift+Space".to_string(),
        started_at: now,
        deadline: now + MAX_RECORDING_DURATION,
        limit_warned: false,
        cancel_confirm: None,
    });
    assert!(accepts_key(
        &raw_stage,
        None,
        crate::actions::RAW_BINDING_ID
    ));
    assert!(!accepts_key(&raw_stage, None, "transcribe"));
}

#[test]
fn short_recording_cancels_on_first_escape() {
    let t0 = Instant::now();
    let mut stage = recording_stage_started(t0, t0 + MAX_RECORDING_DURATION);

    assert_eq!(
        decide_cancel_shortcut(&mut stage, t0 + Duration::from_secs(5), true),
        CancelShortcutDecision::CancelNow
    );
    assert_eq!(
        decide_cancel_shortcut(
            &mut stage,
            t0 + LONG_CANCEL_THRESHOLD - Duration::from_millis(1),
            true
        ),
        CancelShortcutDecision::CancelNow
    );
    assert_eq!(cancel_confirm_deadline(&stage), None);
}

#[test]
fn long_recording_requires_two_escapes_within_confirmation_window() {
    let t0 = Instant::now();
    let mut stage = recording_stage_started(t0, t0 + MAX_RECORDING_DURATION);

    let first = t0 + Duration::from_secs(15);
    assert_eq!(
        decide_cancel_shortcut(&mut stage, first, true),
        CancelShortcutDecision::AskConfirm
    );
    let expires = first + CANCEL_CONFIRM_WINDOW;
    assert_eq!(cancel_confirm_deadline(&stage), Some(expires));
    assert_eq!(next_deadline(&stage, Gesture::Idle, None), Some(expires));

    // A key bounce right after arming does not confirm the cancel.
    assert_eq!(
        decide_cancel_shortcut(&mut stage, first + Duration::from_millis(10), true),
        CancelShortcutDecision::IgnoreBounce
    );
    assert_eq!(cancel_confirm_deadline(&stage), Some(expires));

    // A second press inside the confirmation window cancels immediately.
    assert_eq!(
        decide_cancel_shortcut(&mut stage, first + Duration::from_secs(1), true),
        CancelShortcutDecision::CancelNow
    );
    assert_eq!(cancel_confirm_deadline(&stage), None);
}

#[test]
fn expired_confirmation_clears_and_a_later_escape_asks_again() {
    let t0 = Instant::now();
    let mut stage = recording_stage_started(t0, t0 + MAX_RECORDING_DURATION);

    let first = t0 + LONG_CANCEL_THRESHOLD;
    assert_eq!(
        decide_cancel_shortcut(&mut stage, first, true),
        CancelShortcutDecision::AskConfirm
    );
    let expires = first + CANCEL_CONFIRM_WINDOW;

    assert!(!take_due_cancel_confirm_expiry(
        &mut stage,
        expires - Duration::from_millis(1)
    ));
    assert!(take_due_cancel_confirm_expiry(&mut stage, expires));
    assert!(!take_due_cancel_confirm_expiry(&mut stage, expires));
    assert_eq!(cancel_confirm_deadline(&stage), None);

    // Another Escape after expiry asks once again rather than cancelling.
    let later = expires + Duration::from_secs(2);
    assert_eq!(
        decide_cancel_shortcut(&mut stage, later, true),
        CancelShortcutDecision::AskConfirm
    );
    assert_eq!(
        cancel_confirm_deadline(&stage),
        Some(later + CANCEL_CONFIRM_WINDOW)
    );
}

#[test]
fn escape_after_window_elapsed_before_expiry_tick_asks_again() {
    let t0 = Instant::now();
    let mut stage = recording_stage_started(t0, t0 + MAX_RECORDING_DURATION);

    let first = t0 + Duration::from_secs(12);
    assert_eq!(
        decide_cancel_shortcut(&mut stage, first, true),
        CancelShortcutDecision::AskConfirm
    );
    let at_expiry = first + CANCEL_CONFIRM_WINDOW;
    assert_eq!(
        decide_cancel_shortcut(&mut stage, at_expiry, true),
        CancelShortcutDecision::AskConfirm
    );
    assert_eq!(
        cancel_confirm_deadline(&stage),
        Some(at_expiry + CANCEL_CONFIRM_WINDOW)
    );
}

#[test]
fn disabled_overlay_cancels_long_dictation_immediately() {
    let t0 = Instant::now();
    let mut stage = recording_stage_started(t0, t0 + MAX_RECORDING_DURATION);

    assert_eq!(
        decide_cancel_shortcut(&mut stage, t0 + Duration::from_secs(15), false),
        CancelShortcutDecision::CancelNow
    );
    assert_eq!(cancel_confirm_deadline(&stage), None);
}

#[test]
fn processing_stage_confirms_only_for_long_dictations() {
    let t0 = Instant::now();
    let mut short = processing_stage(1, false);
    assert_eq!(
        decide_cancel_shortcut(&mut short, t0, true),
        CancelShortcutDecision::CancelNow
    );

    let mut long = processing_stage(2, true);
    assert_eq!(
        decide_cancel_shortcut(&mut long, t0, true),
        CancelShortcutDecision::AskConfirm
    );
    assert_eq!(
        decide_cancel_shortcut(&mut long, t0 + Duration::from_millis(500), true),
        CancelShortcutDecision::CancelNow
    );
}

#[test]
fn cancel_shortcut_queues_distinct_command_from_direct_cancel() {
    let (tx, rx) = mpsc::channel();
    let now = Instant::now();
    assert!(queue_cancel_shortcut(&tx, now).is_ok());
    assert!(matches!(rx.try_recv(), Ok(Command::CancelShortcut { at }) if at == now));
}

#[test]
fn history_picker_is_one_idle_only_processing_operation() {
    let pick = ProcessingOperation::new(OperationId(91));
    let mut recording = recording_stage(Instant::now());
    assert!(!begin_history_pick(&mut recording, pick.clone()));
    assert!(matches!(recording, Stage::Recording(_)));
    let mut stage = Stage::Idle;
    assert!(begin_history_pick(&mut stage, pick.clone()));
    assert!(is_current_processing(&stage, pick.id()));
    assert!(!begin_history_pick(
        &mut stage,
        ProcessingOperation::new(OperationId(92))
    ));
    let permit = pick.try_enter_paste().unwrap();
    assert!(!request_cancel(&stage));
    drop(permit);
}
