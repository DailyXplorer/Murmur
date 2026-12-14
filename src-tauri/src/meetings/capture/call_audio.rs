//! Keep identities, not process IDs. A browser or call app can replace its
//! audio helper, switch microphones, or rejoin later in the same meeting.
use crate::meetings::call_watch;
use crate::meetings::calls::{mic_app, Browser, CallApp, MicApp, MicUser};

pub struct Selection {
    selected: Vec<MicApp>,
    previous: Vec<MicApp>,
}

fn apps(users: &[MicUser]) -> Vec<MicApp> {
    let mut result = Vec::new();
    for app in users.iter().filter_map(|u| mic_app(&u.bundle_id)) {
        if !result.contains(&app) {
            result.push(app);
        }
    }
    result.sort_by_key(|app| matches!(app, MicApp::Browser(_)));
    result
}

impl Selection {
    pub fn start(only: bool, prompt: Option<CallApp>) -> Option<Self> {
        if !only {
            return None;
        }
        let users = call_watch::mic_users().unwrap_or_default();
        let selection = Self::choose(&users, prompt, call_watch::browser_call);
        if selection.is_none() {
            log::info!("System audio: no call app on the microphone, recording all apps");
        }
        selection
    }

    fn choose(
        users: &[MicUser],
        prompt: Option<CallApp>,
        mut page: impl FnMut(Browser) -> Option<CallApp>,
    ) -> Option<Self> {
        let previous = apps(users);
        let selected = match prompt {
            None => *previous.first()?,
            Some(call) if previous.contains(&MicApp::Call(call)) => MicApp::Call(call),
            Some(call) => previous
                .iter()
                .copied()
                .find(|app| matches!(app, MicApp::Browser(browser) if page(*browser)==Some(call)))
                .unwrap_or(MicApp::Call(call)),
        };
        Some(Self {
            selected: vec![selected],
            previous,
        })
    }

    /// An unrelated browser already recording when a native call began
    /// should not join just because we polled its microphone again.
    fn update(&mut self, users: &[MicUser]) {
        let active = apps(users);
        for app in &active {
            if !self.previous.contains(app) && !self.selected.contains(app) {
                self.selected.push(*app);
            }
        }
        self.previous = active;
    }

    pub fn refresh(&mut self) {
        if let Some(users) = call_watch::mic_users() {
            self.update(&users);
        }
    }

    pub fn includes(&self, id: &str) -> bool {
        mic_app(id).is_some_and(|app| self.selected.contains(&app))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn users(ids: &[&str]) -> Vec<MicUser> {
        ids.iter()
            .map(|id| MicUser {
                pid: 0,
                bundle_id: (*id).into(),
            })
            .collect()
    }
    #[test]
    fn only_a_known_call_or_browser_can_restrict_capture() {
        assert!(Selection::choose(&users(&["music.exe"]), None, |_| None).is_none());
        let chosen =
            Selection::choose(&users(&["chrome.exe", "zoom.exe"]), None, |_| None).unwrap();
        assert!(chosen.includes("zoom.exe"));
        assert!(!chosen.includes("chrome.exe"));
        assert!(!chosen.includes("music.exe"));
    }
    #[test]
    fn prompt_wins_and_a_browser_includes_its_helpers() {
        let choice = Selection::choose(
            &users(&["com.google.Chrome", "us.zoom.xos"]),
            Some(CallApp::GoogleMeet),
            |_| Some(CallApp::GoogleMeet),
        )
        .unwrap();
        assert!(choice.includes("com.google.Chrome.helper"));
        assert!(!choice.includes("com.google.Chromebook"));
        assert!(!choice.includes("us.zoom.xos"));
    }
    #[test]
    fn new_calls_join_but_original_apps_are_never_removed() {
        let list = users(&["com.google.Chrome", "us.zoom.xos"]);
        let mut choice = Selection::choose(&list, None, |_| None).unwrap();
        choice.update(&list);
        assert!(!choice.includes("com.google.Chrome"));
        choice.update(&users(&["com.microsoft.teams2.helper"]));
        choice.update(&[]);
        assert!(choice.includes("com.microsoft.teams2"));
        assert!(choice.includes("us.zoom.xos"));
        assert!(!choice.includes("com.apple.Music"));
    }
}
