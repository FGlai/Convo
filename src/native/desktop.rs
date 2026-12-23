use super::*;
use gpui_kit::{IntoElement, Pixels, Styled, WindowBackgroundAppearance, canvas};
use std::{cell::RefCell, rc::Rc};
use windows_sys::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, HRGN, RGN_OR, SetWindowRgn,
};

const DESKTOP_SUBCLASS: usize = 0x5357;
const FRAME: isize = (WS_CAPTION | WS_THICKFRAME | WS_MAXIMIZEBOX | WS_POPUP) as isize;

fn work_area(hwnd: HWND) -> Option<RECT> {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        (GetMonitorInfoW(monitor, &mut info) != 0).then_some(info.rcWork)
    }
}

fn position(hwnd: HWND, bounds: RECT) -> bool {
    unsafe {
        SetWindowPos(
            hwnd,
            null_mut(),
            bounds.left,
            bounds.top,
            bounds.right - bounds.left,
            bounds.bottom - bounds.top,
            SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOZORDER,
        ) != 0
    }
}

unsafe extern "system" fn desktop_proc(
    hwnd: HWND,
    message: u32,
    wparam: usize,
    lparam: isize,
    id: usize,
    _: usize,
) -> isize {
    unsafe {
        match message {
            WM_NCHITTEST => return HTCLIENT as isize,
            WM_SYSCOMMAND
                if matches!((wparam & 0xfff0) as u32, SC_MOVE | SC_MAXIMIZE | SC_SIZE) =>
            {
                return 0;
            }
            WM_NCDESTROY => {
                RemoveWindowSubclass(hwnd, Some(desktop_proc), id);
            }
            _ => {}
        }
        let result = DefSubclassProc(hwnd, message, wparam, lparam);
        if matches!(message, WM_DISPLAYCHANGE | WM_SETTINGCHANGE | WM_DPICHANGED)
            && IsIconic(hwnd) == 0
            && let Some(area) = work_area(hwnd)
        {
            position(hwnd, area);
        }
        result
    }
}

#[derive(PartialEq)]
struct Shape {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    diameter: i32,
}

struct Region(HRGN);

impl Drop for Region {
    fn drop(&mut self) {
        unsafe {
            DeleteObject(self.0);
        }
    }
}

fn apply_region(hwnd: HWND, shapes: &[Shape]) -> bool {
    unsafe {
        let combined = Region(CreateRectRgn(0, 0, 0, 0));
        if combined.0.is_null() {
            return false;
        }
        for shape in shapes {
            let part = Region(CreateRoundRectRgn(
                shape.left,
                shape.top,
                shape.right + 1,
                shape.bottom + 1,
                shape.diameter,
                shape.diameter,
            ));
            if part.0.is_null() || CombineRgn(combined.0, combined.0, part.0, RGN_OR) == 0 {
                return false;
            }
        }
        if SetWindowRgn(hwnd, combined.0, 1) == 0 {
            return false;
        }
        std::mem::forget(combined);
        true
    }
}

#[derive(Default)]
struct Regions {
    visible: Vec<Shape>,
    pending: Vec<Shape>,
}

#[derive(Clone, Default)]
pub struct Mask(Rc<RefCell<Regions>>);

pub struct Desktop {
    frame: WindowFrame,
    style: isize,
    pub mask: Mask,
}

impl Desktop {
    fn enter(hwnd: HWND) -> Option<Self> {
        let area = work_area(hwnd)?;
        let frame = WindowFrame::capture(hwnd)?;
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            if SetWindowSubclass(hwnd, Some(desktop_proc), DESKTOP_SUBCLASS, 0) == 0 {
                frame.restore_zoom(hwnd);
                return None;
            }
            let desktop = Self {
                frame,
                style,
                mask: Mask::default(),
            };
            SetWindowLongPtrW(hwnd, GWL_STYLE, (style & !FRAME) | WS_POPUP as isize);
            if !apply_region(hwnd, &[]) || !position(hwnd, area) {
                desktop.leave(hwnd);
                return None;
            }
            Some(desktop)
        }
    }

    fn leave(&self, hwnd: HWND) {
        unsafe {
            RemoveWindowSubclass(hwnd, Some(desktop_proc), DESKTOP_SUBCLASS);
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            SetWindowLongPtrW(hwnd, GWL_STYLE, (style & !FRAME) | (self.style & FRAME));
            position(hwnd, self.frame.bounds);
            SetWindowRgn(hwnd, null_mut(), 1);
            self.frame.restore_zoom(hwnd);
        }
    }
}

impl Shell {
    pub fn toggle_desktop(&mut self, window: &mut Window, cx: &mut App) -> bool {
        if self.is_bar() {
            return false;
        }
        if let Some(desktop) = self.desktop.take() {
            desktop.leave(self.hwnd);
            window.set_background_appearance(WindowBackgroundAppearance::Blurred);
        } else {
            let Some(desktop) = Desktop::enter(self.hwnd) else {
                return false;
            };
            self.desktop = Some(desktop);
            window.set_background_appearance(WindowBackgroundAppearance::Transparent);
        }
        window.bounds_changed(cx);
        true
    }

    pub fn hit_area(&self, radius: f32) -> Option<impl IntoElement + use<>> {
        Some(self.desktop.as_ref()?.mask.area(radius))
    }

    pub fn desktop_mask(&self) -> impl IntoElement + use<> {
        let regions = self.desktop.as_ref().unwrap().mask.0.clone();
        let hwnd = self.hwnd;
        canvas(
            |_, _, _| {},
            move |_, _, _, _| {
                let mut regions = regions.borrow_mut();
                if regions.pending != regions.visible && apply_region(hwnd, &regions.pending) {
                    regions.visible = std::mem::take(&mut regions.pending);
                } else {
                    regions.pending.clear();
                }
            },
        )
        .absolute()
        .inset_0()
    }
}

impl Mask {
    pub fn area(&self, radius: f32) -> impl IntoElement + use<> {
        let regions = self.0.clone();
        canvas(
            move |bounds, window, _| {
                let visible = bounds.intersect(&window.content_mask().bounds);
                if visible.size.width <= Pixels::ZERO || visible.size.height <= Pixels::ZERO {
                    return;
                }
                let scale = window.scale_factor();
                let physical = |value: Pixels| (f32::from(value) * scale).round() as i32;
                regions.borrow_mut().pending.push(Shape {
                    left: physical(visible.left()),
                    top: physical(visible.top()),
                    right: physical(visible.right()),
                    bottom: physical(visible.bottom()),
                    diameter: (2. * radius * scale).round() as i32,
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }
}
