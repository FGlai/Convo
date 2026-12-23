mod backdrop;
pub use backdrop::Backdrop;
mod desktop;
pub use desktop::Mask;

use gpui_kit::{App, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::ptr::null_mut;
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
    System::Threading::GetCurrentThreadId,
    UI::{
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::*,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

const BAR_SUBCLASS: usize = 0x5356;
const BAR_HEIGHT: f32 = 148.;

// Only installed for the lifetime of the compact command bar. No Rust
// references are kept by Windows. Forward GPUI's handling first so its
// minimum width and DPI-dependent border sizes remain in effect.
unsafe extern "system" fn bar_sizes(
    hwnd: HWND,
    msg: u32,
    w: usize,
    l: isize,
    id: usize,
    _: usize,
) -> isize {
    unsafe {
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(hwnd, Some(bar_sizes), id);
        }
        if msg == WM_SYSCOMMAND && w & 0xfff0 == SC_MAXIMIZE as usize {
            return 0;
        }
        let result = DefSubclassProc(hwnd, msg, w, l);
        if msg == WM_GETMINMAXINFO && l != 0 {
            // Windows guarantees lParam is a writable MINMAXINFO for this message.
            let info = &mut *(l as *mut MINMAXINFO);
            let height = (BAR_HEIGHT * GetDpiForWindow(hwnd).max(96) as f32 / 96.).round() as i32;
            info.ptMinTrackSize.y = height;
            info.ptMaxTrackSize.y = height;
            return 0;
        }
        result
    }
}

#[derive(Clone, Copy)]
pub enum Hotkey {
    Toggle,
    PassThrough,
}

/// Keep the normal frame as well as the zoom state. SetWindowPos alone on a
/// maximized HWND would change the visible size but leave WS_MAXIMIZE set.
#[derive(Clone, Copy)]
struct WindowFrame {
    bounds: RECT,
    maximized: bool,
}

impl WindowFrame {
    fn capture(hwnd: HWND) -> Option<Self> {
        unsafe {
            let maximized = IsZoomed(hwnd) != 0;
            if maximized {
                ShowWindow(hwnd, SW_RESTORE);
            }
            let mut bounds = RECT::default();
            if IsZoomed(hwnd) != 0 || GetWindowRect(hwnd, &mut bounds) == 0 {
                if maximized {
                    ShowWindow(hwnd, SW_MAXIMIZE);
                }
                return None;
            }
            Some(Self { bounds, maximized })
        }
    }

    fn restore_zoom(self, hwnd: HWND) {
        if self.maximized {
            unsafe { ShowWindow(hwnd, SW_MAXIMIZE) };
        }
    }
}

pub struct Shell {
    hwnd: HWND,
    pub desktop: Option<desktop::Desktop>,
    pub pinned: bool,
    pub pass: bool,
    pub can_pass: bool,
    pub can_toggle: bool,
    pub compact: bool,
    saved: Option<RECT>,
    expanded: Option<WindowFrame>,
    bar_bounds: Option<RECT>,
    hotkey_thread: u32,
}

impl Shell {
    pub fn new(window: &Window, pin: bool) -> (Self, async_channel::Receiver<Hotkey>) {
        let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window)
            .expect("Win32 window")
            .as_raw()
        else {
            unreachable!()
        };
        let hwnd = handle.hwnd.get() as HWND;
        let (sender, receiver) = async_channel::bounded(4);
        let (ready, init) = std::sync::mpsc::sync_channel(1);
        // RegisterHotKey is scoped to this thread. Standard Windows messages
        // keep working even while the GPUI window is hidden or click-through.
        std::thread::spawn(move || unsafe {
            let modifiers = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
            let toggle = RegisterHotKey(null_mut(), 1, modifiers, VK_SPACE as u32) != 0;
            let pass = RegisterHotKey(null_mut(), 2, modifiers, b'X' as u32) != 0;
            let mut msg = MSG::default();
            PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE);
            if ready.send((GetCurrentThreadId(), toggle, pass)).is_err() {
                return;
            }
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                if msg.message == WM_HOTKEY {
                    let _ = sender.try_send(if msg.wParam == 1 {
                        Hotkey::Toggle
                    } else {
                        Hotkey::PassThrough
                    });
                }
            }
            UnregisterHotKey(null_mut(), 1);
            UnregisterHotKey(null_mut(), 2);
        });
        let (hotkey_thread, can_toggle, can_pass) = init.recv().unwrap_or_default();
        let mut shell = Self {
            hwnd,
            desktop: None,
            pinned: false,
            pass: false,
            can_pass,
            can_toggle,
            compact: false,
            saved: None,
            expanded: None,
            bar_bounds: None,
            hotkey_thread,
        };
        shell.set_pin(pin);
        (shell, receiver)
    }

    pub fn set_pin(&mut self, on: bool) -> bool {
        unsafe {
            if SetWindowPos(
                self.hwnd,
                if on { HWND_TOPMOST } else { HWND_NOTOPMOST },
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            ) == 0
            {
                return false;
            }
            self.pinned = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) & (WS_EX_TOPMOST as isize) != 0;
        }
        self.pinned == on
    }

    pub fn toggle_pass(&mut self) -> Result<&'static str, &'static str> {
        if !self.can_pass {
            return Err("Ctrl + Alt + X 已被占用，无法启用穿透。");
        }
        unsafe {
            let style = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let bits = (WS_EX_TRANSPARENT | WS_EX_LAYERED) as isize;
            let next = if self.pass {
                style & !bits
            } else {
                style | bits
            };
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, next);
            if GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) & bits != next & bits
                || (!self.pass && SetLayeredWindowAttributes(self.hwnd, 0, 224, LWA_ALPHA) == 0)
            {
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, style);
                return Err("系统不支持此窗口的穿透样式。");
            }
            SetWindowPos(
                self.hwnd,
                null_mut(),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            self.pass = !self.pass;
        }
        Ok(if self.pass {
            "鼠标穿透已开启 · Ctrl + Alt + X 恢复"
        } else {
            "已恢复鼠标交互"
        })
    }

    pub fn toggle_visibility(&mut self) {
        unsafe {
            if IsWindowVisible(self.hwnd) != 0 && IsIconic(self.hwnd) == 0 {
                ShowWindowAsync(self.hwnd, SW_HIDE);
            } else {
                if self.pass {
                    let _ = self.toggle_pass();
                }
                ShowWindowAsync(self.hwnd, SW_RESTORE);
                SetForegroundWindow(self.hwnd);
            }
        }
    }
    pub fn zoom(&self) {
        unsafe {
            ShowWindowAsync(
                self.hwnd,
                if IsZoomed(self.hwnd) != 0 {
                    SW_RESTORE
                } else {
                    SW_MAXIMIZE
                },
            );
        }
    }

    pub fn is_bar(&self) -> bool {
        self.expanded.is_some()
    }

    /// Collapse the same HWND to an always-available prompt. Keep the prior
    /// workspace geometry separate from the compact/desktop toggle.
    pub fn toggle_bar(&mut self, window: &mut Window, cx: &mut App) -> bool {
        if self.desktop.is_some() {
            return false;
        }
        unsafe {
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(
                MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST),
                &mut info,
            ) == 0
            {
                return false;
            }
            let Some(frame) = WindowFrame::capture(self.hwnd) else {
                return false;
            };
            let w = info.rcWork;
            let dpi = GetDpiForWindow(self.hwnd).max(96) as f32 / 96.;
            let dest = self.expanded.map(|saved| saved.bounds).unwrap_or_else(|| {
                let width = self
                    .bar_bounds
                    .map_or((552. * dpi) as i32, |b| b.right - b.left)
                    .min(w.right - w.left);
                let height = (BAR_HEIGHT * dpi).round() as i32;
                let left = if let Some(b) = self.bar_bounds {
                    b.left.min(w.right - width)
                } else if self.compact {
                    w.right - width - (20. * dpi) as i32
                } else {
                    (w.right + w.left - width) / 2
                }
                .max(w.left);
                let top = self
                    .bar_bounds
                    .map_or(w.top + (20. * dpi) as i32, |b| b.top)
                    .min(w.bottom - height)
                    .max(w.top);
                RECT {
                    left,
                    top,
                    right: left + width,
                    bottom: top + height,
                }
            });
            let opening = !self.is_bar();
            if opening {
                if SetWindowSubclass(self.hwnd, Some(bar_sizes), BAR_SUBCLASS, 0) == 0 {
                    frame.restore_zoom(self.hwnd);
                    return false;
                }
            } else if RemoveWindowSubclass(self.hwnd, Some(bar_sizes), BAR_SUBCLASS) == 0 {
                return false;
            }
            if SetWindowPos(
                self.hwnd,
                null_mut(),
                dest.left,
                dest.top,
                dest.right - dest.left,
                dest.bottom - dest.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            ) == 0
            {
                if opening {
                    RemoveWindowSubclass(self.hwnd, Some(bar_sizes), BAR_SUBCLASS);
                    frame.restore_zoom(self.hwnd);
                } else {
                    SetWindowSubclass(self.hwnd, Some(bar_sizes), BAR_SUBCLASS, 0);
                }
                return false;
            }
            if let Some(saved) = self.expanded.take() {
                self.bar_bounds = Some(frame.bounds);
                saved.restore_zoom(self.hwnd);
            } else {
                self.expanded = Some(frame);
            }
            window.bounds_changed(cx);
            true
        }
    }

    pub fn toggle_compact(&mut self, window: &mut Window, cx: &mut App) -> bool {
        unsafe {
            let mut frame = RECT::default();
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(
                MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST),
                &mut info,
            ) == 0
                || GetWindowRect(self.hwnd, &mut frame) == 0
            {
                return false;
            }
            if IsZoomed(self.hwnd) != 0 {
                return false;
            }
            let w = info.rcWork;
            let dpi = GetDpiForWindow(self.hwnd).max(96) as f32 / 96.;
            let dest = if let Some(bounds) = self.saved {
                bounds
            } else {
                let pad = (20. * dpi) as i32;
                let width = ((532. * dpi) as i32).min(w.right - w.left - 2 * pad);
                let height = ((772. * dpi) as i32).min(w.bottom - w.top - 2 * pad);
                RECT {
                    left: w.right - pad - width,
                    top: w.top + pad,
                    right: w.right - pad,
                    bottom: w.top + pad + height,
                }
            };
            if SetWindowPos(
                self.hwnd,
                null_mut(),
                dest.left,
                dest.top,
                dest.right - dest.left,
                dest.bottom - dest.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            ) == 0
            {
                return false;
            }
            self.saved = if self.compact { None } else { Some(frame) };
            self.compact = !self.compact;
            // A synchronous WM_SIZE can arrive during a GPUI borrow.
            window.bounds_changed(cx);
            true
        }
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        if self.is_bar() {
            unsafe {
                RemoveWindowSubclass(self.hwnd, Some(bar_sizes), BAR_SUBCLASS);
            }
        }
        if self.hotkey_thread != 0 {
            unsafe {
                PostThreadMessageW(self.hotkey_thread, WM_QUIT, 0, 0);
            }
        }
    }
}

pub fn error_dialog(message: &str) {
    let title: Vec<_> = "Convo · 启动提示\0".encode_utf16().collect();
    let text: Vec<_> = message.encode_utf16().chain([0]).collect();
    unsafe {
        MessageBoxW(
            null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}
