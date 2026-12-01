use crate::config::{save_theme, Theme};
use crate::hook;
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, LoadIconW, PostQuitMessage,
    SetForegroundWindow, TrackPopupMenu, IDI_APPLICATION, MF_CHECKED, MF_SEPARATOR, MF_STRING,
    MF_UNCHECKED, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, WM_LBUTTONUP, WM_RBUTTONUP,
    WM_USER,
};

pub const WM_TRAYICON: u32 = WM_USER + 42;
const TRAY_ID: u32 = 1;
const ID_THEME_BASE: u32 = 100;
const ID_QUIT: u32 = 999;

pub fn add_tray_icon(hwnd: HWND) {
    unsafe {
        let hicon = LoadIconW(None, IDI_APPLICATION).unwrap_or_default();
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAYICON,
            hIcon: hicon,
            ..Default::default()
        };
        let tip = "Screen Barrier — Klik untuk ganti tema";
        let wide: Vec<u16> = tip.encode_utf16().collect();
        let len = wide.len().min(nid.szTip.len() - 1);
        nid.szTip[..len].copy_from_slice(&wide[..len]);
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

pub fn remove_tray_icon(hwnd: HWND) {
    unsafe {
        let nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ID,
            ..Default::default()
        };
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

pub fn handle_tray_message(hwnd: HWND, lparam_msg: u32) {
    if lparam_msg != WM_RBUTTONUP && lparam_msg != WM_LBUTTONUP {
        return;
    }

    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };

        let current = hook::get_theme();
        for (idx, &theme) in Theme::ALL.iter().enumerate() {
            let flags = if theme == current {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING | MF_UNCHECKED
            };
            let label = HSTRING::from(theme.label());
            let _ = AppendMenuW(menu, flags, (ID_THEME_BASE as usize) + idx, &label);
        }

        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, ID_QUIT as usize, w!("Matikan Screen Barrier"));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);

        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_LEFTALIGN | TPM_BOTTOMALIGN,
            pt.x,
            pt.y,
            0,
            hwnd,
            None,
        );

        let _ = DestroyMenu(menu);

        let cmd_id = cmd.0 as u32;
        if cmd_id == ID_QUIT {
            remove_tray_icon(hwnd);
            PostQuitMessage(0);
        } else if cmd_id >= ID_THEME_BASE && (cmd_id - ID_THEME_BASE) < Theme::ALL.len() as u32 {
            let chosen = Theme::ALL[(cmd_id - ID_THEME_BASE) as usize];
            hook::set_theme(chosen);
            save_theme(chosen);
        }
    }
}
