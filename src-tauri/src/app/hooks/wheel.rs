//! The mouse wheel over TieZ on Windows (#1, #289, #291).
//!
//! TieZ opens without taking focus, so Windows gives it the wheel only when
//! "scroll inactive windows" is on, and even then some apps in front keep it:
//! the list stands still and the app behind scrolls. The mouse hook sees every
//! wheel step, so it can hand them to the window under the pointer itself.
//!
//! It does so only when needed. The page reports wheel steps it gets
//! (`wheel_reached_page`, at most every 500 ms); while steps arrive on their
//! own nothing is changed.

// The hook is Windows-only; other systems only build and test the rules.
#![cfg_attr(not(target_os = "windows"), allow(dead_code))]

use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// Steps over TieZ the page has not confirmed before the hook takes over.
const UNCONFIRMED_STEPS: u32 = 3;
/// ...and the time it gets to confirm (a touchpad sends many small steps).
const CONFIRM_WITHIN_MS: u64 = 150;
/// How long a report counts: another app may have come to the front since.
const REPORT_VALID_MS: u64 = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    /// Not known yet: steps so far, and when the first one came.
    Unknown { steps: u32, since_ms: u64 },
    /// Windows delivers the wheel to TieZ; the page last said so then.
    Native { reported_ms: u64 },
    /// The hook hands each step over, until the window is hidden.
    Forward,
}

const UNKNOWN: Route = Route::Unknown { steps: 0, since_ms: 0 };

static ROUTE: Mutex<Route> = Mutex::new(UNKNOWN);

impl Route {
    /// The route after one more wheel step over TieZ.
    fn after_step(self, windows_routes_to_pointer: bool, now_ms: u64) -> Route {
        match self {
            Route::Unknown { .. } if !windows_routes_to_pointer => Route::Forward,
            Route::Unknown { steps: 0, .. } => Route::Unknown { steps: 1, since_ms: now_ms },
            Route::Unknown { steps, since_ms } => {
                let steps = steps + 1;
                if steps > UNCONFIRMED_STEPS && now_ms.saturating_sub(since_ms) >= CONFIRM_WITHIN_MS
                {
                    Route::Forward
                } else {
                    Route::Unknown { steps, since_ms }
                }
            }
            Route::Native { reported_ms }
                if now_ms.saturating_sub(reported_ms) > REPORT_VALID_MS =>
            {
                UNKNOWN.after_step(windows_routes_to_pointer, now_ms)
            }
            known => known,
        }
    }

    fn after_page_report(self, now_ms: u64) -> Route {
        match self {
            Route::Forward => Route::Forward,
            _ => Route::Native { reported_ms: now_ms },
        }
    }
}

fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// The window is hidden: another app may be in front the next time.
pub fn reset() {
    if let Ok(mut route) = ROUTE.lock() {
        *route = UNKNOWN;
    }
}

#[tauri::command]
pub fn wheel_reached_page() {
    if let Ok(mut route) = ROUTE.lock() {
        *route = route.after_page_report(now_ms());
    }
}

/// One wheel step from the mouse hook. True when it was handed to TieZ and
/// must not go on to the app in front.
#[cfg(target_os = "windows")]
pub unsafe fn forward_if_needed(
    main: windows::Win32::Foundation::HWND,
    msg: u32,
    mouse: &windows::Win32::UI::WindowsAndMessaging::MSLLHOOKSTRUCT,
) -> bool {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_SHIFT};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetAncestor, PostMessageW, WindowFromPoint, GA_ROOT,
    };

    let under_pointer = WindowFromPoint(mouse.pt);
    if under_pointer.0.is_null() || GetAncestor(under_pointer, GA_ROOT) != main {
        return false;
    }
    // Never wait in a low-level hook: it would stall the mouse everywhere.
    let Ok(mut route) = ROUTE.try_lock() else {
        return false;
    };
    let routes_to_pointer = *route == Route::Forward || windows_routes_to_pointer();
    *route = route.after_step(routes_to_pointer, now_ms());
    if *route != Route::Forward {
        return false;
    }
    drop(route);

    const MK_SHIFT: usize = 0x0004;
    const MK_CONTROL: usize = 0x0008;
    let held = |vk: u16| GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0;
    let mut keys = 0usize;
    if held(VK_SHIFT.0) {
        keys |= MK_SHIFT;
    }
    if held(VK_CONTROL.0) {
        keys |= MK_CONTROL;
    }
    // The high word of mouseData is the signed distance, as in the message.
    let wparam = WPARAM((mouse.mouseData & 0xFFFF_0000) as usize | keys);
    let point = ((mouse.pt.y as u16 as u32) << 16) | mouse.pt.x as u16 as u32;
    PostMessageW(Some(under_pointer), msg, wparam, LPARAM(point as i32 as isize)).is_ok()
}

/// Windows' "scroll inactive windows when hovering over them".
#[cfg(target_os = "windows")]
fn windows_routes_to_pointer() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, MOUSEWHEEL_ROUTING_MOUSE_POS, SPI_GETMOUSEWHEELROUTING,
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    };
    let mut routing = MOUSEWHEEL_ROUTING_MOUSE_POS;
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETMOUSEWHEELROUTING,
            0,
            Some(&mut routing as *mut u32 as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    routing == MOUSEWHEEL_ROUTING_MOUSE_POS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wheel_that_reaches_the_page_is_left_alone() {
        let mut route = UNKNOWN;
        for step in 0..200u64 {
            let time = 1000 + step * 40;
            route = route.after_step(true, time);
            if step % 13 == 0 {
                route = route.after_page_report(time + 5);
            }
            assert_ne!(route, Route::Forward);
        }
    }

    #[test]
    fn an_app_that_starts_to_keep_the_wheel_is_noticed() {
        let mut route = UNKNOWN.after_step(true, 1000).after_page_report(1010);
        for time in [9000, 9060, 9120, 9180] {
            assert_ne!(route, Route::Forward);
            route = route.after_step(true, time);
        }
        assert_eq!(route, Route::Forward);
    }

    #[test]
    fn steps_the_page_never_gets_are_taken_over() {
        let mut route = UNKNOWN;
        for time in [1000, 1060, 1120] {
            route = route.after_step(true, time);
            assert_ne!(route, Route::Forward);
        }
        assert_eq!(route.after_step(true, 1180), Route::Forward);
    }

    #[test]
    fn many_small_touchpad_steps_leave_the_page_time_to_answer() {
        let mut route = UNKNOWN;
        for time in 0..100 {
            route = route.after_step(true, 1000 + time);
        }
        assert_ne!(route, Route::Forward);
        assert_eq!(route.after_page_report(1101), Route::Native { reported_ms: 1101 });
    }

    #[test]
    fn with_the_windows_setting_off_the_first_step_is_taken_over() {
        let route = UNKNOWN.after_step(false, 1000);
        assert_eq!(route, Route::Forward);
        // Forwarded steps are reported too; that must not end the forwarding.
        assert_eq!(route.after_page_report(1010), Route::Forward);
    }
}
