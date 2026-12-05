use crate::accent;
use crate::managers::history::{HistoryEntry, HistoryManager};
use crate::recently_cancelled::{self, RecentlyCancelled};
use crate::settings;
use crate::tray_i18n::get_tray_translations;
use crate::updates;
use log::{debug, error, info, warn};
use std::sync::{Arc, Mutex};
use tauri::menu::{IsMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIcon;
use tauri::{AppHandle, Manager, Wry};
use tauri_plugin_clipboard_manager::ClipboardExt;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrayIconState {
    Idle,
    Recording,
    Transcribing,
}

/// Shown for `recently_cancelled::KEEP_FOR` after a cancel, while idle.
pub const RESTORE_CANCELLED_ITEM_ID: &str = "restore_cancelled";

/// Tauri managed state holding the last icon state set via `change_tray_icon`.
pub struct CurrentTrayIconState(pub Mutex<TrayIconState>);

impl CurrentTrayIconState {
    pub fn new() -> Self {
        Self(Mutex::new(TrayIconState::Idle))
    }

    pub fn get(&self) -> TrayIconState {
        *self.0.lock().unwrap()
    }

    fn set(&self, state: TrayIconState) {
        *self.0.lock().unwrap() = state;
    }
}

pub fn change_tray_icon(app: &AppHandle, icon: TrayIconState) {
    let tray = app.state::<TrayIcon>();

    app.state::<CurrentTrayIconState>().set(icon);

    let icon_started = std::time::Instant::now();
    match accent::tray_icon() {
        Ok(image) => {
            if let Err(error) =
                tray.set_icon_with_as_template(Some(image), accent::TRAY_ICON_IS_TEMPLATE)
            {
                error!("Failed to update tray icon: {error}");
            }
        }
        Err(error) => error!("Failed to build tray icon: {error}"),
    }
    let icon_elapsed = icon_started.elapsed();

    let menu_started = std::time::Instant::now();
    update_tray_menu(app, None);
    debug!(
        "tray icon change ({:?}): set_icon={:?} menu={:?}",
        icon,
        icon_elapsed,
        menu_started.elapsed()
    );
}

/// Re-applies the last known tray state, for when only the theme changed and
/// the state itself (idle/recording/transcribing) should be preserved.
pub fn refresh_tray_icon(app: &AppHandle) {
    let icon = app.state::<CurrentTrayIconState>().get();
    change_tray_icon(app, icon);
}

pub fn tray_tooltip() -> String {
    version_label()
}

fn version_label() -> String {
    if cfg!(debug_assertions) {
        format!("Murmur v{} (Dev)", env!("CARGO_PKG_VERSION"))
    } else {
        format!("Murmur v{}", env!("CARGO_PKG_VERSION"))
    }
}

/// Rebuilds the tray menu on the main thread. The state is read and the menu
/// set in one main-thread step, so a menu built from an older state cannot
/// land after a newer one.
pub fn update_tray_menu(app: &AppHandle, locale: Option<&str>) {
    let (handle, locale) = (app.clone(), locale.map(str::to_owned));
    let built = app.run_on_main_thread(move || build_tray_menu(&handle, locale.as_deref()));
    if let Err(error) = built {
        error!("Failed to update the tray menu: {error}");
    }
}

fn build_tray_menu(app: &AppHandle, locale: Option<&str>) {
    let state = app.state::<CurrentTrayIconState>().get();
    let settings = settings::get_settings(app);

    let locale = locale.unwrap_or(&settings.app_language);
    let strings = get_tray_translations(Some(locale.to_string()));

    // A tray menu on Windows shows accelerators it does not bind.
    #[cfg(target_os = "macos")]
    let (settings_accelerator, quit_accelerator) = (Some("Cmd+,"), Some("Cmd+Q"));
    #[cfg(target_os = "windows")]
    let (settings_accelerator, quit_accelerator) = (None::<&str>, None::<&str>);

    let version_label = version_label();
    let version_i = MenuItem::with_id(app, "version", &version_label, false, None::<&str>)
        .expect("failed to create version item");
    let update_i = (settings.update_checks_enabled && updates::update_available(app)).then(|| {
        MenuItem::with_id(
            app,
            updates::TRAY_ITEM_ID,
            &strings.update_available,
            true,
            None::<&str>,
        )
        .expect("failed to create update item")
    });
    let settings_i = MenuItem::with_id(
        app,
        "settings",
        &strings.settings,
        true,
        settings_accelerator,
    )
    .expect("failed to create settings item");
    let check_updates_i = MenuItem::with_id(
        app,
        "check_updates",
        &strings.check_updates,
        settings.update_checks_enabled,
        None::<&str>,
    )
    .expect("failed to create check updates item");
    let copy_last_transcript_i = MenuItem::with_id(
        app,
        "copy_last_transcript",
        &strings.copy_last_transcript,
        true,
        None::<&str>,
    )
    .expect("failed to create copy last transcript item");
    // A dictation in progress owns the paste target until it finishes.
    let paste_last_transcript_i = MenuItem::with_id(
        app,
        "paste_last_transcript",
        &strings.paste_last_transcript,
        state == TrayIconState::Idle,
        None::<&str>,
    )
    .expect("failed to create paste last transcript item");
    let restore_cancelled_i = app
        .try_state::<Arc<RecentlyCancelled>>()
        .and_then(|slot| slot.duration())
        .filter(|_| state == TrayIconState::Idle)
        .map(|duration| {
            let label = strings.restore_cancelled.replace(
                "{{duration}}",
                &recently_cancelled::format_duration(duration),
            );
            MenuItem::with_id(app, RESTORE_CANCELLED_ITEM_ID, label, true, None::<&str>)
                .expect("failed to create restore cancelled dictation item")
        });
    let quit_i = MenuItem::with_id(app, "quit", &strings.quit, true, quit_accelerator)
        .expect("failed to create quit item");
    let separator = || PredefinedMenuItem::separator(app).expect("failed to create separator");
    let meeting_i = settings.meetings_enabled.then(|| {
        let label = if crate::meetings::is_recording(app) {
            &strings.stop_meeting
        } else {
            &strings.start_meeting
        };
        MenuItem::with_id(
            app,
            crate::meetings::TRAY_ITEM_ID,
            label,
            true,
            None::<&str>,
        )
        .expect("failed to create meeting item")
    });
    // While a meeting records the computer's sound: mutes the speakers, the
    // recording goes on.
    #[cfg(target_os = "macos")]
    let mute_i = (settings.meetings_enabled && crate::meetings::mute::available())
        .then(|| {
            let label = if crate::meetings::mute::is_muted() {
                &strings.unmute_meeting_sound
            } else {
                &strings.mute_meeting_sound
            };
            MenuItem::with_id(
                app,
                crate::meetings::MUTE_TRAY_ITEM_ID,
                label,
                true,
                None::<&str>,
            )
        })
        .and_then(|item| {
            item.map_err(|error| log::warn!("Cannot create the meeting sound item: {error}"))
                .ok()
        });
    #[cfg(target_os = "windows")]
    let mute_i: Option<MenuItem<Wry>> = None;
    let cancel_i = matches!(
        state,
        TrayIconState::Recording | TrayIconState::Transcribing
    )
    .then(|| {
        MenuItem::with_id(app, "cancel", &strings.cancel, true, None::<&str>)
            .expect("failed to create cancel item")
    });
    let separators = [
        separator(),
        separator(),
        separator(),
        separator(),
        separator(),
    ];

    let mut items: Vec<&dyn IsMenuItem<Wry>> = vec![&version_i];
    if let Some(update_i) = &update_i {
        items.push(update_i);
    }
    items.push(&separators[0]);
    if let Some(cancel_i) = &cancel_i {
        items.extend([cancel_i as &dyn IsMenuItem<Wry>, &separators[1]]);
    }
    if let Some(meeting_i) = &meeting_i {
        items.push(meeting_i);
        if let Some(mute_i) = &mute_i {
            items.push(mute_i);
        }
        items.push(&separators[2]);
    }
    if let Some(restore_cancelled_i) = &restore_cancelled_i {
        items.push(restore_cancelled_i);
    }
    items.extend([
        &paste_last_transcript_i as &dyn IsMenuItem<Wry>,
        &copy_last_transcript_i,
        &separators[3],
        &settings_i,
    ]);
    items.extend([
        &check_updates_i as &dyn IsMenuItem<Wry>,
        &separators[4],
        &quit_i,
    ]);
    let menu = Menu::with_items(app, &items).expect("failed to create menu");

    let tray = app.state::<TrayIcon>();
    let _ = tray.set_menu(Some(menu));
    let _ = tray.set_tooltip(Some(version_label));
}

fn last_transcript_text(entry: &HistoryEntry) -> &str {
    &entry.transcription_text
}

pub fn set_tray_visibility(app: &AppHandle, visible: bool) {
    let tray = app.state::<TrayIcon>();
    if let Err(e) = tray.set_visible(visible) {
        error!("Failed to set tray visibility: {}", e);
    } else {
        info!("Tray visibility set to: {}", visible);
    }
}

pub fn copy_last_transcript(app: &AppHandle) {
    let history_manager = app.state::<Arc<HistoryManager>>();
    let entry = match history_manager.get_latest_completed_entry() {
        Ok(Some(entry)) => entry,
        Ok(None) => {
            warn!("No completed transcription history entries available for tray copy.");
            return;
        }
        Err(err) => {
            error!(
                "Failed to fetch last completed transcription entry: {}",
                err
            );
            return;
        }
    };

    let text = last_transcript_text(&entry);
    if text.trim().is_empty() {
        warn!("Last completed transcription is empty; skipping tray copy.");
        return;
    }

    if let Err(err) = app.clipboard().write_text(text) {
        error!("Failed to copy last transcript to clipboard: {}", err);
        return;
    }

    info!("Copied last transcript to clipboard via tray.");
}

#[cfg(test)]
mod tests {
    use super::last_transcript_text;
    use crate::managers::history::HistoryEntry;

    fn build_entry(transcription: &str) -> HistoryEntry {
        HistoryEntry {
            id: 1,
            file_name: "murmur-1.wav".to_string(),
            timestamp: 0,
            saved: false,
            title: "Recording".to_string(),
            transcription_text: transcription.to_string(),
            raw_text: None,
            cleanup: None,
            engine: crate::engine::Engine::Cloud,
            fallback_reason: None,
            version_count: 0,
        }
    }

    #[test]
    fn uses_transcription_text() {
        let entry = build_entry("raw");
        assert_eq!(last_transcript_text(&entry), "raw");
    }
}
