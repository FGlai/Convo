//! The interactive HWND is deliberately clipped with SetWindowRgn. A separate
//! non-activating, input-transparent layered window supplies optional pixels
//! outside that region, without changing the desktop wallpaper or hit tests.
use super::*;
use windows_sys::Win32::{
    Foundation::{POINT, SIZE},
    Graphics::Gdi::{
        AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC,
        CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, SelectObject,
    },
};

const BACKDROP_ID: usize = 0x5358;

unsafe extern "system" fn sync_layer(
    hwnd: HWND,
    msg: u32,
    wp: usize,
    lp: isize,
    id: usize,
    data: usize,
) -> isize {
    unsafe {
        let layer = data as HWND;
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(hwnd, Some(sync_layer), id);
            ShowWindow(layer, SW_HIDE);
        }
        let result = DefSubclassProc(hwnd, msg, wp, lp);
        if matches!(msg, WM_WINDOWPOSCHANGED | WM_SHOWWINDOW | WM_SIZE) && IsWindow(hwnd) != 0 {
            position(hwnd, layer);
        }
        result
    }
}

fn position(main: HWND, layer: HWND) {
    unsafe {
        let mut rect = RECT::default();
        if IsIconic(main) != 0 || IsWindowVisible(main) == 0 || GetWindowRect(main, &mut rect) == 0
        {
            ShowWindow(layer, SW_HIDE);
            return;
        }
        // Keep both windows in the same z-order band when the user toggles pin.
        if (GetWindowLongPtrW(main, GWL_EXSTYLE) ^ GetWindowLongPtrW(layer, GWL_EXSTYLE))
            & WS_EX_TOPMOST as isize
            != 0
        {
            let top = GetWindowLongPtrW(main, GWL_EXSTYLE) & WS_EX_TOPMOST as isize != 0;
            SetWindowPos(
                layer,
                if top { HWND_TOPMOST } else { HWND_NOTOPMOST },
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOMOVE,
            );
        }
        SetWindowPos(
            layer,
            main,
            rect.left,
            rect.top,
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

pub struct Backdrop {
    main: HWND,
    layer: HWND,
}

impl Drop for Backdrop {
    fn drop(&mut self) {
        unsafe {
            RemoveWindowSubclass(self.main, Some(sync_layer), BACKDROP_ID);
            DestroyWindow(self.layer);
        }
    }
}

impl Shell {
    pub fn background_size(&self) -> Option<(u32, u32)> {
        let mut frame = RECT::default();
        unsafe {
            if self.desktop.is_none()
                || IsIconic(self.hwnd) != 0
                || GetWindowRect(self.hwnd, &mut frame) == 0
            {
                return None;
            }
        }
        let (w, h) = (frame.right - frame.left, frame.bottom - frame.top);
        (w > 0 && h > 0).then_some((w as u32, h as u32))
    }

    pub fn create_background(&self) -> Option<Backdrop> {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        unsafe {
            let layer = CreateWindowExW(
                WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                class.as_ptr(),
                std::ptr::null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                null_mut(),
                std::ptr::null(),
            );
            if layer.is_null() {
                return None;
            }
            if SetWindowSubclass(self.hwnd, Some(sync_layer), BACKDROP_ID, layer as usize) == 0 {
                DestroyWindow(layer);
                return None;
            }
            Some(Backdrop {
                main: self.hwnd,
                layer,
            })
        }
    }
}

impl Backdrop {
    pub fn paint(&self, (w, h): (u32, u32), pixels: &[u8], opacity: u8) -> bool {
        if w == 0
            || h == 0
            || w as u64 * h as u64 > 40_000_000
            || w as usize * h as usize * 4 != pixels.len()
        {
            return false;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32),
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = null_mut();
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            SourceConstantAlpha: opacity,
            ..Default::default()
        };
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return false;
            }
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() {
                DeleteDC(dc);
                return false;
            }
            let previous = SelectObject(dc, bitmap);
            let mut rect = RECT::default();
            let ok = if !previous.is_null()
                && !bits.is_null()
                && GetWindowRect(self.main, &mut rect) != 0
            {
                // Top-down 32-bit DIB rows are naturally DWORD aligned.
                std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u8>(), pixels.len());
                UpdateLayeredWindow(
                    self.layer,
                    null_mut(),
                    &POINT {
                        x: rect.left,
                        y: rect.top,
                    },
                    &SIZE {
                        cx: w as i32,
                        cy: h as i32,
                    },
                    dc,
                    &POINT::default(),
                    0,
                    &blend,
                    ULW_ALPHA,
                ) != 0
            } else {
                false
            };
            if !previous.is_null() {
                SelectObject(dc, previous);
            }
            DeleteObject(bitmap);
            DeleteDC(dc);
            if ok {
                position(self.main, self.layer);
            }
            ok
        }
    }
}
