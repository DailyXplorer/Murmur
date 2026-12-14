//! EventKit is optional. Only the title and usable display names survive
//! matching. A calendar failure must never prevent recording or processing.
use super::{
    calls::CallApp, rename, store::MeetingsStore, AppEvents, ProcessEvents, ProcessingQueue,
};
use crate::settings::get_settings;
use std::sync::{mpsc, Arc};
use tauri::AppHandle;

const WINDOW: i64 = 10 * 60_000;

#[derive(Default, serde::Deserialize)]
struct Event {
    start: i64,
    end: i64,
    all_day: bool,
    declined: bool,
    title: String,
    people: Vec<String>,
    links: Vec<String>,
}

#[derive(Debug, PartialEq)]
pub(super) struct Invitation {
    pub title: Option<String>,
    pub people: Vec<String>,
}

fn matches_host(app: CallApp, host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    match app {
        CallApp::Zoom => host == "zoom.us" || host.ends_with(".zoom.us"),
        CallApp::Teams => matches!(
            host.as_str(),
            "teams.microsoft.com" | "teams.live.com" | "teams.cloud.microsoft"
        ),
        CallApp::GoogleMeet => host == "meet.google.com",
        _ => false,
    }
}

trait CalendarSource {
    fn authorized(&self) -> bool;
    fn events(&self, from: i64, to: i64) -> Vec<Event>;
}

fn find(
    source: &impl CalendarSource,
    enabled: bool,
    at: i64,
    app: Option<CallApp>,
) -> Option<Invitation> {
    if !enabled || !source.authorized() {
        return None;
    }
    let (from, to) = (at.saturating_sub(WINDOW), at.saturating_add(WINDOW));
    let event = source
        .events(from, to)
        .into_iter()
        .filter(|e| !e.all_day && !e.declined && e.start <= to && e.end >= from && e.end > e.start)
        .min_by_key(|e| {
            let linked = app.is_some_and(|app| e.links.iter().any(|host| matches_host(app, host)));
            (!linked, e.start.abs_diff(at), e.start)
        })?;
    let title = (!event.title.contains('@'))
        .then(|| event.title.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|t| !t.is_empty())
        .map(|t| t.chars().take(rename::MAX_TITLE_CHARS).collect());
    let mut people: Vec<String> = Vec::new();
    for person in event.people {
        let Ok(name) = rename::speaker_name(&person) else {
            continue;
        };
        if !name.contains(['@', '<', '>', '[', ']'])
            && !people.iter().any(|p| super::summary::same_name(p, &name))
        {
            people.push(name);
            if people.len() == 30 {
                break;
            }
        }
    }
    (title.is_some() || !people.is_empty()).then_some(Invitation { title, people })
}

struct SystemCalendar;

#[cfg(target_os = "macos")]
extern "C" {
    fn murmur_calendar_access(request: bool) -> i32;
    fn murmur_calendar_events(from: i64, to: i64) -> *mut std::ffi::c_char;
}

pub fn access(request: bool) -> i32 {
    #[cfg(target_os = "macos")]
    // SAFETY: the bridge accepts a C bool and returns the current permission.
    unsafe {
        murmur_calendar_access(request)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = request;
        -1
    }
}

impl CalendarSource for SystemCalendar {
    fn authorized(&self) -> bool {
        access(false) == 1
    }

    fn events(&self, from: i64, to: i64) -> Vec<Event> {
        #[cfg(target_os = "macos")]
        {
            // SAFETY: Swift returns null or a NUL-terminated strdup allocation.
            // Decode into owned strings before freeing it exactly once.
            unsafe {
                let ptr = murmur_calendar_events(from, to);
                if ptr.is_null() {
                    return Vec::new();
                }
                let events = serde_json::from_slice(std::ffi::CStr::from_ptr(ptr).to_bytes());
                libc::free(ptr.cast());
                events.unwrap_or_default()
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (from, to);
            Vec::new()
        }
    }
}

/// A dropped sender means Discard. Stop supplies the end time for one more
/// look, only when Start found nothing. Queries never hold the coordinator.
pub struct Lookup {
    stop: mpsc::Sender<i64>,
    done: mpsc::Receiver<()>,
}

impl Lookup {
    pub(super) fn start(
        app: AppHandle,
        store: Arc<MeetingsStore>,
        id: i64,
        started: i64,
        call: Option<CallApp>,
    ) -> Self {
        let (stop, ending) = mpsc::channel();
        let (complete, done) = mpsc::channel();
        std::thread::spawn(move || {
            let call = call.or_else(super::call_watch::current_call);
            let lookup = |at| {
                find(
                    &SystemCalendar,
                    get_settings(&app).meeting_calendar,
                    at,
                    call,
                )
            };
            let invitation = lookup(started).or_else(|| ending.recv().ok().and_then(lookup));
            if let Some(invitation) = invitation {
                if get_settings(&app).meeting_calendar
                    && store.save_invitation(id, &invitation).is_ok()
                {
                    AppEvents(app).updated(id);
                }
            }
            let _ = complete.send(());
        });
        Self { stop, done }
    }

    pub(super) fn finish(self, ended: i64, id: i64, queue: Arc<ProcessingQueue>) {
        let _ = self.stop.send(ended);
        // Keep processing available even if a calendar provider hangs.
        std::thread::spawn(move || {
            let _ = self.done.recv_timeout(std::time::Duration::from_secs(3));
            queue.enqueue(id);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    #[derive(Default)]
    struct Fake {
        granted: Cell<bool>,
        reads: Cell<usize>,
        events: RefCell<Vec<Event>>,
    }

    impl CalendarSource for Fake {
        fn authorized(&self) -> bool {
            self.granted.get()
        }
        fn events(&self, from: i64, to: i64) -> Vec<Event> {
            assert_eq!(to - from, 2 * WINDOW);
            self.reads.set(self.reads.get() + 1);
            self.events.take()
        }
    }

    fn event(title: &str, start: i64) -> Event {
        Event {
            start,
            end: start + 60_000,
            title: title.into(),
            ..Default::default()
        }
    }

    #[test]
    fn disabled_denied_or_revoked_never_reads_events() {
        let source = Fake::default();
        assert_eq!(find(&source, true, 0, None), None);
        source.granted.set(true);
        assert_eq!(find(&source, false, 0, None), None);
        assert_eq!(source.reads.get(), 0);
        assert_eq!(find(&source, true, 0, None), None);
        source.granted.set(false);
        assert_eq!(find(&source, true, 0, None), None);
        assert_eq!(source.reads.get(), 1);
    }

    #[test]
    fn only_a_nearby_timed_event_not_declined_can_match_even_at_stop() {
        let source = Fake::default();
        source.granted.set(true);
        source.events.replace(vec![
            Event {
                all_day: true,
                ..event("Day", 0)
            },
            Event {
                declined: true,
                ..event("No", 0)
            },
            event("Past", -2 * WINDOW),
            event("Later", WINDOW + 1),
        ]);
        assert_eq!(find(&source, true, 0, None), None);
        source.events.replace(vec![event("Later", WINDOW + 1)]);
        assert_eq!(
            find(&source, true, WINDOW, None).unwrap().title.as_deref(),
            Some("Later")
        );
        assert_eq!(source.reads.get(), 2);
    }

    #[test]
    fn matching_link_beats_distance_without_confusing_host_suffixes() {
        let source = Fake::default();
        source.granted.set(true);
        for (call, host) in [
            (CallApp::Zoom, "us02web.zoom.us"),
            (CallApp::Teams, "TEAMS.live.com"),
            (CallApp::GoogleMeet, "meet.google.com"),
        ] {
            for selected in [None, Some(call)] {
                source.events.replace(vec![
                    Event {
                        links: vec![host.into()],
                        ..event("Linked", 60_000)
                    },
                    Event {
                        links: vec![format!("{host}.invalid")],
                        ..event("Closest", 10)
                    },
                ]);
                let title = find(&source, true, 0, selected).unwrap().title;
                assert_eq!(
                    title.as_deref(),
                    Some(if selected.is_some() {
                        "Linked"
                    } else {
                        "Closest"
                    })
                );
            }
        }
    }

    #[test]
    fn only_display_names_survive_the_bridge_and_matching() {
        let source = Fake::default();
        source.granted.set(true);
        source.events.replace(vec![Event {
            people: vec![
                "Jane Doe".into(),
                "JANE DOE".into(),
                "contact@example.com".into(),
            ],
            ..event("contact@example.com", 0)
        }]);
        let invitation = find(&source, true, 0, None).unwrap();
        assert_eq!(invitation.title, None);
        assert_eq!(invitation.people, ["Jane Doe"]);
        let bridge = include_str!("../../swift/meeting_calendar.swift");
        assert!(!bridge.contains("person.url") && !bridge.contains("participant.url"));
    }
}
