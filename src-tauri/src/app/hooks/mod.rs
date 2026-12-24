pub mod wheel;

use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter, Manager};
#[cfg(target_os = "windows")]
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
#[cfg(target_os = "windows")]
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, UnregisterHotKey, MOD_NOREPEAT, MOD_WIN, VK_CONTROL, VK_LWIN,
    VK_MENU, VK_RWIN, VK_SHIFT,
};
#[cfg(target_os = "windows")]
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, KBDLLHOOKSTRUCT, MSLLHOOKSTRUCT, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN,
    WM_MBUTTONDOWN, WM_MOUSEHWHEEL, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use crate::app::window_manager::{hide_window_on_resign, toggle_window};
use crate::app_state::SettingsState;
use crate::global_state::*;
#[cfg(target_os = "windows")]
use crate::infrastructure::windows_ext::WindowExt;

// Store registered hotkey IDs for cleanup
static BLOCKED_HOTKEY_IDS: std::sync::Mutex<Vec<i32>> = std::sync::Mutex::new(Vec::new());

/// The main window's HWND, so the mouse hook never asks Tauri for it:
/// `WebviewWindow::hwnd()` waits for the main thread, and a low-level hook
/// that waits stalls every click in the system (and Windows may drop it).
#[cfg(target_os = "windows")]
static MAIN_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// Record the main window's HWND. Call wherever the window is (re)created.
#[cfg(target_os = "windows")]
pub fn remember_main_hwnd(window: &tauri::WebviewWindow) {
    if let Ok(hwnd) = window.hwnd() {
        MAIN_HWND.store(hwnd.0 as isize, Ordering::Relaxed);
    }
}

/// The user switched to `front`: the main window, raised over the previous
/// app's panel, goes back to being a normal window behind it.
#[cfg(target_os = "windows")]
pub fn lower_main_window_behind(front: HWND) {
    let main = HWND(MAIN_HWND.load(Ordering::Relaxed) as *mut _);
    if !main.0.is_null() {
        WindowExt::drop_topmost_behind(main, front);
    }
}

#[cfg(any(target_os = "windows", test))]
fn is_recording_clear_key(vk: u32) -> bool {
    matches!(vk, 0x08 | 0x2E)
}

#[cfg(target_os = "windows")]
fn quick_paste_index_from_vk(vk: u32) -> Option<usize> {
    match vk {
        0x31 | 0x61 => Some(0),
        0x32 | 0x62 => Some(1),
        0x33 | 0x63 => Some(2),
        0x34 | 0x64 => Some(3),
        0x35 | 0x65 => Some(4),
        0x36 | 0x66 => Some(5),
        0x37 | 0x67 => Some(6),
        0x38 | 0x68 => Some(7),
        0x39 | 0x69 => Some(8),
        0x30 | 0x60 => Some(9),
        _ => None,
    }
}

#[cfg(target_os = "windows")]
fn quick_paste_modifier_from_settings() -> String {
    if let Some(handle) = GLOBAL_APP_HANDLE.get() {
        let settings = handle.state::<SettingsState>();
        // Never block inside WH_KEYBOARD_LL: use try_lock so OS keyboard input
        // cannot stall if another thread is updating settings.
        let modifier = settings
            .quick_paste_modifier
            .try_lock()
            .ok()
            .map(|guard| guard.to_ascii_lowercase());
        if let Some(modifier) = modifier {
            return modifier;
        }
    }

    "disabled".to_string()
}

#[cfg(target_os = "windows")]
fn quick_paste_modifier_active(
    modifier: &str,
    ctrl_down: bool,
    alt_down: bool,
    shift_down: bool,
    win_down: bool,
) -> bool {
    match modifier {
        "disabled" => false,
        "ctrl" => ctrl_down && !alt_down && !shift_down && !win_down,
        "alt" => alt_down && !ctrl_down && !shift_down && !win_down,
        "shift" => shift_down && !ctrl_down && !alt_down && !win_down,
        "win" => win_down && !ctrl_down && !alt_down && !shift_down,
        _ => ctrl_down && !alt_down && !shift_down && !win_down,
    }
}

#[tauri::command]
pub fn set_recording_mode(app_handle: AppHandle, enabled: bool) -> Result<(), String> {
    IS_RECORDING.store(enabled, Ordering::SeqCst);
    crate::global_state::CLIPBOARD_MONITOR_PAUSED.store(enabled, Ordering::Relaxed);

    let mut ids = BLOCKED_HOTKEY_IDS.lock().unwrap();

    #[cfg(target_os = "windows")]
    if enabled {
        // Register ALL Win+ combinations to block system from handling them
        if let Some(window) = app_handle.get_webview_window("main") {
            if let Ok(hwnd_raw) = window.hwnd() {
                let hwnd = HWND(hwnd_raw.0);
                let mut id_counter = 0x1000i32;

                // Block Win + A-Z
                for vk in 0x41u32..=0x5Au32 {
                    unsafe {
                        if RegisterHotKey(Some(hwnd), id_counter, MOD_WIN | MOD_NOREPEAT, vk)
                            .is_ok()
                        {
                            ids.push(id_counter);
                        }
                    }
                    id_counter += 1;
                }

                // Block Win + 0-9
                for vk in 0x30u32..=0x39u32 {
                    unsafe {
                        if RegisterHotKey(Some(hwnd), id_counter, MOD_WIN | MOD_NOREPEAT, vk)
                            .is_ok()
                        {
                            ids.push(id_counter);
                        }
                    }
                    id_counter += 1;
                }

                // Block special keys
                let special_keys = [0x20u32, 0x0D, 0x09, 0x1B, 0x2C]; // Space, Enter, Tab, Esc, PrintScreen
                for vk in special_keys {
                    unsafe {
                        if RegisterHotKey(Some(hwnd), id_counter, MOD_WIN | MOD_NOREPEAT, vk)
                            .is_ok()
                        {
                            ids.push(id_counter);
                        }
                    }
                    id_counter += 1;
                }
                println!("Recording mode ON: Blocked {} Win+ combinations", ids.len());
            }
        }
    } else {
        // Unregister all blocked hotkeys
        if let Some(window) = app_handle.get_webview_window("main") {
            if let Ok(hwnd_raw) = window.hwnd() {
                let hwnd = HWND(hwnd_raw.0);
                for id in ids.drain(..) {
                    unsafe {
                        let _ = UnregisterHotKey(Some(hwnd), id);
                    }
                }
                println!("Recording mode OFF: Released blocked hotkeys");
            }
        }
    }

    Ok(())
}

// Low-level Keyboard Hook Procedure
#[cfg(target_os = "windows")]
pub unsafe extern "system" fn keyboard_proc(
    n_code: i32,
    w_param: WPARAM,
    l_param: LPARAM,
) -> LRESULT {
    let msg = w_param.0 as u32;
    let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
    let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;

    if n_code >= 0 && (is_down || is_up) {
        let kbd_struct = *(l_param.0 as *const KBDLLHOOKSTRUCT);
        let vk = kbd_struct.vkCode;

        // Handle Recording Mode - Black Hole Logic
        if IS_RECORDING.load(Ordering::SeqCst) {
            let ctrl_down = GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000 != 0;
            let shift_down = GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000 != 0;
            let alt_down = GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000 != 0;
            let win_down = (GetAsyncKeyState(VK_LWIN.0 as i32) as u16 & 0x8000 != 0)
                || (GetAsyncKeyState(VK_RWIN.0 as i32) as u16 & 0x8000 != 0);

            // ESC to cancel
            if vk == 0x1B && is_down {
                IS_RECORDING.store(false, Ordering::SeqCst);
                if let Some(handle) = GLOBAL_APP_HANDLE.get() {
                    let _ = handle.emit("recording-cancelled", ());
                }
                return CallNextHookEx(None, n_code, w_param, l_param);
            }

            let is_win = vk == 0x5B || vk == 0x5C;
            let is_other_modifier = (vk >= 0x10 && vk <= 0x12) || (vk >= 0xA0 && vk <= 0xA5);

            if is_other_modifier {
                return CallNextHookEx(None, n_code, w_param, l_param);
            }

            if !is_win && is_down {
                if let Some(handle) = GLOBAL_APP_HANDLE.get() {
                    if is_recording_clear_key(vk) {
                        let _ = handle.emit("hotkey-recorded", String::new());
                        IS_RECORDING.store(false, Ordering::SeqCst);
                        return LRESULT(1);
                    }

                    let key_name = recorded_key_name(vk);

                    let final_hotkey = format!(
                        "{}{}{}{}{}",
                        if ctrl_down { "Ctrl+" } else { "" },
                        if shift_down { "Shift+" } else { "" },
                        if alt_down { "Alt+" } else { "" },
                        if win_down { "Win+" } else { "" },
                        key_name
                    );

                    println!("Recorded Hotkey: {}", final_hotkey);
                    let _ = handle.emit("hotkey-recorded", final_hotkey);
                    IS_RECORDING.store(false, Ordering::SeqCst);
                }
            }
            return LRESULT(1);
        }

        // 3. Global Paste Sound Trigger (Ctrl+V)
        {
            let ctrl_down = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
            let alt_down = (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
            let shift_down = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
            let win_down = (GetAsyncKeyState(VK_LWIN.0 as i32) as u16 & 0x8000 != 0)
                || (GetAsyncKeyState(VK_RWIN.0 as i32) as u16 & 0x8000 != 0);

            // Injected keystrokes are skipped: TieZ's own synthetic Ctrl+V already
            // schedules this sound (clipboard_ops::schedule_paste_sound).
            let injected = kbd_struct.flags.0 & 0x10 != 0; // LLKHF_INJECTED
            if vk == 0x56 && ctrl_down && !alt_down && !shift_down && !win_down && !injected {
                if is_down {
                    if let Some(handle) = GLOBAL_APP_HANDLE.get() {
                        let settings = handle.state::<SettingsState>();
                        if settings.sound_enabled.load(Ordering::Relaxed) {
                            // Played natively, not by the WebView, so it keeps
                            // working while light mode has destroyed the UI.
                            std::thread::spawn(move || {
                                crate::services::ui_sound::play_ui_sound(handle, "paste");
                            });
                        }
                    }
                }
            }
        }

        // 4. Quick Paste by Modifier+Number
        {
            if is_up
                && matches!(
                    vk,
                    0x11 | 0xA2 | 0xA3 | 0x12 | 0xA4 | 0xA5 | 0x10 | 0xA0 | 0xA1 | 0x5B | 0x5C
                )
            {
                QUICK_PASTE_DIGIT_MASK.store(0, Ordering::SeqCst);
            }

            if let Some(index) = quick_paste_index_from_vk(vk) {
                let bit = 1u32 << index;

                if is_up {
                    let pressed_mask = QUICK_PASTE_DIGIT_MASK.fetch_and(!bit, Ordering::SeqCst);
                    if pressed_mask & bit != 0 {
                        return LRESULT(1);
                    }
                }

                if is_down {
                    let ctrl_down = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                    let alt_down = (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
                    let shift_down = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
                    let win_down = (GetAsyncKeyState(VK_LWIN.0 as i32) as u16 & 0x8000 != 0)
                        || (GetAsyncKeyState(VK_RWIN.0 as i32) as u16 & 0x8000 != 0);
                    let quick_paste_modifier = quick_paste_modifier_from_settings();
                    if quick_paste_modifier_active(
                        &quick_paste_modifier,
                        ctrl_down,
                        alt_down,
                        shift_down,
                        win_down,
                    )
                {
                    let pressed_mask = QUICK_PASTE_DIGIT_MASK.fetch_or(bit, Ordering::SeqCst);
                    if pressed_mask & bit != 0 {
                        return LRESULT(1);
                    }

                    if let Some(handle) = GLOBAL_APP_HANDLE.get() {
                        let handle_clone = handle.clone();
                        tauri::async_runtime::spawn(async move {
                            if let Err(err) =
                                crate::services::clipboard_ops::paste_history_item_by_index(
                                    handle_clone,
                                    index,
                                )
                                .await
                            {
                                eprintln!(
                                    "[ERROR] Quick paste by {}+{} failed: {}",
                                    quick_paste_modifier,
                                    index + 1,
                                    err
                                );
                            }
                        });
                    }

                    return LRESULT(1);
                    }
                }
            }
        }

        // 5. Global Navigation Keys (Up/Down, Enter, Delete, Esc)
        if NAVIGATION_ENABLED.load(Ordering::SeqCst) && !IS_RECORDING.load(Ordering::SeqCst) {
            // Never take keys for a window that isn't on screen, whatever the
            // flags say: a stale one left Esc dead in every app (#258).
            let main_hwnd_raw = MAIN_HWND.load(Ordering::Relaxed);
            if IS_HIDDEN.load(Ordering::Relaxed)
                || (main_hwnd_raw != 0
                    && !WindowExt::is_window_visible(HWND(main_hwnd_raw as *mut _)))
            {
                return CallNextHookEx(None, n_code, w_param, l_param);
            }
            let allow_navigation = if let Some(handle) = GLOBAL_APP_HANDLE.get() {
                let settings = handle.state::<SettingsState>();
                settings.arrow_key_selection.load(Ordering::Relaxed)
            } else {
                true
            };

            let is_escape = vk == 0x1B;
            // Esc closes the visible window even with arrow-key selection off;
            // that setting is about Up/Down/Enter. From #172.
            if !allow_navigation && !is_escape {
                return CallNextHookEx(None, n_code, w_param, l_param);
            }

            let is_navigation_key =
                vk == 0x26 || vk == 0x28 || vk == 0x0D || vk == 0x2E || is_escape;
            // Enter pastes, Shift+Enter copies and Delete removes the selected
            // entry: all only after Up/Down selected one, so they never reach
            // the app in front by surprise.
            let needs_selection = vk == 0x0D || vk == 0x2E;

            if is_navigation_key && is_down {
                // Only Enter requires navigation mode to be active
                // Escape can always close the window when it's visible
                if needs_selection && !NAVIGATION_MODE_ACTIVE.load(Ordering::Relaxed) {
                    return CallNextHookEx(None, n_code, w_param, l_param);
                }
                // Only the page knows where the caret is in the search text.
                if vk == 0x2E && SEARCH_FOCUSED.load(Ordering::SeqCst) {
                    return CallNextHookEx(None, n_code, w_param, l_param);
                }
                let ctrl_down = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                let alt_down = (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
                let win_down = (GetAsyncKeyState(VK_LWIN.0 as i32) as u16 & 0x8000 != 0)
                    || (GetAsyncKeyState(VK_RWIN.0 as i32) as u16 & 0x8000 != 0);

                let shift_down = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;

                if !ctrl_down && !alt_down && !win_down {
                    if let Some(handle) = GLOBAL_APP_HANDLE.get() {
                        // The page closes its open menu; the window stays.
                        // It can't wait for the key itself: the window
                        // usually has no keyboard focus. Cleared here, so if
                        // the page doesn't answer, the next Esc hides it.
                        if is_escape && MENU_OPEN.swap(false, Ordering::SeqCst) {
                            let _ = handle.emit("navigation-action", "close-menu");
                            return LRESULT(1);
                        }
                        let action = match vk {
                            0x26 => "up",
                            0x28 => "down",
                            0x0D if shift_down => "copy",
                            0x0D => "enter",
                            0x2E => "delete",
                            0x1B => "escape",
                            _ => "",
                        };

                        if !action.is_empty() {
                            if vk == 0x26 || vk == 0x28 {
                                NAVIGATION_MODE_ACTIVE.store(true, Ordering::Relaxed);
                            } else if vk == 0x1B {
                                NAVIGATION_MODE_ACTIVE.store(false, Ordering::Relaxed);
                            }
                            if action == "escape" {
                                let handle_clone = handle.clone();
                                tauri::async_runtime::spawn(async move {
                                    let _ = handle_clone.emit("navigation-action", "escape");
                                    toggle_window(&handle_clone);
                                });
                            } else {
                                let _ = handle.emit("navigation-action", action);
                            }
                            return LRESULT(1);
                        }
                    }
                }
            }
        }
    }
    CallNextHookEx(None, n_code, w_param, l_param)
}

// Low-level Mouse Hook Procedure
#[cfg(target_os = "windows")]
pub unsafe extern "system" fn mouse_proc(n_code: i32, w_param: WPARAM, l_param: LPARAM) -> LRESULT {
    if n_code >= 0 {
        let msg = w_param.0 as u32;
        if msg == WM_MOUSEWHEEL || msg == WM_MOUSEHWHEEL {
            let main = HWND(MAIN_HWND.load(Ordering::Relaxed) as *mut _);
            if !main.0.is_null()
                && WindowExt::is_window_visible(main)
                && wheel::forward_if_needed(main, msg, &*(l_param.0 as *const MSLLHOOKSTRUCT))
            {
                return LRESULT(1);
            }
        }
        if msg == WM_MBUTTONDOWN
            || msg == WM_LBUTTONDOWN
            || msg == WM_RBUTTONDOWN
            || msg == windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONUP
            || msg == windows::Win32::UI::WindowsAndMessaging::WM_RBUTTONUP
        {
            // Track mouse state globally
            if msg == WM_LBUTTONDOWN || msg == WM_RBUTTONDOWN {
                IS_MOUSE_BUTTON_DOWN.store(true, Ordering::SeqCst);
            } else if msg == windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONUP
                || msg == windows::Win32::UI::WindowsAndMessaging::WM_RBUTTONUP
            {
                IS_MOUSE_BUTTON_DOWN.store(false, Ordering::SeqCst);
                return CallNextHookEx(None, n_code, w_param, l_param); // Return early for up events
            }

            // Handle Recording Mode
            if IS_RECORDING.load(Ordering::SeqCst) && msg == WM_MBUTTONDOWN {
                IS_RECORDING.store(false, Ordering::SeqCst);
                if let Some(handle) = GLOBAL_APP_HANDLE.get() {
                    let _ = handle.emit("hotkey-recorded", "MouseMiddle");
                }
                return LRESULT(1);
            }

            // Click Elsewhere to Hide Logic
            // Only plain Win32 calls in here; the reaction runs on its own
            // thread, since hiding waits on the main thread and sleeps.
            if msg == WM_LBUTTONDOWN || msg == WM_RBUTTONDOWN {
                let main_hwnd_raw = MAIN_HWND.load(Ordering::Relaxed);
                let main_hwnd = HWND(main_hwnd_raw as *mut _);
                if let Some(handle) = GLOBAL_APP_HANDLE.get() {
                    if main_hwnd_raw != 0
                        && !is_blur_ignored()
                        && WindowExt::is_window_visible(main_hwnd)
                    {
                        let mouse_struct = *(l_param.0 as *const MSLLHOOKSTRUCT);
                        let point = mouse_struct.pt;
                        let mut rect = RECT::default();
                        let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(
                            main_hwnd, &mut rect,
                        );

                        // Boundary check: Is point outside the rect? (with 5px margin of safety)
                        let margin = 5;
                        let is_outside = point.x < rect.left - margin
                            || point.x > rect.right + margin
                            || point.y < rect.top - margin
                            || point.y > rect.bottom + margin;

                        if is_outside {
                            let handle = handle.clone();
                            std::thread::spawn(move || {
                                if WINDOW_PINNED.load(Ordering::Relaxed) {
                                    // Pinned: Just reset focusable state to ensure we don't retain focus
                                    if let Some(window) = handle.get_webview_window("main") {
                                        let _ = window.set_focusable(false);
                                    }
                                } else {
                                    // Not hide_window_cmd: by now the click has
                                    // focused what was clicked, and restoring the
                                    // previous app would pull focus away from it.
                                    let _ = hide_window_on_resign(handle);
                                }
                            });
                        }
                    }
                }
            }

            // Handle configured middle mouse hotkey
            if msg == WM_MBUTTONDOWN {
                let current = HOTKEY_STRING.lock().unwrap().to_lowercase();
                if current == "mousemiddle" || current == "mbutton" {
                    // Off the hook: after light mode the toggle rebuilds the
                    // WebView, and blocking here stalls every mouse event
                    // system-wide (Windows drops hooks that keep timing out).
                    if let Some(handle) = GLOBAL_APP_HANDLE.get() {
                        let handle = handle.clone();
                        std::thread::spawn(move || toggle_window(&handle));
                    }
                    return LRESULT(1);
                }
            }
        }
    }

    CallNextHookEx(None, n_code, w_param, l_param)
}

#[derive(Debug, Clone, Copy)]
struct HookHotkey {
    vk: u32,
    ctrl: bool,
    shift: bool,
    alt: bool,
    win: bool,
}

/// The name a recorded key is saved under: one the shortcut parser
/// (global-hotkey) and parse_hotkey_for_hook both read. "Plus" for the =/+ key
/// and "Key_96" for the number pad were neither, so those keys couldn't be set.
pub(crate) fn recorded_key_name(vk: u32) -> String {
    match vk {
        0x20 => "Space".to_string(),
        0x0D => "Enter".to_string(),
        0x09 => "Tab".to_string(),
        0x2D => "Insert".to_string(),
        0x21 => "PageUp".to_string(),
        0x22 => "PageDown".to_string(),
        0x23 => "End".to_string(),
        0x24 => "Home".to_string(),
        0x25 => "Left".to_string(),
        0x26 => "Up".to_string(),
        0x27 => "Right".to_string(),
        0x28 => "Down".to_string(),
        0xBB => "=".to_string(),
        0xBC => "Comma".to_string(),
        0xBD => "Minus".to_string(),
        0xBE => "Period".to_string(),
        0xBF => "/".to_string(),
        0xC0 => "`".to_string(),
        0xBA => ";".to_string(),
        0xDB => "[".to_string(),
        0xDC => "\\".to_string(),
        0xDD => "]".to_string(),
        0xDE => "'".to_string(),
        k @ 0x60..=0x69 => format!("Numpad{}", k - 0x60),
        0x6A => "NumpadMultiply".to_string(),
        0x6B => "NumpadAdd".to_string(),
        0x6D => "NumpadSubtract".to_string(),
        0x6E => "NumpadDecimal".to_string(),
        0x6F => "NumpadDivide".to_string(),
        k if (0x70..=0x87).contains(&k) => format!("F{}", k - 0x6F),
        k if (0x30..=0x39).contains(&k) || (0x41..=0x5A).contains(&k) => {
            char::from_u32(k).unwrap().to_string()
        }
        _ => format!("Key_{}", vk),
    }
}

pub fn parse_hotkey_for_hook(hotkey: &str) -> Option<HookHotkey> {
    let parts: Vec<&str> = hotkey.split('+').collect();
    let mut vk = 0u32;
    let mut ctrl = false;
    let mut shift = false;
    let mut alt = false;
    let mut win = false;

    for part in parts {
        let part_upper = part.trim().to_uppercase();
        match part_upper.as_str() {
            "CTRL" | "CONTROL" => ctrl = true,
            "SHIFT" => shift = true,
            "ALT" | "MENU" => alt = true,
            "SUPER" | "WIN" | "COMMAND" | "META" => win = true,
            "SPACE" => vk = 0x20,
            "ENTER" | "RETURN" => vk = 0x0D,
            "TAB" => vk = 0x09,
            "BACKSPACE" => vk = 0x08,
            "DELETE" => vk = 0x2E,
            "INSERT" => vk = 0x2D,
            "PAGEUP" => vk = 0x21,
            "PAGEDOWN" => vk = 0x22,
            "END" => vk = 0x23,
            "HOME" => vk = 0x24,
            "LEFT" => vk = 0x25,
            "UP" => vk = 0x26,
            "RIGHT" => vk = 0x27,
            "DOWN" => vk = 0x28,
            "PLUS" | "=" => vk = 0xBB,
            "COMMA" | "," => vk = 0xBC,
            "MINUS" | "-" => vk = 0xBD,
            "PERIOD" | "." => vk = 0xBE,
            "/" | "SLASH" => vk = 0xBF,
            "`" | "TILDE" | "GRAVE" => vk = 0xC0,
            ";" | "SEMICOLON" => vk = 0xBA,
            "[" | "LBRACKET" => vk = 0xDB,
            "\\" | "BACKSLASH" => vk = 0xDC,
            "]" | "RBRACKET" => vk = 0xDD,
            "'" | "QUOTE" => vk = 0xDE,
            "NUMPADMULTIPLY" => vk = 0x6A,
            "NUMPADADD" => vk = 0x6B,
            "NUMPADSUBTRACT" => vk = 0x6D,
            "NUMPADDECIMAL" => vk = 0x6E,
            "NUMPADDIVIDE" => vk = 0x6F,
            key if key.len() == 7 && key.starts_with("NUMPAD") && key.as_bytes()[6].is_ascii_digit() => {
                vk = 0x60 + u32::from(key.as_bytes()[6] - b'0');
            }
            key if key.starts_with('F') && key.len() > 1 => {
                if let Ok(num) = key[1..].parse::<u32>() {
                    if (1..=24).contains(&num) {
                        vk = 0x6F + num;
                    }
                }
            }
            key => {
                if key.len() == 1 {
                    vk = key.chars().next().unwrap() as u32;
                }
            }
        }
    }

    if vk != 0 {
        Some(HookHotkey {
            vk,
            ctrl,
            shift,
            alt,
            win,
        })
    } else {
        None
    }
}

pub fn is_win_v_hotkey(hotkey: &str) -> bool {
    let parts: Vec<String> = hotkey
        .split('+')
        .map(|p| p.trim().to_uppercase())
        .filter(|p| !p.is_empty())
        .collect();

    if parts.is_empty() {
        return false;
    }

    let mut has_win = false;
    let mut has_v = false;

    for part in &parts {
        match part.as_str() {
            "WIN" | "SUPER" | "COMMAND" | "META" => has_win = true,
            "V" => has_v = true,
            _ => return false,
        }
    }

    has_win && has_v
}

#[cfg(test)]
mod tests {
    #[test]
    fn recorded_keys_can_be_registered() {
        use tauri_plugin_global_shortcut::Shortcut;
        // =/+ key, number pad digits and operators, and a few others.
        for vk in [0xBB, 0xBD, 0x60, 0x69, 0x6A, 0x6B, 0x6D, 0x6E, 0x6F, 0x41, 0x70, 0xDC] {
            let hotkey = format!("Ctrl+{}", super::recorded_key_name(vk));
            assert!(hotkey.parse::<Shortcut>().is_ok(), "{hotkey}");
            assert_eq!(super::parse_hotkey_for_hook(&hotkey).map(|h| h.vk), Some(vk), "{hotkey}");
        }
    }

    use super::is_recording_clear_key;

    #[test]
    fn recording_clear_keys_are_not_registered_as_shortcuts() {
        assert!(is_recording_clear_key(0x08));
        assert!(is_recording_clear_key(0x2E));
        assert!(!is_recording_clear_key(0x2D));
        assert!(!is_recording_clear_key(0x41));
    }
}
