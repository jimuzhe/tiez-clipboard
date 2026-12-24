use std::sync::Arc;
#[cfg(target_os = "windows")]
use windows::core::PCWSTR;
#[cfg(target_os = "windows")]
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
#[cfg(target_os = "windows")]
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, RemoveClipboardFormatListener,
};
#[cfg(target_os = "windows")]
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowLongPtrW, RegisterClassW, SetWindowLongPtrW, GWLP_USERDATA, HWND_MESSAGE, MSG,
    WM_CLIPBOARDUPDATE, WNDCLASSW,
};

/// Run captures on a worker thread. The returned closure marks the clipboard
/// as changed: the worker captures as soon as it is free, and changes seen
/// while it is busy collapse into one capture of the latest value.
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn spawn_capture_worker(
    callback: Arc<dyn Fn() + Send + Sync + 'static>,
) -> Arc<dyn Fn() + Send + Sync + 'static> {
    use std::sync::{Condvar, Mutex};
    let pending = Arc::new((Mutex::new(false), Condvar::new()));
    let worker_pending = pending.clone();
    std::thread::spawn(move || loop {
        {
            let (lock, ready) = &*worker_pending;
            let mut changed = lock.lock().unwrap_or_else(|p| p.into_inner());
            while !*changed {
                changed = ready.wait(changed).unwrap_or_else(|p| p.into_inner());
            }
            *changed = false;
        }
        // A panic in one capture must not end clipboard recording.
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| callback())).is_err() {
            eprintln!(">>> [CLIPBOARD] capture panicked; continuing");
        }
    });
    Arc::new(move || {
        let (lock, ready) = &*pending;
        *lock.lock().unwrap_or_else(|p| p.into_inner()) = true;
        ready.notify_one();
    })
}

#[cfg(any(target_os = "macos", test))]
const EMPTY_PASTEBOARD_WATCH_WINDOW: std::time::Duration = std::time::Duration::from_secs(10);
#[cfg(any(target_os = "macos", test))]
const NON_EMPTY_TYPES_WATCH_WINDOW: std::time::Duration = std::time::Duration::from_secs(2);

/// Tracks macOS `NSPasteboard` `(changeCount, types_sig)` transitions.
///
/// `clearContents()` increments `changeCount` immediately while the pasteboard
/// is still empty; slow encoders (such as Chromium copying a large AI-generated
/// image) then write `public.png` / `public.html` tens to hundreds of
/// milliseconds later without bumping `changeCount` again. Watching `pb.types()`
/// briefly on the same `changeCount` lets TieZ catch delayed and multi-step
/// writes without polling `pb.types()` while idle.
#[cfg(any(target_os = "macos", test))]
struct MacPasteboardPollState {
    last_count: isize,
    last_types_sig: u64,
    watch_types_until: Option<std::time::Instant>,
}

#[cfg(any(target_os = "macos", test))]
impl MacPasteboardPollState {
    fn new(count: isize, types_sig: u64) -> Self {
        Self {
            last_count: count,
            last_types_sig: types_sig,
            watch_types_until: None,
        }
    }

    fn should_inspect_types(&self, current_count: isize, now: std::time::Instant) -> bool {
        current_count != self.last_count
            || self.watch_types_until.is_some_and(|deadline| now <= deadline)
    }

    fn expire_watch(&mut self, now: std::time::Instant) {
        if self.watch_types_until.is_some_and(|deadline| now > deadline) {
            self.watch_types_until = None;
        }
    }

    fn observe(&mut self, count: isize, types_sig: u64, now: std::time::Instant) -> bool {
        if count != self.last_count {
            self.last_count = count;
            self.last_types_sig = types_sig;
            let window = if types_sig == 0 {
                EMPTY_PASTEBOARD_WATCH_WINDOW
            } else {
                NON_EMPTY_TYPES_WATCH_WINDOW
            };
            self.watch_types_until = Some(now + window);
            return types_sig != 0;
        }

        if types_sig != self.last_types_sig {
            self.last_types_sig = types_sig;
            if types_sig != 0 {
                self.watch_types_until = Some(now + NON_EMPTY_TYPES_WATCH_WINDOW);
                return true;
            }
            self.watch_types_until = Some(now + EMPTY_PASTEBOARD_WATCH_WINDOW);
            return false;
        }

        self.expire_watch(now);
        false
    }
}

pub fn listen_clipboard(callback: Arc<dyn Fn() + Send + Sync + 'static>) {
    // macOS has no clipboard notification, so changeCount is polled. The
    // clipboard-rs watcher polled every 500 ms and ran the capture on its own
    // polling thread: several quick copies, or any copy made while a capture
    // was busy (e.g. fetching a web page's images), ended up as one entry.
    // Now the poll is fast and captures run on a worker; a change seen while
    // the worker is busy is captured as soon as it is free. Not debounced:
    // a later clipboard value can't be rebuilt from a dropped event, and the
    // monitor drops genuine duplicate events by payload hash.
    #[cfg(target_os = "macos")]
    {
        let notify = spawn_capture_worker(callback);
        std::thread::spawn(move || {
            const ACTIVE_POLL: std::time::Duration = std::time::Duration::from_millis(80);
            const IDLE_POLL: std::time::Duration = std::time::Duration::from_millis(250);
            const IDLE_AFTER: std::time::Duration = std::time::Duration::from_secs(5);

            let (initial_count, initial_types_sig) =
                crate::infrastructure::macos_api::clipboard::pasteboard_change_state();
            let mut poll_state = MacPasteboardPollState::new(initial_count, initial_types_sig);
            let mut last_activity = std::time::Instant::now();
            loop {
                let now_before_sleep = std::time::Instant::now();
                let watching = poll_state
                    .watch_types_until
                    .is_some_and(|until| now_before_sleep <= until);
                let interval = if watching || last_activity.elapsed() < IDLE_AFTER {
                    ACTIVE_POLL
                } else {
                    IDLE_POLL
                };
                std::thread::sleep(interval);
                let now = std::time::Instant::now();
                if watching {
                    // Already watching types: read (count, types_sig) in a single pass.
                    let (count, types_sig) =
                        crate::infrastructure::macos_api::clipboard::pasteboard_change_state();
                    if poll_state.observe(count, types_sig, now) {
                        last_activity = now;
                        notify();
                    }
                } else {
                    let current_count = crate::infrastructure::macos_api::clipboard::change_count();
                    if poll_state.should_inspect_types(current_count, now) {
                        last_activity = now;
                        let (count, types_sig) =
                            crate::infrastructure::macos_api::clipboard::pasteboard_change_state();
                        if poll_state.observe(count, types_sig, now) {
                            notify();
                        }
                    } else {
                        poll_state.expire_watch(now);
                    }
                }
            }
        });
        return;
    }

    // Windows: WM_CLIPBOARDUPDATE only signals the worker. The capture (with
    // its settle sleeps, up to ~1.4 s for some sources) used to run inside the
    // window procedure and held up the listener's message loop.
    #[cfg(target_os = "windows")]
    let callback = spawn_capture_worker(callback);

    #[cfg(target_os = "windows")]
    {
        std::thread::spawn(move || unsafe {
            let instance = match windows::Win32::System::LibraryLoader::GetModuleHandleW(None) {
                Ok(instance) => instance,
                Err(err) => {
                    eprintln!(">>> [CLIPBOARD] failed to get module handle: {err}");
                    return;
                }
            };
            let class_name: Vec<u16> = "TieZClipboardListener"
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let wnd_class = WNDCLASSW {
                lpfnWndProc: Some(wnd_proc),
                hInstance: instance.into(),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wnd_class);

            let hwnd = match CreateWindowExW(
                Default::default(),
                PCWSTR(class_name.as_ptr()),
                PCWSTR::null(),
                Default::default(),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(HINSTANCE(instance.0)),
                None,
            ) {
                Ok(hwnd) => hwnd,
                Err(err) => {
                    eprintln!(">>> [CLIPBOARD] failed to create Windows listener window: {err}");
                    return;
                }
            };

            let callback_ptr = Box::into_raw(Box::new(callback));
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, callback_ptr as isize);
            if let Err(err) = AddClipboardFormatListener(hwnd) {
                eprintln!(">>> [CLIPBOARD] failed to register Windows listener: {err}");
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(callback_ptr));
                let _ = DestroyWindow(hwnd);
                return;
            }

            println!(">>> [CLIPBOARD] Windows event-driven listener started");
            let mut msg = MSG::default();
            loop {
                let result = GetMessageW(&mut msg, None, 0, 0);
                if result.0 <= 0 {
                    break;
                }
                DispatchMessageW(&msg);
            }

            let _ = RemoveClipboardFormatListener(hwnd);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(callback_ptr));
            let _ = DestroyWindow(hwnd);
        });
        return;
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = callback;
        eprintln!(">>> [CLIPBOARD] listener unsupported on this platform");
    }
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CLIPBOARDUPDATE {
        let callback_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
        if callback_ptr != 0 {
            let callback = &*(callback_ptr as *const Arc<dyn Fn() + Send + Sync + 'static>);
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| callback()));
        }
        LRESULT(0)
    } else {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

#[cfg(test)]
mod mac_poll_state_tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn idle_pasteboard_does_not_inspect_types() {
        let now = Instant::now();
        let state = MacPasteboardPollState::new(10, 100);
        assert!(!state.should_inspect_types(10, now + Duration::from_millis(80)));
    }

    #[test]
    fn delayed_write_after_clear_contents_notifies_on_same_change_count() {
        let t0 = Instant::now();
        let mut state = MacPasteboardPollState::new(10, 100);

        // Source app calls clearContents(): changeCount bumps to 11, types are empty.
        assert!(state.should_inspect_types(11, t0));
        assert!(!state.observe(11, 0, t0));

        // Still empty 80 ms later: keep watching, still do not notify.
        let t1 = t0 + Duration::from_millis(80);
        assert!(state.should_inspect_types(11, t1));
        assert!(!state.observe(11, 0, t1));

        // Image data lands at +240 ms on the SAME changeCount (11).
        let t2 = t0 + Duration::from_millis(240);
        assert!(state.should_inspect_types(11, t2));
        assert!(state.observe(11, 200, t2));

        // Repeating the same (count, types_sig) does not notify again.
        let t3 = t2 + Duration::from_millis(80);
        assert!(!state.observe(11, 200, t3));

        // After the follow-up window expires, idle polling skips pb.types().
        let t4 = t2 + NON_EMPTY_TYPES_WATCH_WINDOW + Duration::from_millis(1);
        assert!(!state.should_inspect_types(11, t4));
        state.expire_watch(t4);
        assert!(state.watch_types_until.is_none());
    }

    #[test]
    fn incremental_types_on_same_change_count_notify_again() {
        let t0 = Instant::now();
        let mut state = MacPasteboardPollState::new(20, 100);

        // Browser writes public.html first on changeCount 21.
        assert!(state.observe(21, 300, t0));
        // Browser finishes encoding and adds public.png 150 ms later on changeCount 21.
        let t1 = t0 + Duration::from_millis(150);
        assert!(state.should_inspect_types(21, t1));
        assert!(state.observe(21, 400, t1));
    }

    #[test]
    fn empty_pasteboard_watch_expires_after_window() {
        let t0 = Instant::now();
        let mut state = MacPasteboardPollState::new(30, 100);

        assert!(!state.observe(31, 0, t0));
        let after = t0 + EMPTY_PASTEBOARD_WATCH_WINDOW + Duration::from_millis(1);
        assert!(!state.should_inspect_types(31, after));
        state.expire_watch(after);
        assert!(state.watch_types_until.is_none());
    }
}
