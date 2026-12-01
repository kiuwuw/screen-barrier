use crate::config::Theme;
use crate::monitors::{check_crossing, get_monitors, EdgeSide};
use crate::overlay::ShatterOverlay;
use std::cell::RefCell;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_LBUTTON, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetCursorPos, SetCursorPos, SetWindowsHookExW, UnhookWindowsHookEx, HHOOK,
    LLMHF_INJECTED, LLMHF_LOWER_IL_INJECTED, MSLLHOOKSTRUCT, WH_MOUSE_LL, WM_MOUSEMOVE,
};

const HOLD_DURATION_SECS: f32 = 0.50;
const COOLDOWN_MS: u64 = 450;

struct HoldState {
    start: Instant,
    side: EdgeSide,
    edge_x: i32,
    edge_y: i32,
    src_rect: RECT,
    dst_rect: RECT,
}

struct BarrierState {
    monitors: Vec<RECT>,
    last_pos: Option<(i32, i32)>,
    hold: Option<HoldState>,
    cooldown_until: Option<Instant>,
    overlay: ShatterOverlay,
    hook: HHOOK,
    theme: Theme,
}

thread_local! {
    static STATE: RefCell<Option<BarrierState>> = const { RefCell::new(None) };
}

#[inline]
fn is_bypassed() -> bool {
    unsafe {
        let lbtn = (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0;
        let shift = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
        let ctrl = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
        lbtn || shift || ctrl
    }
}

pub fn get_theme() -> Theme {
    STATE.with(|cell| {
        cell.borrow()
            .as_ref()
            .map(|s| s.theme)
            .unwrap_or(Theme::SakugaBw)
    })
}

pub fn set_theme(theme: Theme) {
    STATE.with(|cell| {
        if let Some(st) = cell.borrow_mut().as_mut() {
            st.theme = theme;
        }
    });
}

pub fn init(initial_theme: Theme) -> bool {
    let monitors = get_monitors();
    let mut pt = POINT::default();
    let last_pos = unsafe {
        if GetCursorPos(&mut pt).is_ok() {
            Some((pt.x, pt.y))
        } else {
            None
        }
    };
    let overlay = ShatterOverlay::new();
    let hook = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(low_level_mouse_proc), None, 0) }
        .unwrap_or_default();

    if hook.is_invalid() {
        return false;
    }

    STATE.with(|cell| {
        *cell.borrow_mut() = Some(BarrierState {
            monitors,
            last_pos,
            hold: None,
            cooldown_until: None,
            overlay,
            hook,
            theme: initial_theme,
        });
    });

    true
}

pub fn refresh_monitors() {
    let monitors = get_monitors();
    STATE.with(|cell| {
        if let Some(st) = cell.borrow_mut().as_mut() {
            st.monitors = monitors;
            st.hold = None;
            st.overlay.hide();
        }
    });
}

pub fn on_timer_tick() {
    STATE.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return;
        };
        let Some(st) = borrow.as_mut() else {
            return;
        };

        if let Some(h) = &st.hold {
            if is_bypassed() {
                st.hold = None;
                st.overlay.hide();
                return;
            }

            let elapsed = h.start.elapsed().as_secs_f32();
            if elapsed >= HOLD_DURATION_SECS {
                let (raw_bx, raw_by) = match h.side {
                    EdgeSide::Right => (h.edge_x + 11, h.edge_y),
                    EdgeSide::Left => (h.edge_x - 11, h.edge_y),
                    EdgeSide::Bottom => (h.edge_x, h.edge_y + 11),
                    EdgeSide::Top => (h.edge_x, h.edge_y - 11),
                };
                let bx = raw_bx.clamp(h.dst_rect.left, h.dst_rect.right - 1);
                let by = raw_by.clamp(h.dst_rect.top, h.dst_rect.bottom - 1);

                let edge_x = h.edge_x;
                let edge_y = h.edge_y;
                let side = h.side;
                let src_rect = h.src_rect;
                let dst_rect = h.dst_rect;

                st.hold = None;
                st.cooldown_until = Some(Instant::now() + Duration::from_millis(COOLDOWN_MS));
                st.last_pos = Some((bx, by));
                st.overlay
                    .trigger_shatter(edge_x, edge_y, side, src_rect, dst_rect, st.theme);

                unsafe {
                    let _ = SetCursorPos(bx, by);
                }
            } else {
                let progress = (elapsed / HOLD_DURATION_SECS).clamp(0.0, 1.0);
                st.overlay.update_crack(
                    h.edge_x,
                    h.edge_y,
                    h.side,
                    h.src_rect,
                    h.dst_rect,
                    progress,
                    st.theme,
                );
            }
        } else if st.overlay.is_shattering() {
            st.overlay.tick();
        }
    });
}

pub fn cleanup() {
    STATE.with(|cell| {
        if let Some(st) = cell.borrow_mut().take() {
            unsafe {
                let _ = UnhookWindowsHookEx(st.hook);
            }
        }
    });
}

unsafe extern "system" fn low_level_mouse_proc(
    n_code: i32,
    w_param: WPARAM,
    l_param: LPARAM,
) -> LRESULT {
    if n_code < 0 || w_param.0 as u32 != WM_MOUSEMOVE {
        return CallNextHookEx(None, n_code, w_param, l_param);
    }

    let ms = &*(l_param.0 as *const MSLLHOOKSTRUCT);
    if (ms.flags & (LLMHF_INJECTED | LLMHF_LOWER_IL_INJECTED)) != 0 {
        return CallNextHookEx(None, n_code, w_param, l_param);
    }

    let to_x = ms.pt.x;
    let to_y = ms.pt.y;

    let block = STATE.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return false;
        };
        let Some(st) = borrow.as_mut() else {
            return false;
        };

        if is_bypassed() {
            if st.hold.is_some() {
                st.hold = None;
                st.overlay.hide();
            }
            st.last_pos = Some((to_x, to_y));
            return false;
        }

        if let Some(until) = st.cooldown_until {
            if Instant::now() < until {
                st.last_pos = Some((to_x, to_y));
                return false;
            }
            st.cooldown_until = None;
        }

        if let Some(h) = &mut st.hold {
            let pulled_back = match h.side {
                EdgeSide::Right => to_x < h.edge_x,
                EdgeSide::Left => to_x > h.edge_x,
                EdgeSide::Bottom => to_y < h.edge_y,
                EdgeSide::Top => to_y > h.edge_y,
            };

            if pulled_back {
                st.hold = None;
                st.overlay.hide();
                st.last_pos = Some((to_x, to_y));
                return false;
            }

            // Allow smooth sliding along the barrier edge without resistance
            match h.side {
                EdgeSide::Left | EdgeSide::Right => {
                    let ny = to_y.clamp(h.src_rect.top, h.src_rect.bottom - 1);
                    if ny != h.edge_y {
                        h.edge_y = ny;
                        let _ = SetCursorPos(h.edge_x, h.edge_y);
                    }
                }
                EdgeSide::Top | EdgeSide::Bottom => {
                    let nx = to_x.clamp(h.src_rect.left, h.src_rect.right - 1);
                    if nx != h.edge_x {
                        h.edge_x = nx;
                        let _ = SetCursorPos(h.edge_x, h.edge_y);
                    }
                }
            }
            st.last_pos = Some((h.edge_x, h.edge_y));
            return true;
        }

        let (from_x, from_y) = st.last_pos.unwrap_or((to_x, to_y));
        if let Some(cross) = check_crossing(&st.monitors, from_x, from_y, to_x, to_y) {
            let _ = SetCursorPos(cross.edge_x, cross.edge_y);
            st.last_pos = Some((cross.edge_x, cross.edge_y));
            st.hold = Some(HoldState {
                start: Instant::now(),
                side: cross.side,
                edge_x: cross.edge_x,
                edge_y: cross.edge_y,
                src_rect: cross.src_rect,
                dst_rect: cross.dst_rect,
            });
            st.overlay.update_crack(
                cross.edge_x,
                cross.edge_y,
                cross.side,
                cross.src_rect,
                cross.dst_rect,
                0.03,
                st.theme,
            );
            return true;
        }

        st.last_pos = Some((to_x, to_y));
        false
    });

    if block {
        LRESULT(1)
    } else {
        CallNextHookEx(None, n_code, w_param, l_param)
    }
}
