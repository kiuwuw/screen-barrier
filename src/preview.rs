use crate::monitors::find_monitor_at;
use std::time::Instant;
use windows::core::w;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, GetDC, InvalidateRect,
    ReleaseDC, SetStretchBltMode, StretchBlt, COLORONCOLOR, HBRUSH, HDC, PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, RegisterClassW, SetWindowPos, ShowWindow, CS_HREDRAW,
    CS_VREDRAW, HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, WM_PAINT, WNDCLASSW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

pub struct LivePreview {
    hwnd: HWND,
    is_open: bool,
    host_rect: RECT,
    target_rect: RECT,
    fit_rect: RECT,
    last_capture: Instant,
}

unsafe extern "system" fn preview_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            crate::hook::paint_preview(hdc);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn compute_fit_rect(host: RECT, target: RECT) -> RECT {
    let hw = (host.right - host.left).max(1) as f32;
    let hh = (host.bottom - host.top).max(1) as f32;
    let tw = (target.right - target.left).max(1) as f32;
    let th = (target.bottom - target.top).max(1) as f32;

    let scale = (hw / tw).min(hh / th);
    let fw = (tw * scale).round() as i32;
    let fh = (th * scale).round() as i32;
    let fx = ((hw as i32) - fw) / 2;
    let fy = ((hh as i32) - fh) / 2;

    RECT {
        left: fx,
        top: fy,
        right: fx + fw,
        bottom: fy + fh,
    }
}

impl LivePreview {
    pub fn new() -> Self {
        unsafe {
            let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
            let class_name = w!("ScreenBarrierLivePreviewClass");

            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(preview_wnd_proc),
                hInstance: hinst,
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                class_name,
                w!("ScreenBarrierLivePreview"),
                WS_POPUP,
                0,
                0,
                100,
                100,
                None,
                None,
                hinst,
                None,
            )
            .unwrap_or_default();

            Self {
                hwnd,
                is_open: false,
                host_rect: RECT::default(),
                target_rect: RECT::default(),
                fit_rect: RECT::default(),
                last_capture: Instant::now(),
            }
        }
    }

    pub fn is_open(&self) -> bool {
        self.is_open
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn toggle(&mut self, monitors: &[RECT], cursor_x: i32, cursor_y: i32) {
        if self.is_open {
            self.close();
            return;
        }
        if monitors.len() < 2 {
            return;
        }

        let host_idx = find_monitor_at(monitors, cursor_x, cursor_y).unwrap_or(0);
        let target_idx = (host_idx + 1) % monitors.len();

        self.host_rect = monitors[host_idx];
        self.target_rect = monitors[target_idx];
        self.fit_rect = compute_fit_rect(self.host_rect, self.target_rect);
        self.is_open = true;
        self.last_capture = Instant::now();

        unsafe {
            let w = self.host_rect.right - self.host_rect.left;
            let h = self.host_rect.bottom - self.host_rect.top;
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                self.host_rect.left,
                self.host_rect.top,
                w,
                h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    pub fn close(&mut self) {
        if self.is_open {
            self.is_open = false;
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }

    pub fn tick(&mut self) {
        if !self.is_open {
            return;
        }
        // ~16fps lightweight refresh
        if self.last_capture.elapsed().as_millis() >= 60 {
            self.last_capture = Instant::now();
            unsafe {
                let _ = InvalidateRect(self.hwnd, None, false);
            }
        }
    }

    pub fn paint(&self, hdc: HDC) {
        if !self.is_open {
            return;
        }
        unsafe {
            let hw = self.host_rect.right - self.host_rect.left;
            let hh = self.host_rect.bottom - self.host_rect.top;
            let bg: HBRUSH = CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x000B0909));
            // Fill only letterbox strips outside fit_rect to avoid flicker
            if self.fit_rect.top > 0 {
                let r = RECT { left: 0, top: 0, right: hw, bottom: self.fit_rect.top };
                let _ = FillRect(hdc, &r, bg);
            }
            if self.fit_rect.bottom < hh {
                let r = RECT { left: 0, top: self.fit_rect.bottom, right: hw, bottom: hh };
                let _ = FillRect(hdc, &r, bg);
            }
            if self.fit_rect.left > 0 {
                let r = RECT { left: 0, top: self.fit_rect.top, right: self.fit_rect.left, bottom: self.fit_rect.bottom };
                let _ = FillRect(hdc, &r, bg);
            }
            if self.fit_rect.right < hw {
                let r = RECT { left: self.fit_rect.right, top: self.fit_rect.top, right: hw, bottom: self.fit_rect.bottom };
                let _ = FillRect(hdc, &r, bg);
            }
            let _ = DeleteObject(bg);

            let screen_dc = GetDC(None);
            let _ = SetStretchBltMode(hdc, COLORONCOLOR);

            let fw = self.fit_rect.right - self.fit_rect.left;
            let fh = self.fit_rect.bottom - self.fit_rect.top;
            let tw = self.target_rect.right - self.target_rect.left;
            let th = self.target_rect.bottom - self.target_rect.top;

            let _ = StretchBlt(
                hdc,
                self.fit_rect.left,
                self.fit_rect.top,
                fw,
                fh,
                screen_dc,
                self.target_rect.left,
                self.target_rect.top,
                tw,
                th,
                SRCCOPY,
            );

            ReleaseDC(None, screen_dc);
        }
    }
}
