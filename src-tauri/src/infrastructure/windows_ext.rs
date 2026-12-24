use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentProcessId};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
    VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GetForegroundWindow, GetTopWindow, GetWindow, GetWindowLongPtrW,
    GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible, MessageBoxW, SetForegroundWindow, SetWindowPos, ShowWindow, HWND_NOTOPMOST,
    HWND_TOPMOST, MB_ICONERROR, MB_OK, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    GWL_EXSTYLE, GW_HWNDNEXT, SW_RESTORE, SW_SHOWNA, WS_EX_TOPMOST,
};

fn overlaps(a: &RECT, b: &RECT) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

/// 安全封装的窗口辅助工具
pub struct WindowExt;

impl WindowExt {
    /// 获取当前前台窗口句柄
    pub fn get_foreground_window() -> HWND {
        unsafe { GetForegroundWindow() }
    }

    /// 检查窗口是否可见
    pub fn is_window_visible(hwnd: HWND) -> bool {
        unsafe { IsWindowVisible(hwnd).as_bool() }
    }

    /// 获取窗口矩形区域
    pub fn get_window_rect(hwnd: HWND) -> Option<RECT> {
        let mut rect = RECT::default();
        unsafe {
            if GetWindowRect(hwnd, &mut rect).is_ok() {
                Some(rect)
            } else {
                None
            }
        }
    }

    /// 释放所有修饰键（Ctrl/Alt/Shift/Win），防止按键卡住
    pub fn release_modifier_keys() {
        unsafe {
            let dummy_vk = VIRTUAL_KEY(0xFF);
            let inputs = [
                Self::create_key_input(dummy_vk, false),
                Self::create_key_input(dummy_vk, true),
                Self::create_key_input(VK_LWIN, true),
                Self::create_key_input(VK_RWIN, true),
                Self::create_key_input(VK_CONTROL, true),
                Self::create_key_input(VK_MENU, true),
                Self::create_key_input(VK_SHIFT, true),
            ];
            SendInput(&inputs, core::mem::size_of::<INPUT>() as i32);
        }
    }

    /// 强力恢复窗口焦点（处理跨线程输入附加）
    pub fn force_focus_window(hwnd: HWND) {
        if hwnd.0.is_null() {
            return;
        }

        unsafe {
            if !IsWindowVisible(hwnd).as_bool() {
                return;
            }
            let should_restore = IsIconic(hwnd).as_bool();

            let fg_hwnd = GetForegroundWindow();
            if fg_hwnd != hwnd {
                let fg_thread_id = GetWindowThreadProcessId(fg_hwnd, None);
                let target_thread_id = GetWindowThreadProcessId(hwnd, None);

                if fg_thread_id != 0 && target_thread_id != 0 && fg_thread_id != target_thread_id {
                    let _ = AttachThreadInput(fg_thread_id, target_thread_id, true);
                    let _ = SetForegroundWindow(hwnd);
                    if should_restore {
                        let _ = ShowWindow(hwnd, SW_RESTORE);
                    }
                    let _ = BringWindowToTop(hwnd);
                    let _ = AttachThreadInput(fg_thread_id, target_thread_id, false);
                } else {
                    let _ = SetForegroundWindow(hwnd);
                    if should_restore {
                        let _ = ShowWindow(hwnd, SW_RESTORE);
                    }
                    let _ = BringWindowToTop(hwnd);
                }
            }
        }
    }

    /// Turn always-on-top on or off without activating the window. Tauri's
    /// set_always_on_top re-shows the window with SW_SHOW, which takes focus
    /// from whatever the user is typing in (and ends an Explorer rename).
    pub fn set_topmost_no_activate(hwnd: HWND, topmost: bool) {
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                Some(if topmost {
                    HWND_TOPMOST
                } else {
                    HWND_NOTOPMOST
                }),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    /// 无感显示置顶窗口（不夺取焦点）
    pub fn show_window_no_activate(hwnd: HWND) {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNA);
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW | SWP_NOACTIVATE,
            );
        }
    }

    /// A top-most window of the app in front that lies over `hwnd`, such as
    /// Excel's filter panel. A normal window can't come above it (#257).
    pub fn is_under_front_app_popup(hwnd: HWND) -> bool {
        let Some(own) = Self::get_window_rect(hwnd) else {
            return false;
        };
        unsafe {
            let mut front_pid = 0u32;
            GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut front_pid));
            if front_pid == 0 || front_pid == GetCurrentProcessId() {
                return false;
            }
            // Top-most windows come first in the z-order; stop at the first
            // normal one. The count guards against a list that changes meanwhile.
            let mut next = GetTopWindow(None);
            for _ in 0..500 {
                let Ok(window) = next else { return false };
                if GetWindowLongPtrW(window, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize == 0 {
                    return false;
                }
                let mut pid = 0u32;
                GetWindowThreadProcessId(window, Some(&mut pid));
                if pid == front_pid
                    && IsWindowVisible(window).as_bool()
                    && Self::get_window_rect(window).is_some_and(|rect| overlaps(&own, &rect))
                {
                    return true;
                }
                next = GetWindow(window, GW_HWNDNEXT);
            }
            false
        }
    }

    /// End a temporary top-most state behind `front`, the window the user just
    /// switched to: HWND_NOTOPMOST alone would leave `hwnd` above it.
    pub fn drop_topmost_behind(hwnd: HWND, front: HWND) {
        Self::set_topmost_no_activate(hwnd, false);
        unsafe {
            let front_is_topmost =
                GetWindowLongPtrW(front, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0;
            if !front_is_topmost {
                let _ = SetWindowPos(
                    hwnd,
                    Some(front),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }

    /// 无激活显示普通窗口（不置顶）
    pub fn show_window_no_activate_normal(hwnd: HWND) {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNA);
            // Bring to front without activation by temporarily toggling TOPMOST.
            // Back with HWND_NOTOPMOST: HWND_TOP (None) keeps the window
            // top-most, so an unpinned window stayed above every app.
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW | SWP_NOACTIVATE,
            );
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_NOTOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW | SWP_NOACTIVATE,
            );
        }
    }

    /// 弹出错误消息框
    pub fn show_error_box(title: &str, msg: &str) {
        use windows::core::PCWSTR;
        let title_w: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        let msg_w: Vec<u16> = msg.encode_utf16().chain(std::iter::once(0)).collect();

        unsafe {
            let _ = MessageBoxW(
                None,
                PCWSTR(msg_w.as_ptr()),
                PCWSTR(title_w.as_ptr()),
                MB_ICONERROR | MB_OK,
            );
        }
    }

    fn create_key_input(vk: VIRTUAL_KEY, is_up: bool) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    dwFlags: if is_up {
                        KEYEVENTF_KEYUP
                    } else {
                        windows::Win32::UI::Input::KeyboardAndMouse::KEYBD_EVENT_FLAGS(0)
                    },
                    ..Default::default()
                },
            },
        }
    }
}
