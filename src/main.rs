#![windows_subsystem = "windows"]

mod config;
mod hook;
mod monitors;
mod overlay;
mod tray;

use windows::core::w;
use windows::Win32::Foundation::{
    GetLastError, ERROR_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, KillTimer, PostQuitMessage,
    RegisterClassW, SetTimer, TranslateMessage, MSG, WM_DESTROY, WM_DISPLAYCHANGE, WM_TIMER,
    WNDCLASSW,
};

const TIMER_ID: usize = 1;

unsafe extern "system" fn msg_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TIMER => {
            if wparam.0 == TIMER_ID {
                hook::on_timer_tick();
            }
            LRESULT(0)
        }
        tray::WM_TRAYICON => {
            tray::handle_tray_message(hwnd, lparam.0 as u32);
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            hook::refresh_monitors();
            LRESULT(0)
        }
        WM_DESTROY => {
            tray::remove_tray_icon(hwnd);
            let _ = KillTimer(hwnd, TIMER_ID);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let _mutex = CreateMutexW(None, true, w!("Local\\ScreenBarrierSingleInstanceMutex"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }

        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let class_name = w!("ScreenBarrierMsgWindow");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(msg_wnd_proc),
            hInstance: hinst,
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        // Regular hidden top-level message window (needed for tray popup menu focus)
        let hwnd = CreateWindowExW(
            Default::default(),
            class_name,
            w!("ScreenBarrierMsg"),
            Default::default(),
            0,
            0,
            0,
            0,
            None,
            None,
            hinst,
            None,
        )
        .unwrap_or_default();

        let initial_theme = config::load_theme();
        if !hook::init(initial_theme) {
            return;
        }

        tray::add_tray_icon(hwnd);
        SetTimer(hwnd, TIMER_ID, 16, None);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).into() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        tray::remove_tray_icon(hwnd);
        hook::cleanup();
    }
}
