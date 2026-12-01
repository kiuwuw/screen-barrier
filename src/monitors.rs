use windows::Win32::Foundation::{BOOL, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeSide {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy)]
pub struct CrossingInfo {
    pub side: EdgeSide,
    pub edge_x: i32,
    pub edge_y: i32,
    pub breakthrough_x: i32,
    pub breakthrough_y: i32,
    pub src_rect: RECT,
    pub dst_rect: RECT,
}

unsafe extern "system" fn enum_monitor_proc(
    hmon: HMONITOR,
    _hdc: HDC,
    _lprc: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let list = &mut *(lparam.0 as *mut Vec<RECT>);
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(hmon, &mut info).as_bool() {
        list.push(info.rcMonitor);
    }
    BOOL(1)
}

pub fn get_monitors() -> Vec<RECT> {
    let mut list: Vec<RECT> = Vec::new();
    unsafe {
        let ptr = &mut list as *mut Vec<RECT> as isize;
        let _ = EnumDisplayMonitors(HDC::default(), None, Some(enum_monitor_proc), LPARAM(ptr));
    }
    list
}

#[inline]
pub fn rect_contains(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

pub fn find_monitor_at(monitors: &[RECT], x: i32, y: i32) -> Option<usize> {
    monitors.iter().position(|r| rect_contains(r, x, y))
}

#[inline]
fn clamp_to_rect(r: &RECT, x: i32, y: i32) -> (i32, i32) {
    let cx = x.clamp(r.left, r.right - 1);
    let cy = y.clamp(r.top, r.bottom - 1);
    (cx, cy)
}

pub fn check_crossing(
    monitors: &[RECT],
    from_x: i32,
    from_y: i32,
    to_x: i32,
    to_y: i32,
) -> Option<CrossingInfo> {
    if monitors.len() < 2 {
        return None;
    }

    let src_idx = find_monitor_at(monitors, from_x, from_y)?;
    let dst_idx = find_monitor_at(monitors, to_x, to_y)?;

    if src_idx == dst_idx {
        return None;
    }

    let src = monitors[src_idx];
    let dst = monitors[dst_idx];

    let (side, edge_x, edge_y, raw_bx, raw_by) = if to_x >= src.right {
        (
            EdgeSide::Right,
            src.right - 1,
            to_y.clamp(src.top, src.bottom - 1),
            src.right + 10,
            to_y,
        )
    } else if to_x < src.left {
        (
            EdgeSide::Left,
            src.left,
            to_y.clamp(src.top, src.bottom - 1),
            src.left - 11,
            to_y,
        )
    } else if to_y >= src.bottom {
        (
            EdgeSide::Bottom,
            to_x.clamp(src.left, src.right - 1),
            src.bottom - 1,
            to_x,
            src.bottom + 10,
        )
    } else if to_y < src.top {
        (
            EdgeSide::Top,
            to_x.clamp(src.left, src.right - 1),
            src.top,
            to_x,
            src.top - 11,
        )
    } else {
        return None;
    };

    let (bx, by) = clamp_to_rect(&dst, raw_bx, raw_by);

    Some(CrossingInfo {
        side,
        edge_x,
        edge_y,
        breakthrough_x: bx,
        breakthrough_y: by,
        src_rect: src,
        dst_rect: dst,
    })
}
