//! A short-lived, protected search window. The coordinator owns one
//! operation from before focus moves until the selected paste settles.
use crate::actions::ShortcutAction;
use crate::clipboard::{self, FrontmostTarget, PasteOutcome};
use crate::managers::history::HistoryManager;
use crate::paste_last::FinishGuard;
use crate::user_alert::{self, Alert};
use crate::{ProcessingOperation, TranscriptionCoordinator};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WindowEvent};
use tokio::sync::oneshot;

#[cfg(target_os = "macos")]
use tauri_nspanel::{
    tauri_panel, CollectionBehavior, ManagerExt, PanelBuilder, PanelLevel, StyleMask,
};

pub const BINDING_ID: &str = "paste_history";
/// Extend Paste Last without taking Paste and Match Style (Option+Shift+Command+V).
#[cfg(target_os = "macos")]
pub const DEFAULT_BINDING: &str = "ctrl+shift+command+v";
/// Ctrl+Alt can type a character through AltGr, Alt+Shift switches layouts,
/// Win+V opens clipboard history and Ctrl+Shift+V pastes plain text.
#[cfg(target_os = "windows")]
pub const DEFAULT_BINDING: &str = "";

const WIDTH: f64 = 560.;
const HEIGHT: f64 = 414.;
const PAGE: &str = "src/history-picker/index.html";

#[cfg(target_os = "macos")]
tauri_panel! {
    panel!(HistoryPanel {
        config: { can_become_key_window: true, is_floating_panel: true }
    })
}

struct Choice {
    id: i64,
    raw: bool,
    copy: bool,
}

struct Pending {
    label: String,
    reply: oneshot::Sender<Option<Choice>>,
}

#[derive(Default)]
pub struct Picker(Mutex<Option<Pending>>);

impl Picker {
    fn install(&self, operation: &ProcessingOperation, session: Pending) -> bool {
        let mut pending = self.0.lock().unwrap_or_else(|e| e.into_inner());
        // The coordinator may already have admitted another shortcut by the
        // time a cancelled task first runs. Check under the same lock as the
        // replacement so a late task cannot disconnect the newer receiver.
        if operation.cancellation_requested() {
            return false;
        }
        *pending = Some(session);
        true
    }

    fn can_show(&self, operation: &ProcessingOperation, label: &str) -> bool {
        let pending = self.0.lock().unwrap_or_else(|e| e.into_inner());
        pending
            .as_ref()
            .is_some_and(|session| session.label == label)
            && !operation.cancellation_requested()
    }

    fn finish(&self, label: &str, choice: Option<Choice>) {
        // A delayed blur or destroy belongs to its own window, even if a
        // new shortcut invocation has already opened the next one.
        let mut pending = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(session) = pending.take_if(|p| p.label == label) {
            let _ = session.reply.send(choice);
        }
    }
}

#[tauri::command]
#[specta::specta]
pub fn finish_history_pick(window: WebviewWindow, id: Option<i64>, raw: bool, copy: bool) {
    window
        .state::<Picker>()
        .finish(window.label(), id.map(|id| Choice { id, raw, copy }));
}

pub struct PasteHistoryAction;
impl ShortcutAction for PasteHistoryAction {
    fn start(&self, app: &AppHandle, _: &str, _: &str) {
        if let Some(coordinator) = app.try_state::<TranscriptionCoordinator>() {
            coordinator.send_paste_history();
        }
    }

    fn stop(&self, _: &AppHandle, _: &str, _: &str, _: ProcessingOperation) {}
}

#[cfg(target_os = "windows")]
fn create(app: &AppHandle, label: &str) -> tauri::Result<()> {
    // WebView2 waits for the event loop. Build on a worker, never in the
    // main-thread closure that shows the window.
    tauri::WebviewWindowBuilder::new(app, label, WebviewUrl::App(PAGE.into()))
        .title("Murmur")
        .inner_size(WIDTH, HEIGHT)
        .decorations(false)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(false)
        .visible(false)
        .content_protected(true)
        .build()?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn create(app: &AppHandle, label: &str) -> tauri::Result<()> {
    PanelBuilder::<_, HistoryPanel>::new(app, label)
        .url(WebviewUrl::App(PAGE.into()))
        .title("Murmur")
        .level(PanelLevel::Status)
        .size(tauri::Size::Logical(tauri::LogicalSize::new(WIDTH, HEIGHT)))
        .has_shadow(true)
        .no_activate(true)
        .hides_on_deactivate(false)
        .style_mask(StyleMask::empty().borderless().nonactivating_panel())
        .with_window(|w| {
            w.decorations(false)
                .visible(false)
                .focused(false)
                .resizable(false)
                .content_protected(true)
                .accept_first_mouse(true)
        })
        .collection_behavior(
            CollectionBehavior::new()
                .can_join_all_spaces()
                .full_screen_auxiliary(),
        )
        .build()?;
    Ok(())
}

fn show(app: &AppHandle, label: &str) -> bool {
    let Some(window) = app.get_webview_window(label) else {
        return false;
    };
    let handle = app.clone();
    let key = label.to_owned();
    window.on_window_event(move |event| {
        if matches!(
            event,
            WindowEvent::Focused(false)
                | WindowEvent::Destroyed
                | WindowEvent::CloseRequested { .. }
        ) {
            handle.state::<Picker>().finish(&key, None);
        }
    });
    if let Some(monitor) = crate::overlay::get_monitor_with_cursor(app) {
        let area = monitor.work_area();
        let size =
            tauri::LogicalSize::new(WIDTH, HEIGHT).to_physical::<u32>(monitor.scale_factor());
        let x = area.position.x + (area.size.width.saturating_sub(size.width) / 2) as i32;
        let y = area.position.y + (area.size.height.saturating_sub(size.height) / 2) as i32;
        let _ = window.set_position(tauri::PhysicalPosition::new(x, y));
    } else {
        let _ = window.center();
    }
    #[cfg(target_os = "macos")]
    {
        let Ok(panel) = app.get_webview_panel(label) else {
            return false;
        };
        panel.set_becomes_key_only_if_needed(false);
        panel.show_and_make_key();
        true
    }
    #[cfg(target_os = "windows")]
    {
        window.show().and_then(|_| window.set_focus()).is_ok()
    }
}

fn destroy(app: &AppHandle, label: &str) {
    #[cfg(target_os = "macos")]
    let window = if let Ok(panel) = app.get_webview_panel(label) {
        panel.hide();
        // Return the original class before destruction. Tao owns the final
        // release, even though to_window turns release-on-close back on.
        let window = panel.to_window();
        panel.set_released_when_closed(false);
        window
    } else {
        app.get_webview_window(label)
    };
    #[cfg(target_os = "windows")]
    let window = app.get_webview_window(label);
    if let Some(window) = window {
        let _ = window.hide();
        let _ = window.destroy();
    }
}

async fn main_thread<T: Send + 'static>(
    app: &AppHandle,
    work: impl FnOnce(&AppHandle) -> T + Send + 'static,
) -> Option<T> {
    let (tx, rx) = oneshot::channel();
    let handle = app.clone();
    app.run_on_main_thread(move || {
        let _ = tx.send(work(&handle));
    })
    .ok()?;
    rx.await.ok()
}

async fn choose(
    app: &AppHandle,
    operation: &ProcessingOperation,
) -> Option<(Choice, Option<FrontmostTarget>)> {
    let label = format!("history_picker_{}", operation.id().0);
    let (reply, rx) = oneshot::channel();
    if !app.state::<Picker>().install(
        operation,
        Pending {
            label: label.clone(),
            reply,
        },
    ) {
        return None;
    }
    let target = main_thread(app, |_| clipboard::frontmost_target())
        .await
        .flatten();
    let key = label.clone();
    // Check ownership on the main thread itself. WebView2 creation and even
    // a queued main-thread closure can outlive a cancellation.
    let opening = operation.clone();
    #[cfg(target_os = "windows")]
    let shown = {
        let handle = app.clone();
        tauri::async_runtime::spawn_blocking(move || create(&handle, &key))
            .await
            .is_ok_and(|r| r.is_ok())
            && main_thread(app, {
                let key = label.clone();
                move |app| app.state::<Picker>().can_show(&opening, &key) && show(app, &key)
            })
            .await
                == Some(true)
    };
    #[cfg(target_os = "macos")]
    let shown = main_thread(app, move |app| {
        let picker = app.state::<Picker>();
        picker.can_show(&opening, &key)
            && create(app, &key).is_ok()
            && picker.can_show(&opening, &key)
            && show(app, &key)
    })
    .await
        == Some(true);
    let choice = if shown {
        tokio::select! {
            result = rx => result.ok().flatten(),
            _ = operation.cancelled() => None,
        }
    } else {
        None
    };
    app.state::<Picker>().finish(&label, None);
    #[cfg(target_os = "windows")]
    let restore = choice
        .as_ref()
        .and(target.clone())
        .map(|target| (target, operation.clone()));
    main_thread(app, move |app| {
        #[cfg(target_os = "windows")]
        if let Some((target, operation)) = restore {
            if !operation.cancellation_requested() {
                target.restore_from_picker();
            }
        }
        destroy(app, &label);
    })
    .await?;
    Some((choice?, target))
}

async fn run(app: &AppHandle, operation: ProcessingOperation) {
    let Some((choice, target)) = choose(app, &operation).await else {
        return;
    };
    // The webview never supplies arbitrary clipboard text. A row deleted
    // while the list was open can no longer be pasted.
    let Ok(Some(entry)) = app
        .state::<Arc<HistoryManager>>()
        .get_entry_by_id(choice.id)
        .await
    else {
        return;
    };
    let text = if choice.raw {
        entry.raw_text.unwrap_or_default()
    } else {
        entry.transcription_text
    };
    if text.trim().is_empty() || operation.is_cancelled() {
        return;
    }
    if choice.copy {
        let _ = main_thread(app, move |app| {
            if let Some(_permit) = operation.try_enter_paste() {
                if clipboard::copy_to_keep(app, &text).is_err() {
                    user_alert::show(app, Alert::PasteFailed);
                }
            }
        })
        .await;
        return;
    }
    if let Some(destination) = target {
        if !matches!(
            clipboard::paste_into(
                text.clone(),
                app.clone(),
                operation.clone(),
                false,
                Some(destination)
            )
            .await,
            Ok(PasteOutcome::Skipped) | Err(_)
        ) {
            return;
        }
    }
    if !operation.is_cancelled() {
        clipboard::copy_for_recovery(app, text);
        user_alert::show(app, Alert::PasteFailed);
    }
}

pub(super) fn spawn(app: &AppHandle, operation: ProcessingOperation) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        // Also when `run` panics: until told, the coordinator admits no
        // dictation.
        let _finished = FinishGuard::new(&app, &operation);
        run(&app, operation).await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelled_startup_cannot_take_focus_or_replace_a_newer_picker() {
        use crate::operation::OperationId;
        let picker = Picker::default();
        let first = ProcessingOperation::new(OperationId(1));
        let next = ProcessingOperation::new(OperationId(2));
        let pending = |label: &str| Pending {
            label: label.to_owned(),
            reply: oneshot::channel().0,
        };
        assert!(picker.install(&first, pending("first")));
        assert!(picker.can_show(&first, "first"));
        first.cancel();
        assert!(!picker.can_show(&first, "first"));
        let (reply, mut rx) = oneshot::channel();
        assert!(picker.install(
            &next,
            Pending {
                label: "second".into(),
                reply
            }
        ));
        assert!(!picker.install(&first, pending("first")));
        assert!(picker.can_show(&next, "second"));
        picker.finish("first", None);
        picker.finish("second", None);
        assert!(rx.try_recv().unwrap().is_none());
    }

    #[test]
    fn delayed_blur_cannot_dismiss_another_session() {
        let (reply, mut rx) = oneshot::channel();
        let picker = Picker(Mutex::new(Some(Pending {
            label: "second".into(),
            reply,
        })));
        picker.finish("first", None);
        assert!(rx.try_recv().is_err());
        picker.finish(
            "second",
            Some(Choice {
                id: 3,
                raw: true,
                copy: true,
            }),
        );
        picker.finish("second", None);
        assert_eq!(rx.try_recv().unwrap().unwrap().id, 3);
    }
}
