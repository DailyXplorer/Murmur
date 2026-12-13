//! UI Automation, the Windows counterpart of `accessibility.rs`. Use it only
//! on a background thread that owns no window, never on the main thread or
//! the WebView's, and never on Murmur's own windows, whose thread may be the
//! one waiting for the answer.

use std::marker::PhantomData;
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use crate::field_excerpt::SelectionText;
use crate::foreground::ForegroundWindow;
use crate::leading_space::Before;
use windows::core::{BOOL, BSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation2, IUIAutomationCacheRequest, IUIAutomationCondition,
    IUIAutomationElement, IUIAutomationTextPattern, IUIAutomationTextPattern2,
    IUIAutomationTextRange, IUIAutomationValuePattern, TextPatternRangeEndpoint_End,
    TextPatternRangeEndpoint_Start, TextUnit_Character, TreeScope_Children,
    UIA_ControlTypePropertyId, UIA_IsPasswordPropertyId, UIA_NamePropertyId,
    UIA_ProcessIdPropertyId, UIA_TextPattern2Id, UIA_TextPatternId, UIA_ValuePatternId,
    UIA_CONTROLTYPE_ID,
};

/// How long one call waits for an app, as `AX_TIMEOUT_SECONDS` on macOS.
/// Windows otherwise waits 2 s to connect and 20 s for an answer.
const TIMEOUT_MS: u32 = 250;

/// Executables whose windows are never read, as `PASSWORD_APPS` on macOS,
/// and the Windows credential prompt.
const PASSWORD_APPS: [&str; 10] = [
    "1password.exe",
    "bitwarden.exe",
    "keepass.exe",
    "keepassxc.exe",
    "enpass.exe",
    "nordpass.exe",
    "proton pass.exe",
    "dashlane.exe",
    "keeper.exe",
    "credentialuibroker.exe",
];

/// `executable` is a file name such as `foreground::executable_name` gives.
pub fn is_password_app(executable: &str) -> bool {
    PASSWORD_APPS
        .iter()
        .any(|known| known.eq_ignore_ascii_case(executable))
}

/// The foreground window, unless it is Murmur's or a password manager's,
/// or its executable cannot be told.
pub fn frontmost_app() -> Option<ForegroundWindow> {
    let foreground = crate::foreground::window()?;
    if foreground.pid == std::process::id() {
        return None;
    }
    let path = crate::foreground::process_image_path(foreground.pid)?;
    let executable = crate::foreground::executable_name(&path)?;
    (!is_password_app(&executable)).then_some(foreground)
}

/// The graphemes before the caret of the app that holds the keyboard, for
/// the paste's leading space. None when the app is Murmur's or a password
/// manager's, its focus is not in the foreground process, its field is
/// secure, has a selection or does not expose a caret, or `deadline` passes.
/// Call it on a background thread, as the module header says.
pub fn char_before_caret(deadline: Instant) -> Option<Before> {
    if Instant::now() >= deadline {
        return None;
    }
    let app = frontmost_app()?;
    let automation = Automation::new().ok()?;
    let focused = automation.focus_in(app.pid)?;
    crate::field_excerpt::char_before_selection(&focused, deadline)
}

/// This thread in COM's multithreaded apartment, left on drop. Not `Send`:
/// it must be dropped on the thread that entered.
struct Apartment(PhantomData<*const ()>);

impl Apartment {
    fn enter() -> windows::core::Result<Self> {
        // SAFETY: plain call. It fails on a thread already in a
        // single-threaded apartment, which is then left as it was.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
        Ok(Self(PhantomData))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: balances the successful CoInitializeEx in `enter`.
        unsafe { CoUninitialize() };
    }
}

/// A UI Automation client for the calling thread. Each element it returns
/// carries its name, control type, process and whether it is a password
/// field, fetched in the call that found it. Its value is not: `value`
/// asks for it, and never of a password field.
pub struct Automation {
    automation: IUIAutomation2,
    cache: IUIAutomationCacheRequest,
    any: IUIAutomationCondition,
    // Declared last so it drops last: COM stays up while the interfaces
    // above are released.
    _apartment: Apartment,
}

impl Automation {
    pub fn new() -> windows::core::Result<Self> {
        let apartment = Apartment::enter()?;
        // While another thread creates a client, CreateCacheRequest fails
        // with E_FAIL, so creation takes turns.
        static CREATING: Mutex<()> = Mutex::new(());
        let _turn = CREATING.lock().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: COM is initialised on this thread, and each call returns
        // an owned interface or an error.
        unsafe {
            let automation: IUIAutomation2 =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            automation.SetConnectionTimeout(TIMEOUT_MS)?;
            automation.SetTransactionTimeout(TIMEOUT_MS)?;
            let cache = automation.CreateCacheRequest()?;
            cache.AddProperty(UIA_ControlTypePropertyId)?;
            cache.AddProperty(UIA_NamePropertyId)?;
            cache.AddProperty(UIA_IsPasswordPropertyId)?;
            cache.AddProperty(UIA_ProcessIdPropertyId)?;
            cache.AddPattern(UIA_ValuePatternId)?;
            let any = automation.CreateTrueCondition()?;
            Ok(Self {
                automation,
                cache,
                any,
                _apartment: apartment,
            })
        }
    }

    /// The keyboard focus, when it is in the process `pid`. A password field
    /// is returned as well; its reader must check.
    pub fn focus_in(&self, pid: u32) -> Option<Element> {
        // SAFETY: returns an owned interface or an error.
        let focused = unsafe { self.automation.GetFocusedElementBuildCache(&self.cache) }.ok()?;
        // SAFETY: reads the cached property.
        let focused_pid = unsafe { focused.CachedProcessId() }.ok()?;
        (u32::try_from(focused_pid).ok() == Some(pid)).then_some(Element(focused))
    }

    /// The window `window`, such as a handle from `foreground::window`.
    pub fn window(&self, window: isize) -> Option<Element> {
        // SAFETY: a stale handle only makes the call fail.
        unsafe {
            self.automation
                .ElementFromHandleBuildCache(HWND(window as *mut _), &self.cache)
        }
        .ok()
        .map(Element)
    }

    /// `element` with its properties fetched again, in one call to the app.
    /// A reader that keeps an element across polls reads through this: the
    /// field may have become a password field since it was found.
    pub fn refreshed(&self, element: &Element) -> Option<Element> {
        // SAFETY: `element` is a live element of this client; returns an
        // owned interface or an error.
        unsafe { element.0.BuildUpdatedCache(&self.cache) }
            .ok()
            .map(Element)
    }

    /// Whether `a` and `b` are the same element of the app, compared by
    /// runtime id.
    pub fn same(&self, a: &Element, b: &Element) -> bool {
        // SAFETY: both are live elements of this client.
        unsafe { self.automation.CompareElements(&a.0, &b.0) }.is_ok_and(BOOL::as_bool)
    }

    /// The children of `element` in the raw tree. Empty when it has none or
    /// the app did not answer within the timeout.
    pub fn children(&self, element: &Element) -> Vec<Element> {
        // SAFETY: `element` is a live element of this client, and every
        // returned interface is owned.
        unsafe {
            let Ok(children) =
                element
                    .0
                    .FindAllBuildCache(TreeScope_Children, &self.any, &self.cache)
            else {
                return Vec::new();
            };
            let count = children.Length().unwrap_or(0);
            (0..count)
                .filter_map(|index| children.GetElement(index).ok())
                .map(Element)
                .collect()
        }
    }
}

// UI Automation can split a surrogate pair at a range boundary. Preserve
// the previous lossy decoding and embedded NULs in length-prefixed BSTRs.
fn uia_text(text: BSTR) -> String {
    String::from_utf16_lossy(&text)
}

/// An element read with the client's cache request: these getters make no
/// call to the app, except the reads of its text.
pub struct Element(IUIAutomationElement);

impl Element {
    pub fn control_type(&self) -> Option<UIA_CONTROLTYPE_ID> {
        // SAFETY: reads the cached property.
        unsafe { self.0.CachedControlType() }.ok()
    }

    /// The element, to ask for its text, unless it is a password field or
    /// cannot tell. Every read of an element's text goes through here, as
    /// macOS checks the role before it reads AXValue.
    fn readable(&self) -> Option<&IUIAutomationElement> {
        (!self.is_secure()).then_some(&self.0)
    }

    /// The Value pattern's value, when the element has one, in one call to
    /// the app. None for a password field, which is never asked.
    pub fn value(&self) -> Option<String> {
        let element = self.readable()?;
        // SAFETY: reads the cached pattern, then asks the app for its value.
        unsafe {
            element
                .GetCachedPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                .ok()?
                .CurrentValue()
                .ok()
        }
        .map(uia_text)
    }

    pub fn name(&self) -> Option<String> {
        // SAFETY: reads the cached property.
        unsafe { self.0.CachedName() }.ok().map(uia_text)
    }

    /// A password field, or one that cannot tell.
    pub fn is_secure(&self) -> bool {
        // SAFETY: reads the cached property.
        unsafe { self.0.CachedIsPassword() }.map_or(true, BOOL::as_bool)
    }

    /// The whole text of a field, from its Value, else from its text
    /// pattern, which documents give instead. None when it holds more than
    /// `max` UTF-16 units. A password field is never asked.
    pub fn text(&self, max: usize) -> Option<String> {
        let text = match self.value().filter(|value| !value.is_empty()) {
            Some(value) => value,
            None => self.document_text(max)?,
        };
        (text.encode_utf16().count() <= max).then_some(text)
    }

    /// The text pattern's whole document, read up to `max + 1` UTF-16
    /// units, so the app never sends a long document whole. None when it
    /// holds more than `max`, and for a password field.
    pub fn document_text(&self, max: usize) -> Option<String> {
        let element = self.readable()?;
        let limit = i32::try_from(max).ok()?.checked_add(1)?;
        // SAFETY: each call asks the app and returns an owned interface or
        // an error.
        let text = unsafe {
            element
                .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                .ok()?
                .DocumentRange()
                .ok()?
                .GetText(limit)
                .ok()?
        };
        (text.len() <= max).then(|| uia_text(text))
    }

    /// The first selection of the element's text, else its caret, which
    /// Chromium gives only through the second text pattern.
    fn text_selection(&self) -> Option<IUIAutomationTextRange> {
        let element = self.readable()?;
        // SAFETY: each call asks the app and returns an owned interface or
        // an error; `active` is a live local.
        unsafe {
            if let Ok(text) =
                element.GetCurrentPatternAs::<IUIAutomationTextPattern2>(UIA_TextPattern2Id)
            {
                return first_selection(&text).or_else(|| {
                    let mut active = BOOL::default();
                    text.GetCaretRange(&mut active).ok()
                });
            }
            let text = element
                .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                .ok()?;
            first_selection(&text)
        }
    }
}

fn first_selection(text: &IUIAutomationTextPattern) -> Option<IUIAutomationTextRange> {
    // SAFETY: each call returns an owned interface or an error.
    unsafe {
        let selections = text.GetSelection().ok()?;
        if selections.Length().ok()? < 1 {
            return None;
        }
        selections.GetElement(0).ok()
    }
}

/// The text of the focused field next to its selection, as the shared
/// excerpt reader asks for it. Each read is one call to the app.
impl SelectionText for Element {
    type Selection = IUIAutomationTextRange;

    fn is_secure(&self) -> bool {
        Element::is_secure(self)
    }

    fn selection(&self) -> Option<IUIAutomationTextRange> {
        self.text_selection()
    }

    fn is_caret(&self, selection: &IUIAutomationTextRange) -> Option<bool> {
        // SAFETY: compares two endpoints of the same live range.
        let order = unsafe {
            selection.CompareEndpoints(
                TextPatternRangeEndpoint_Start,
                selection,
                TextPatternRangeEndpoint_End,
            )
        }
        .ok()?;
        Some(order == 0)
    }

    fn before(&self, selection: &IUIAutomationTextRange, max: usize) -> Option<String> {
        let count = i32::try_from(max).ok()?;
        // SAFETY: each call returns an owned interface or an error.
        unsafe {
            let range = selection.Clone().ok()?;
            range
                .MoveEndpointByRange(
                    TextPatternRangeEndpoint_End,
                    selection,
                    TextPatternRangeEndpoint_Start,
                )
                .ok()?;
            range
                .MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -count)
                .ok()?;
            // Uncapped: a cap would keep the start, away from the cursor.
            // The range itself holds at most `max` chars.
            range.GetText(-1).ok().map(uia_text)
        }
    }

    fn after(&self, selection: &IUIAutomationTextRange, max: usize) -> Option<String> {
        let count = i32::try_from(max).ok()?;
        // SAFETY: each call returns an owned interface or an error.
        unsafe {
            let range = selection.Clone().ok()?;
            range
                .MoveEndpointByRange(
                    TextPatternRangeEndpoint_Start,
                    selection,
                    TextPatternRangeEndpoint_End,
                )
                .ok()?;
            range
                .MoveEndpointByUnit(TextPatternRangeEndpoint_End, TextUnit_Character, count)
                .ok()?;
            range.GetText(count).ok().map(uia_text)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{is_password_app, uia_text, Automation, BSTR};
    use std::sync::{Arc, Barrier};

    #[test]
    fn automation_text_preserves_nuls_and_replaces_split_surrogates() {
        let text = BSTR::from_wide(&[0x41, 0, 0xd83d, 0xde03, 0xd83d]);
        assert_eq!(uia_text(text), "A\0\u{1f603}\u{fffd}");
        assert_eq!(uia_text(BSTR::new()), "");
    }

    #[test]
    fn clients_start_on_several_threads_at_once() {
        let start = Arc::new(Barrier::new(8));
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let start = Arc::clone(&start);
                std::thread::spawn(move || {
                    start.wait();
                    Automation::new().map(drop)
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap().expect("UI Automation client");
        }
    }

    #[test]
    fn password_managers_match_by_executable_in_any_case() {
        for executable in [
            "1password.exe",
            "Bitwarden.exe",
            "KeePassXC.exe",
            "proton pass.exe",
            "CredentialUIBroker.exe",
        ] {
            assert!(is_password_app(executable), "{executable}");
        }
        for executable in ["chrome.exe", "notepad.exe", "keepass", "1password"] {
            assert!(!is_password_app(executable), "{executable}");
        }
    }

    /// The leading-space read of a field, on real Win32 controls and on a
    /// provider of the test's own.
    mod caret {
        use super::Automation;
        use crate::field_excerpt::char_before_selection;
        use crate::leading_space::needs_leading_space;
        use crate::uia::test_fields::{self, requests, Read};
        use crate::uia::test_window::{child, TestWindow};
        use std::time::{Duration, Instant};
        use windows::core::w;
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::System::LibraryLoader::LoadLibraryW;
        use windows::Win32::UI::WindowsAndMessaging::{
            SendMessageW, ES_AUTOHSCROLL, ES_PASSWORD, WINDOW_STYLE, WS_BORDER,
        };

        const EM_SETSEL: u32 = 0x00B1;
        const RICH_EDIT: &str = "RICHEDIT50W";

        fn later() -> Instant {
            Instant::now() + Duration::from_secs(60)
        }

        /// Whether "next" pasted at the selection `start..end` of a field
        /// of `class` holding `text` gets a leading space; None when the
        /// field gives no caret context.
        fn space_before_next(
            class: &'static str,
            style: u32,
            text: &str,
            (start, end): (usize, usize),
        ) -> Option<bool> {
            if class == RICH_EDIT {
                // SAFETY: loads a system library that registers the class.
                unsafe { LoadLibraryW(w!("Msftedit.dll")) }.expect("Msftedit.dll");
            }
            let automation = Automation::new().expect("UI Automation client");
            let text = text.to_string();
            let window = TestWindow::open(move |window| {
                let field = child(window, class, &text, WS_BORDER | WINDOW_STYLE(style));
                // SAFETY: `field` is a live window of this thread.
                unsafe {
                    SendMessageW(
                        field,
                        EM_SETSEL,
                        Some(WPARAM(start)),
                        Some(LPARAM(end as isize)),
                    )
                };
                vec![field.0 as isize]
            });
            let field = automation
                .window(window.handles[0])
                .expect("element of the field");
            char_before_selection(&field, later()).map(|before| needs_leading_space(before, "next"))
        }

        #[test]
        fn a_caret_after_a_word_gets_a_space_and_one_after_a_space_does_not() {
            for class in ["EDIT", RICH_EDIT] {
                let style = ES_AUTOHSCROLL as u32;
                assert_eq!(
                    space_before_next(class, style, "word", (4, 4)),
                    Some(true),
                    "{class} after a word"
                );
                assert_eq!(
                    space_before_next(class, style, "word ", (5, 5)),
                    Some(false),
                    "{class} after a space"
                );
                assert_eq!(
                    space_before_next(class, style, "word.", (5, 5)),
                    Some(true),
                    "{class} after a full stop"
                );
            }
        }

        #[test]
        fn an_empty_field_or_the_start_of_one_gets_no_space() {
            for class in ["EDIT", RICH_EDIT] {
                let style = ES_AUTOHSCROLL as u32;
                assert_eq!(
                    space_before_next(class, style, "", (0, 0)),
                    None,
                    "{class} empty"
                );
                assert_eq!(
                    space_before_next(class, style, "word", (0, 0)),
                    None,
                    "{class} start"
                );
            }
        }

        #[test]
        fn a_selection_is_not_read_for_a_space() {
            for class in ["EDIT", RICH_EDIT] {
                assert_eq!(
                    space_before_next(class, ES_AUTOHSCROLL as u32, "word", (0, 4)),
                    None,
                    "{class}"
                );
            }
        }

        #[test]
        fn a_password_field_is_never_read() {
            assert_eq!(
                space_before_next("EDIT", ES_PASSWORD as u32, "hunter2 Corvina", (7, 7)),
                None
            );

            let automation = Automation::new().expect("UI Automation client");
            let window = test_fields::open();
            let secret = automation
                .window(window.handles[0])
                .expect("element of the password field");
            assert!(char_before_selection(&secret, later()).is_none());
            assert_eq!(
                [requests(true, Read::Value), requests(true, Read::Text)],
                [0, 0],
                "the password field's text"
            );
        }
    }
}

#[cfg(test)]
pub mod test_fields;

/// Win32 windows for UI Automation tests, each served by a thread of its
/// own as an app serves its windows.
#[cfg(test)]
pub mod test_window {
    use super::Automation;
    use std::sync::{mpsc, Mutex, MutexGuard, Once, PoisonError};
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
        PostThreadMessageW, RegisterClassW, MSG, WINDOW_EX_STYLE, WINDOW_STYLE, WM_QUIT, WNDCLASSW,
        WS_CHILD, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
    };

    /// A class that draws nothing, for the top-level window and containers.
    pub const PLAIN: &str = "MurmurUiaTestWindow";
    const PLAIN_CLASS: PCWSTR = w!("MurmurUiaTestWindow");

    unsafe extern "system" fn window_proc(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }

    pub fn instance() -> HINSTANCE {
        // SAFETY: the module handle of this executable.
        HINSTANCE(unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap().0)
    }

    /// A visible child window of `parent`; call it on the window's thread.
    pub fn child(parent: HWND, class: &str, text: &str, style: WINDOW_STYLE) -> HWND {
        // SAFETY: `parent` is a live window of this thread.
        unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                &HSTRING::from(class),
                &HSTRING::from(text),
                WS_CHILD | WS_VISIBLE | style,
                10,
                10,
                440,
                24,
                Some(parent),
                None,
                Some(instance()),
                None,
            )
        }
        .unwrap()
    }

    /// Test windows of one test process take turns: reads have budgets of a
    /// few hundred milliseconds, which another test building a large window
    /// can use up. Test processes do not: nextest runs each test in a
    /// process of its own, so every process starts UI Automation cold.
    static OPEN: Mutex<()> = Mutex::new(());

    /// How long UI Automation may take to show a new window's controls.
    const EXPOSED_WITHIN: Duration = Duration::from_secs(20);

    /// Returns once UI Automation lists the controls of `window`, which
    /// needs the window's message loop to run and the first call into a
    /// process to load UI Automation and its providers. A test then reads a
    /// window that is ready, and its own few-hundred-millisecond budgets
    /// measure the read alone.
    fn wait_until_exposed(window: isize) -> Automation {
        let automation = Automation::new().expect("UI Automation client");
        let started = Instant::now();
        loop {
            let exposed = automation
                .window(window)
                .is_some_and(|root| !automation.children(&root).is_empty());
            if exposed {
                return automation;
            }
            assert!(
                started.elapsed() < EXPOSED_WITHIN,
                "UI Automation did not list the controls of the test window within {EXPOSED_WITHIN:?}"
            );
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    pub struct TestWindow {
        pub window: isize,
        /// What `build` returned.
        pub handles: Vec<isize>,
        thread_id: u32,
        thread: Option<JoinHandle<()>>,
        // The client that waited, kept until the window closes. Declared
        // before `_turn`, so it is gone when the next window may open.
        _client: Automation,
        _turn: MutexGuard<'static, ()>,
    }

    impl TestWindow {
        /// A top-level window whose children `build` creates on the
        /// window's thread, returning the handles a test needs. Only one
        /// is open at a time.
        pub fn open(build: impl FnOnce(HWND) -> Vec<isize> + Send + 'static) -> Self {
            let turn = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
            let (sender, receiver) = mpsc::channel();
            let thread = std::thread::spawn(move || {
                // SAFETY: registers this test's class once, then creates
                // and serves windows owned by this thread.
                unsafe {
                    static REGISTER: Once = Once::new();
                    REGISTER.call_once(|| {
                        RegisterClassW(&WNDCLASSW {
                            lpfnWndProc: Some(window_proc),
                            hInstance: instance(),
                            lpszClassName: PLAIN_CLASS,
                            ..Default::default()
                        });
                    });
                    let window = CreateWindowExW(
                        WINDOW_EX_STYLE::default(),
                        PLAIN_CLASS,
                        w!("Murmur UI Automation test"),
                        WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                        0,
                        0,
                        480,
                        160,
                        None,
                        None,
                        Some(instance()),
                        None,
                    )
                    .unwrap();
                    let handles = build(window);
                    sender
                        .send((window.0 as isize, handles, GetCurrentThreadId()))
                        .unwrap();
                    let mut message = MSG::default();
                    while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                        DispatchMessageW(&message);
                    }
                    let _ = DestroyWindow(window);
                }
            });
            let (window, handles, thread_id) = receiver.recv().unwrap();
            let client = wait_until_exposed(window);
            Self {
                window,
                handles,
                thread_id,
                thread: Some(thread),
                _client: client,
                _turn: turn,
            }
        }
    }

    impl Drop for TestWindow {
        fn drop(&mut self) {
            // SAFETY: posts to the window thread's own queue.
            let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }
}
