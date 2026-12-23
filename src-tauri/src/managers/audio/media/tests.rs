use super::*;
use std::cell::RefCell;

struct FakeBackend {
    playing: bool,
    /// The default output: its name and its volume.
    output: RefCell<String>,
    volume: RefCell<Option<f32>>,
    /// An output that is no longer the default one, `None` once unplugged.
    former: RefCell<Option<(String, f32)>>,
    events: RefCell<Vec<String>>,
}

impl FakeBackend {
    fn new(playing: bool, volume: Option<f32>) -> Self {
        Self {
            playing,
            output: RefCell::new("speakers".into()),
            volume: RefCell::new(volume),
            former: RefCell::new(None),
            events: RefCell::new(Vec::new()),
        }
    }

    fn events(&self) -> Vec<String> {
        self.events.borrow().clone()
    }

    /// Another output becomes the default one.
    fn switch_output(&self, name: &str, volume: f32) {
        let former = self.output.replace(name.into());
        let former_volume = self.volume.replace(Some(volume)).unwrap();
        self.former.replace(Some((former, former_volume)));
    }
}

impl MediaBackend for FakeBackend {
    fn pause_if_playing(&self) -> Option<PausedMedia> {
        self.events.borrow_mut().push("probe".into());
        if !self.playing {
            return None;
        }
        self.events.borrow_mut().push("pause".into());
        Some(PausedMedia {
            #[cfg(target_os = "macos")]
            probe: PlaybackProbe::NowPlaying,
            #[cfg(target_os = "macos")]
            paused_at: std::time::Instant::now(),
        })
    }

    fn resume(&self, _paused: &PausedMedia) {
        self.events.borrow_mut().push("resume".into());
    }

    fn default_output(&self) -> Option<String> {
        Some(self.output.borrow().clone())
    }

    fn read_volume(&self, output: Option<&str>) -> Option<f32> {
        if output.is_none_or(|name| name == *self.output.borrow()) {
            return *self.volume.borrow();
        }
        self.former.borrow().as_ref().map(|(_, volume)| *volume)
    }

    fn set_volume(&self, output: Option<&str>, volume: f32) -> bool {
        if output.is_none_or(|name| name == *self.output.borrow()) {
            *self.volume.borrow_mut() = Some(volume);
        } else if let Some((_, former)) = self.former.borrow_mut().as_mut() {
            *former = volume;
        } else {
            return false;
        }
        self.events
            .borrow_mut()
            .push(format!("set_volume({volume:.2})"));
        true
    }
}

#[test]
fn off_mode_never_touches_media() {
    let backend = FakeBackend::new(true, Some(0.8));
    let mut state = MediaState::default();

    state.engage(true, 1, MediaBehavior::Off, false, &backend);
    state.release(&backend);

    assert!(backend.events().is_empty());
}

#[test]
fn pause_mode_pauses_playing_media_and_resumes_after_release() {
    let backend = FakeBackend::new(true, Some(0.8));
    let mut state = MediaState::default();

    state.engage(true, 1, MediaBehavior::Pause, false, &backend);
    state.release_if_owner(1, &backend);
    // Releasing twice is idempotent.
    state.release_if_owner(1, &backend);

    assert_eq!(backend.events(), ["probe", "pause", "resume"]);
}

#[test]
fn pause_mode_does_not_resume_media_that_was_already_paused() {
    let backend = FakeBackend::new(false, Some(0.8));
    let mut state = MediaState::default();

    state.engage(true, 1, MediaBehavior::Pause, false, &backend);
    state.release_if_owner(1, &backend);

    assert_eq!(backend.events(), ["probe"]);
}

#[test]
fn meeting_recording_suppresses_pause_and_volume_lowering() {
    let backend = FakeBackend::new(true, Some(0.8));
    let mut state = MediaState::default();

    state.engage(true, 1, MediaBehavior::Pause, true, &backend);
    state.engage(true, 2, MediaBehavior::LowerVolume, true, &backend);
    state.release(&backend);

    assert!(backend.events().is_empty());
}

#[test]
fn stale_readiness_cannot_engage_after_cancel() {
    let backend = FakeBackend::new(true, Some(0.8));
    let mut state = MediaState::default();

    state.release(&backend);
    state.engage(false, 1, MediaBehavior::Pause, false, &backend);
    state.engage(false, 1, MediaBehavior::LowerVolume, false, &backend);

    assert!(backend.events().is_empty());
}

#[test]
fn late_release_from_cancelled_dictation_does_not_release_newer_dictation() {
    let backend = FakeBackend::new(true, Some(0.8));
    let mut state = MediaState::default();

    // Dictation 1 paused media, then cancel released it and dictation 2 started.
    state.engage(true, 1, MediaBehavior::Pause, false, &backend);
    state.release(&backend);
    state.engage(true, 2, MediaBehavior::Pause, false, &backend);

    // Late FinishGuard from dictation 1 must be a no-op.
    state.release_if_owner(1, &backend);
    assert_eq!(
        backend.events(),
        ["probe", "pause", "resume", "probe", "pause"]
    );

    // Dictation 2's own release resumes playback.
    state.release_if_owner(2, &backend);
    assert_eq!(
        backend.events(),
        ["probe", "pause", "resume", "probe", "pause", "resume"]
    );
}

#[test]
fn quitting_restores_media_and_blocks_later_engages() {
    let backend = FakeBackend::new(true, Some(0.8));
    let mut state = MediaState::default();

    state.engage(true, 1, MediaBehavior::Pause, false, &backend);
    state.release_for_good(&backend);
    state.engage(true, 2, MediaBehavior::Pause, false, &backend);
    state.engage(true, 3, MediaBehavior::LowerVolume, false, &backend);

    assert_eq!(backend.events(), ["probe", "pause", "resume"]);
}

#[test]
fn lower_volume_ducks_and_restores_exact_prior_level() {
    let backend = FakeBackend::new(false, Some(0.5));
    let mut state = MediaState::default();

    state.engage(true, 1, MediaBehavior::LowerVolume, false, &backend);
    assert_eq!(backend.events(), ["set_volume(0.10)"]);

    state.release_if_owner(1, &backend);
    assert_eq!(backend.events(), ["set_volume(0.10)", "set_volume(0.50)"]);
}

#[test]
fn lower_volume_respects_manual_volume_change_during_dictation() {
    let backend = FakeBackend::new(false, Some(0.5));
    let mut state = MediaState::default();

    state.engage(true, 1, MediaBehavior::LowerVolume, false, &backend);
    // User turned the volume up manually while dictating.
    *backend.volume.borrow_mut() = Some(0.75);
    state.release_if_owner(1, &backend);

    assert_eq!(backend.events(), ["set_volume(0.10)"]);
    assert_eq!(*backend.volume.borrow(), Some(0.75));
}

#[test]
fn the_output_that_was_lowered_gets_its_volume_back_after_another_took_over() {
    let backend = FakeBackend::new(false, Some(0.5));
    let mut state = MediaState::default();

    state.engage(true, 1, MediaBehavior::LowerVolume, false, &backend);
    // Headphones whose own volume is near the lowered one: the restore must
    // neither raise them nor leave the speakers low.
    backend.switch_output("headphones", 0.11);
    state.release_if_owner(1, &backend);

    assert_eq!(*backend.volume.borrow(), Some(0.11));
    assert_eq!(*backend.former.borrow(), Some(("speakers".into(), 0.5)));
}

#[test]
fn a_lowered_output_that_was_unplugged_leaves_the_new_one_alone() {
    let backend = FakeBackend::new(false, Some(0.5));
    let mut state = MediaState::default();

    state.engage(true, 1, MediaBehavior::LowerVolume, false, &backend);
    backend.switch_output("headphones", 0.7);
    backend.former.replace(None);
    state.release_if_owner(1, &backend);

    assert_eq!(*backend.volume.borrow(), Some(0.7));
}

#[test]
fn lower_volume_skips_silent_output() {
    let backend = FakeBackend::new(false, Some(0.0));
    let mut state = MediaState::default();

    state.engage(true, 1, MediaBehavior::LowerVolume, false, &backend);
    state.release(&backend);

    assert!(backend.events().is_empty());
}

#[test]
fn should_resume_after_pause_distinguishes_stopped_and_unpaused_processes() {
    // Stopped process -> resume.
    assert!(should_resume_after_pause(&[101], Some(&[])));
    // One of two stopped -> resume.
    assert!(should_resume_after_pause(&[101, 202], Some(&[202])));
    // All processes kept outputting -> do not send Play.
    assert!(!should_resume_after_pause(&[101], Some(&[101, 303])));
    // A silent process that holds an output open (a web view with nothing
    // playing) keeps outputting through Pause -> never Play.
    assert!(!should_resume_after_pause(&[404], Some(&[404])));
    // Unreadable post-state -> err on the side of resuming what we paused.
    assert!(should_resume_after_pause(&[101], None));
}

#[test]
fn a_quick_cancel_waits_out_the_observe_window_before_reading_outputs() {
    assert_eq!(
        resume_wait(Duration::from_millis(150)),
        Duration::from_millis(350)
    );
    assert_eq!(resume_wait(Duration::ZERO), MIN_STOP_OBSERVE_DELAY);
    assert_eq!(resume_wait(Duration::from_secs(2)), Duration::ZERO);
}

#[test]
fn ignored_output_processes_exclude_system_sounds_and_call_apps() {
    assert!(is_ignored_output_process("systemsoundserverd"));
    assert!(is_ignored_output_process("com.apple.FaceTime"));
    assert!(is_ignored_output_process("us.zoom.xos"));
    assert!(is_ignored_output_process("us.zoom.xos.helper"));
    assert!(is_ignored_output_process("com.hnc.Discord"));

    assert!(!is_ignored_output_process(""));
    assert!(!is_ignored_output_process("com.apple.Music"));
    assert!(!is_ignored_output_process("com.spotify.client"));
    assert!(!is_ignored_output_process("com.google.Chrome"));
    assert!(!is_ignored_output_process("com.apple.WebKit.GPU"));
}

#[test]
fn volume_helpers_handle_boundaries() {
    assert_eq!(lowered_volume(0.0), None);
    assert_eq!(lowered_volume(0.005), None);
    assert_eq!(lowered_volume(f32::NAN), None);
    assert!((lowered_volume(1.0).unwrap() - 0.2).abs() < 1e-6);

    assert!(should_restore_volume(Some(0.20), 0.20));
    assert!(should_restore_volume(Some(0.22), 0.20));
    assert!(!should_restore_volume(Some(0.40), 0.20));
    assert!(should_restore_volume(None, 0.20));
}
