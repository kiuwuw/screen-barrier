use crate::config::Theme;
use crate::monitors::EdgeSide;
use std::f32::consts::TAU;
use std::time::Instant;
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
    SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP,
    HDC, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, RegisterClassW, SetWindowPos, ShowWindow, UpdateLayeredWindow,
    CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, ULW_ALPHA,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

const BAND: i32 = 480;
const SHATTER_DURATION: f32 = 0.44;
const BRUTAL_DURATION: f32 = 0.72;

#[inline]
fn hash_u32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

#[inline]
fn rand_f32(seed: u32) -> f32 {
    (hash_u32(seed) & 0xFFFF) as f32 / 65535.0
}

#[derive(Clone)]
struct PencilRay {
    angle: f32,
    inner_r: f32,
    outer_r: f32,
    peak_width: f32,
    is_white: bool,
}

#[derive(Clone)]
struct YutaponChunk {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    angle: f32,
    spin: f32,
    w: f32,
    h: f32,
    is_white: bool,
}

#[derive(Clone)]
struct InkSplatter {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    radius: f32,
    stretch: f32,
    angle: f32,
    is_white: bool,
}

enum OverlayMode {
    Hidden,
    Cracking {
        side: EdgeSide,
        theme: Theme,
        progress: f32,
        win_x: i32,
        win_y: i32,
        win_w: i32,
        win_h: i32,
        lcx: f32,
        lcy: f32,
        start: Instant,
    },
    ImpactFrame {
        side: EdgeSide,
        theme: Theme,
        win_x: i32,
        win_y: i32,
        win_w: i32,
        win_h: i32,
        lcx: f32,
        lcy: f32,
        start: Instant,
        last_tick: Instant,
        rays: Vec<PencilRay>,
        chunks: Vec<YutaponChunk>,
        splatters: Vec<InkSplatter>,
    },
}

pub struct ShatterOverlay {
    hwnd: HWND,
    mem_dc: HDC,
    dib: HBITMAP,
    dib_w: i32,
    dib_h: i32,
    pixels: *mut u32,
    mode: OverlayMode,
    buildup_rays: Vec<PencilRay>,
    snapshot_bits: Vec<u8>,
}

unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn compute_strip_rect(
    cx: i32,
    cy: i32,
    side: EdgeSide,
    src_rect: RECT,
    dst_rect: RECT,
) -> (i32, i32, i32, i32) {
    match side {
        EdgeSide::Left | EdgeSide::Right => {
            let top = src_rect.top.min(dst_rect.top);
            let bottom = src_rect.bottom.max(dst_rect.bottom);
            let win_x = cx - BAND / 2;
            let win_y = top;
            let win_w = BAND;
            let win_h = (bottom - top).max(BAND);
            (win_x, win_y, win_w, win_h)
        }
        EdgeSide::Top | EdgeSide::Bottom => {
            let left = src_rect.left.min(dst_rect.left);
            let right = src_rect.right.max(dst_rect.right);
            let win_x = left;
            let win_y = cy - BAND / 2;
            let win_w = (right - left).max(BAND);
            let win_h = BAND;
            (win_x, win_y, win_w, win_h)
        }
    }
}

fn compute_fullscreen_rect(src_rect: RECT, dst_rect: RECT) -> (i32, i32, i32, i32) {
    let left = src_rect.left.min(dst_rect.left);
    let top = src_rect.top.min(dst_rect.top);
    let right = src_rect.right.max(dst_rect.right);
    let bottom = src_rect.bottom.max(dst_rect.bottom);
    (left, top, (right - left).max(BAND), (bottom - top).max(BAND))
}

fn build_buildup_rays() -> Vec<PencilRay> {
    let clusters: &[f32] = &[0.22, 0.98, 1.95, 2.78, 3.60, 4.48, 5.38];
    let mut rays = Vec::with_capacity(35);
    for (ci, &base_a) in clusters.iter().enumerate() {
        for j in 0..5 {
            let ang = base_a + (j as f32 - 2.0) * 0.08;
            rays.push(PencilRay {
                angle: ang,
                inner_r: 14.0 + rand_f32((ci * 17 + j * 31) as u32) * 18.0,
                outer_r: 72.0 + rand_f32((ci * 29 + j * 43) as u32) * 58.0,
                peak_width: 1.5 + rand_f32((ci * 7 + j) as u32) * 1.4,
                is_white: j == 2,
            });
        }
    }
    rays
}

fn spawn_impact_rays() -> Vec<PencilRay> {
    let clusters: &[f32] = &[0.12, 0.52, 1.05, 1.72, 2.28, 2.88, 3.38, 4.05, 4.78, 5.52];
    let mut rays = Vec::with_capacity(80);
    for (ci, &base_a) in clusters.iter().enumerate() {
        for j in 0..8 {
            let s = (ci * 13 + j * 37) as u32;
            let ang = base_a + (j as f32 - 3.5) * 0.048 + (rand_f32(s) - 0.5) * 0.03;
            rays.push(PencilRay {
                angle: ang,
                inner_r: 18.0 + rand_f32(s + 1) * 35.0,
                outer_r: 145.0 + rand_f32(s + 2) * 85.0,
                peak_width: 1.4 + rand_f32(s + 3) * 2.4,
                is_white: j % 4 == 1,
            });
        }
    }
    rays
}

fn spawn_yutapon_chunks(lcx: f32, lcy: f32, side: EdgeSide) -> Vec<YutaponChunk> {
    let (bias_x, bias_y) = match side {
        EdgeSide::Right => (290.0, 0.0),
        EdgeSide::Left => (-290.0, 0.0),
        EdgeSide::Bottom => (0.0, 290.0),
        EdgeSide::Top => (0.0, -290.0),
    };

    let mut chunks = Vec::with_capacity(26);
    for i in 0..26 {
        let s = (i * 97 + 13) as u32;
        let ang = (i as f32 / 26.0) * TAU + (rand_f32(s) - 0.5) * 0.35;
        let speed = 170.0 + rand_f32(s + 1) * 320.0;
        let along = (rand_f32(s + 2) - 0.5) * 260.0 * if i % 3 == 0 { 1.0 } else { 0.2 };
        let (sx, sy) = match side {
            EdgeSide::Left | EdgeSide::Right => (lcx, lcy + along),
            EdgeSide::Top | EdgeSide::Bottom => (lcx + along, lcy),
        };
        chunks.push(YutaponChunk {
            x: sx,
            y: sy,
            vx: ang.cos() * speed + bias_x * (0.4 + rand_f32(s + 3) * 0.7),
            vy: ang.sin() * speed + bias_y * (0.4 + rand_f32(s + 4) * 0.7),
            angle: rand_f32(s + 5) * TAU,
            spin: (if i % 2 == 0 { 1.0 } else { -1.0 }) * (5.0 + rand_f32(s + 6) * 9.0),
            w: 7.0 + rand_f32(s + 7) * 14.0,
            h: 5.0 + rand_f32(s + 8) * 11.0,
            is_white: i % 3 == 0,
        });
    }
    chunks
}

fn spawn_ink_splatters(lcx: f32, lcy: f32, side: EdgeSide) -> Vec<InkSplatter> {
    let (bias_x, bias_y) = match side {
        EdgeSide::Right => (240.0, 0.0),
        EdgeSide::Left => (-240.0, 0.0),
        EdgeSide::Bottom => (0.0, 240.0),
        EdgeSide::Top => (0.0, -240.0),
    };

    let mut list = Vec::with_capacity(52);
    for i in 0..52 {
        let s = (i * 131 + 7) as u32;
        let ang = rand_f32(s) * TAU;
        let speed = 110.0 + rand_f32(s + 1) * 420.0;
        let vx = ang.cos() * speed + bias_x * (0.3 + rand_f32(s + 2) * 0.6);
        let vy = ang.sin() * speed + bias_y * (0.3 + rand_f32(s + 3) * 0.6);
        list.push(InkSplatter {
            x: lcx + ang.cos() * 8.0,
            y: lcy + ang.sin() * 8.0,
            vx,
            vy,
            radius: 2.0 + rand_f32(s + 4) * 6.5,
            stretch: 1.4 + rand_f32(s + 5) * 3.8,
            angle: vy.atan2(vx),
            is_white: i % 5 == 0,
        });
    }
    list
}

fn spawn_brutal_rays(max_dim: f32) -> Vec<PencilRay> {
    let mut rays = Vec::with_capacity(96);
    for i in 0..96 {
        let s = (i * 73 + 19) as u32;
        let ang = (i as f32 / 96.0) * TAU + (rand_f32(s) - 0.5) * 0.045;
        rays.push(PencilRay {
            angle: ang,
            inner_r: 70.0 + rand_f32(s + 1) * 180.0,
            outer_r: max_dim * (0.65 + rand_f32(s + 2) * 0.55),
            peak_width: 3.0 + rand_f32(s + 3) * 9.0,
            is_white: i % 3 == 0,
        });
    }
    rays
}

fn spawn_brutal_chunks(lcx: f32, lcy: f32, side: EdgeSide) -> Vec<YutaponChunk> {
    let (bias_x, bias_y) = match side {
        EdgeSide::Right => (560.0, 0.0),
        EdgeSide::Left => (-560.0, 0.0),
        EdgeSide::Bottom => (0.0, 560.0),
        EdgeSide::Top => (0.0, -560.0),
    };

    let mut chunks = Vec::with_capacity(42);
    for i in 0..42 {
        let s = (i * 109 + 23) as u32;
        let ang = (i as f32 / 42.0) * TAU + (rand_f32(s) - 0.5) * 0.4;
        let speed = 420.0 + rand_f32(s + 1) * 1250.0;
        let along = (rand_f32(s + 2) - 0.5) * 520.0 * if i % 2 == 0 { 1.0 } else { 0.25 };
        let (sx, sy) = match side {
            EdgeSide::Left | EdgeSide::Right => (lcx, lcy + along),
            EdgeSide::Top | EdgeSide::Bottom => (lcx + along, lcy),
        };
        chunks.push(YutaponChunk {
            x: sx,
            y: sy,
            vx: ang.cos() * speed + bias_x * (0.35 + rand_f32(s + 3) * 0.8),
            vy: ang.sin() * speed + bias_y * (0.35 + rand_f32(s + 4) * 0.8),
            angle: rand_f32(s + 5) * TAU,
            spin: (if i % 2 == 0 { 1.0 } else { -1.0 }) * (7.0 + rand_f32(s + 6) * 14.0),
            w: 14.0 + rand_f32(s + 7) * 34.0,
            h: 9.0 + rand_f32(s + 8) * 26.0,
            is_white: i % 3 == 0,
        });
    }
    chunks
}

fn spawn_brutal_splatters(lcx: f32, lcy: f32, side: EdgeSide) -> Vec<InkSplatter> {
    let (bias_x, bias_y) = match side {
        EdgeSide::Right => (480.0, 0.0),
        EdgeSide::Left => (-480.0, 0.0),
        EdgeSide::Bottom => (0.0, 480.0),
        EdgeSide::Top => (0.0, -480.0),
    };

    let mut list = Vec::with_capacity(64);
    for i in 0..64 {
        let s = (i * 151 + 11) as u32;
        let ang = rand_f32(s) * TAU;
        let speed = 320.0 + rand_f32(s + 1) * 1400.0;
        let vx = ang.cos() * speed + bias_x * (0.3 + rand_f32(s + 2) * 0.7);
        let vy = ang.sin() * speed + bias_y * (0.3 + rand_f32(s + 3) * 0.7);
        list.push(InkSplatter {
            x: lcx + ang.cos() * 14.0,
            y: lcy + ang.sin() * 14.0,
            vx,
            vy,
            radius: 3.5 + rand_f32(s + 4) * 11.0,
            stretch: 2.0 + rand_f32(s + 5) * 5.5,
            angle: vy.atan2(vx),
            is_white: i % 4 == 0,
        });
    }
    list
}

impl ShatterOverlay {
    pub fn new() -> Self {
        unsafe {
            let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
            let class_name = w!("ScreenBarrierOverlayClass");

            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(overlay_wnd_proc),
                hInstance: hinst,
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE,
                class_name,
                w!("ScreenBarrierOverlay"),
                WS_POPUP,
                0,
                0,
                BAND,
                BAND,
                None,
                None,
                hinst,
                None,
            )
            .unwrap_or_default();

            let screen_dc = GetDC(None);
            let mem_dc = CreateCompatibleDC(screen_dc);
            ReleaseDC(None, screen_dc);

            let mut obj = Self {
                hwnd,
                mem_dc,
                dib: HBITMAP::default(),
                dib_w: 0,
                dib_h: 0,
                pixels: std::ptr::null_mut(),
                mode: OverlayMode::Hidden,
                buildup_rays: build_buildup_rays(),
                snapshot_bits: Vec::new(),
            };
            obj.ensure_dib(BAND, BAND);
            obj
        }
    }

    fn ensure_dib(&mut self, w: i32, h: i32) {
        if self.dib_w == w && self.dib_h == h && !self.pixels.is_null() {
            return;
        }
        unsafe {
            if !self.dib.is_invalid() {
                let _ = DeleteObject(self.dib);
                self.dib = HBITMAP::default();
                self.pixels = std::ptr::null_mut();
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let dib = CreateDIBSection(self.mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
                .unwrap_or_default();
            SelectObject(self.mem_dc, dib);
            self.dib = dib;
            self.dib_w = w;
            self.dib_h = h;
            self.pixels = bits as *mut u32;
        }
    }

    pub fn update_crack(
        &mut self,
        cx: i32,
        cy: i32,
        side: EdgeSide,
        src_rect: RECT,
        dst_rect: RECT,
        progress: f32,
        theme: Theme,
    ) {
        let p = progress.clamp(0.0, 1.0);
        let (win_x, win_y, win_w, win_h) = compute_strip_rect(cx, cy, side, src_rect, dst_rect);
        let lcx = (cx - win_x) as f32;
        let lcy = (cy - win_y) as f32;
        let start = match &self.mode {
            OverlayMode::Cracking { start, .. } => *start,
            _ => Instant::now(),
        };
        self.mode = OverlayMode::Cracking {
            side,
            theme,
            progress: p,
            win_x,
            win_y,
            win_w,
            win_h,
            lcx,
            lcy,
            start,
        };
        self.render_and_present();
    }

    fn capture_bw_snapshot(&mut self, win_x: i32, win_y: i32, win_w: i32, win_h: i32) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
            self.ensure_dib(win_w, win_h);
            if self.pixels.is_null() {
                self.snapshot_bits.clear();
                return;
            }
            let screen_dc = GetDC(None);
            let ok = BitBlt(self.mem_dc, 0, 0, win_w, win_h, screen_dc, win_x, win_y, SRCCOPY);
            ReleaseDC(None, screen_dc);
            if ok.is_err() {
                self.snapshot_bits.clear();
                return;
            }

            let total = (win_w * win_h) as usize;
            let src = std::slice::from_raw_parts(self.pixels, total);

            // Adaptive threshold so both dark-mode and light-mode screens produce crisp 1-bit manga silhouettes
            let mut sum: u64 = 0;
            let mut count: u64 = 0;
            for &px in src.iter().step_by(16) {
                let r = (px >> 16) & 0xFF;
                let g = (px >> 8) & 0xFF;
                let b = px & 0xFF;
                let luma = (r + g * 2 + b) >> 2;
                sum += luma as u64;
                count += 1;
            }
            let avg = if count > 0 { (sum / count) as u32 } else { 128 };
            let thresh = avg.clamp(55, 185);

            self.snapshot_bits.resize(total, 0);
            for (dst, &px) in self.snapshot_bits.iter_mut().zip(src.iter()) {
                let r = (px >> 16) & 0xFF;
                let g = (px >> 8) & 0xFF;
                let b = px & 0xFF;
                let luma = (r + g * 2 + b) >> 2;
                *dst = if luma >= thresh { 1 } else { 0 };
            }
        }
    }

    pub fn trigger_shatter(
        &mut self,
        cx: i32,
        cy: i32,
        side: EdgeSide,
        src_rect: RECT,
        dst_rect: RECT,
        theme: Theme,
    ) {
        let now = Instant::now();
        let is_brutal = theme == Theme::BrutalImpact;
        let (win_x, win_y, win_w, win_h) = if is_brutal {
            compute_fullscreen_rect(src_rect, dst_rect)
        } else {
            compute_strip_rect(cx, cy, side, src_rect, dst_rect)
        };
        if is_brutal {
            self.capture_bw_snapshot(win_x, win_y, win_w, win_h);
        } else {
            self.snapshot_bits.clear();
        }
        let lcx = (cx - win_x) as f32;
        let lcy = (cy - win_y) as f32;
        let max_dim = ((win_w as f32).powi(2) + (win_h as f32).powi(2)).sqrt();
        self.mode = OverlayMode::ImpactFrame {
            side,
            theme,
            win_x,
            win_y,
            win_w,
            win_h,
            lcx,
            lcy,
            start: now,
            last_tick: now,
            rays: if is_brutal {
                spawn_brutal_rays(max_dim)
            } else {
                spawn_impact_rays()
            },
            chunks: if is_brutal {
                spawn_brutal_chunks(lcx, lcy, side)
            } else {
                spawn_yutapon_chunks(lcx, lcy, side)
            },
            splatters: if is_brutal {
                spawn_brutal_splatters(lcx, lcy, side)
            } else {
                spawn_ink_splatters(lcx, lcy, side)
            },
        };
        self.render_and_present();
    }

    pub fn hide(&mut self) {
        if !matches!(self.mode, OverlayMode::Hidden) {
            self.mode = OverlayMode::Hidden;
            self.snapshot_bits.clear();
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }

    pub fn tick(&mut self) {
        let now = Instant::now();
        let done = match &mut self.mode {
            OverlayMode::ImpactFrame {
                theme,
                start,
                last_tick,
                chunks,
                splatters,
                ..
            } => {
                let elapsed = now.duration_since(*start).as_secs_f32();
                let dt = now.duration_since(*last_tick).as_secs_f32().min(0.05);
                *last_tick = now;

                for c in chunks.iter_mut() {
                    c.x += c.vx * dt;
                    c.y += c.vy * dt;
                    c.vx *= 0.92;
                    c.vy *= 0.92;
                    c.angle += c.spin * dt;
                }
                for sp in splatters.iter_mut() {
                    sp.x += sp.vx * dt;
                    sp.y += sp.vy * dt;
                    sp.vx *= 0.90;
                    sp.vy *= 0.90;
                }

                let dur = if *theme == Theme::BrutalImpact {
                    BRUTAL_DURATION
                } else {
                    SHATTER_DURATION
                };
                elapsed >= dur
            }
            _ => return,
        };

        if done {
            self.hide();
        } else {
            self.render_and_present();
        }
    }

    pub fn is_shattering(&self) -> bool {
        matches!(self.mode, OverlayMode::ImpactFrame { .. })
    }

    fn render_and_present(&mut self) {
        let (win_x, win_y, win_w, win_h, theme) = match &self.mode {
            OverlayMode::Hidden => return,
            OverlayMode::Cracking {
                win_x,
                win_y,
                win_w,
                win_h,
                theme,
                ..
            }
            | OverlayMode::ImpactFrame {
                win_x,
                win_y,
                win_w,
                win_h,
                theme,
                ..
            } => (*win_x, *win_y, *win_w, *win_h, *theme),
        };

        self.ensure_dib(win_w, win_h);
        if self.pixels.is_null() {
            return;
        }
        let buf = unsafe { std::slice::from_raw_parts_mut(self.pixels, (win_w * win_h) as usize) };
        buf.fill(0);

        match &self.mode {
            OverlayMode::Hidden => return,
            OverlayMode::Cracking {
                side,
                progress,
                lcx,
                lcy,
                start,
                ..
            } => {
                let p = *progress;
                // 24fps frame boil jitter while holding!
                let boil = (start.elapsed().as_secs_f32() * 24.0) as u32;
                let (j_cx, j_cy) = if theme == Theme::BrutalImpact {
                    let amp = 4.0 + 11.0 * p * p;
                    let sx = (rand_f32(boil * 37 + 1) - 0.5) * 2.0 * amp;
                    let sy = (rand_f32(boil * 53 + 2) - 0.5) * 2.0 * amp;
                    (*lcx + sx, *lcy + sy)
                } else {
                    (*lcx, *lcy)
                };

                let reach = p.powf(0.65);
                draw_extending_border_outline(
                    buf,
                    win_w,
                    win_h,
                    *side,
                    j_cx,
                    j_cy,
                    reach,
                    2.0 + 2.6 * p,
                    false,
                    boil,
                    0.55 + 0.45 * p,
                );

                // Rough boiling pencil tension lines
                let grow = p.powf(0.8);
                for (i, ray) in self.buildup_rays.iter().enumerate() {
                    let j_ang = ray.angle + (rand_f32(boil * 97 + i as u32) - 0.5) * 0.045;
                    let r1 = ray.outer_r * (1.0 - 0.22 * grow);
                    let r0 = (r1 - (ray.outer_r - ray.inner_r) * grow).max(9.0);
                    let p0 = (j_cx + j_ang.cos() * r0, j_cy + j_ang.sin() * r0);
                    let p1 = (j_cx + j_ang.cos() * r1, j_cy + j_ang.sin() * r1);
                    if ray.is_white {
                        draw_harsh_needle(buf, win_w, win_h, p0, p1, ray.peak_width, 255, 255, 255);
                    } else {
                        draw_harsh_needle(buf, win_w, win_h, p0, p1, ray.peak_width + 0.8, 255, 255, 255);
                        draw_harsh_needle(buf, win_w, win_h, p0, p1, ray.peak_width, 5, 5, 7);
                    }
                }

                // Sketched double ink ring at cursor
                draw_progress_arc(buf, win_w, win_h, j_cx, j_cy, 17.0 - 3.0 * p, p, 255, 255, 255, 2.8);
                draw_progress_arc(buf, win_w, win_h, j_cx, j_cy, 17.0 - 3.0 * p, p, 5, 5, 7, 1.5);
            }
            OverlayMode::ImpactFrame {
                side,
                lcx,
                lcy,
                start,
                rays,
                chunks,
                splatters,
                ..
            } => {
                if theme == Theme::BrutalImpact {
                    render_brutal_fullscreen_impact(
                        buf,
                        win_w,
                        win_h,
                        *side,
                        *lcx,
                        *lcy,
                        *start,
                        rays,
                        chunks,
                        splatters,
                        &self.snapshot_bits,
                    );
                } else {
                    let t = start.elapsed().as_secs_f32();
                    let fade = (1.0 - t / SHATTER_DURATION).clamp(0.0, 1.0);
                    let expand = (t / SHATTER_DURATION).clamp(0.0, 1.0);
                    // Classic Sakuga 24fps boil index
                    let boil = (t * 24.0) as u32 + 1;
                    // 3-frame sakuga flicker: 0..42ms normal flash, 42..88ms INVERTED, 88..120ms snap flash
                    let inverted = t >= 0.042 && t < 0.088;

                    // 1. Harsh spiky manga flash in first ~115ms
                    if t < 0.115 {
                        let (fr, fg, fb) = if inverted { (5, 5, 7) } else { (255, 255, 255) };
                        let (or, og, ob) = if inverted { (255, 255, 255) } else { (5, 5, 7) };
                        draw_chaotic_starburst(buf, win_w, win_h, *lcx, *lcy, 155.0, 58.0, 26, boil, or, og, ob);
                        draw_chaotic_starburst(buf, win_w, win_h, *lcx, *lcy, 146.0, 52.0, 26, boil, fr, fg, fb);
                    }

                    // 2. Full-edge rough boiling G-Pen outline across the entire monitor border
                    draw_extending_border_outline(
                        buf,
                        win_w,
                        win_h,
                        *side,
                        *lcx,
                        *lcy,
                        1.0,
                        if t < 0.12 { 7.5 } else { 5.0 * fade },
                        inverted,
                        boil,
                        fade.powf(0.5),
                    );

                    // 3. Chaotic boiling needle speed lines (double-scratched!)
                    for (i, ray) in rays.iter().enumerate() {
                        let j_ang = ray.angle + (rand_f32(boil * 193 + i as u32) - 0.5) * 0.035;
                        let r0 = ray.inner_r + expand * 42.0;
                        let r1 = (ray.outer_r + expand * 36.0).min(235.0);
                        if r1 > r0 {
                            let p0 = (*lcx + j_ang.cos() * r0, *lcy + j_ang.sin() * r0);
                            let p1 = (*lcx + j_ang.cos() * r1, *lcy + j_ang.sin() * r1);
                            let w_peak = ray.peak_width * (0.4 + 0.6 * fade);
                            if ray.is_white != inverted {
                                draw_harsh_needle(buf, win_w, win_h, p0, p1, w_peak + 0.8, 5, 5, 7);
                                draw_harsh_needle(buf, win_w, win_h, p0, p1, w_peak, 255, 255, 255);
                            } else {
                                draw_harsh_needle(buf, win_w, win_h, p0, p1, w_peak + 0.8, 255, 255, 255);
                                draw_harsh_needle(buf, win_w, win_h, p0, p1, w_peak, 5, 5, 7);
                            }
                        }
                    }

                    // 4. Boiling chaotic black lightning cracks (re-jittered every frame!)
                    draw_chaotic_lightning(buf, win_w, win_h, *lcx, *lcy, boil, expand, fade, inverted);

                    // 5. Ink splatters (shibuki) spraying out
                    for (i, sp) in splatters.iter().enumerate() {
                        let r = sp.radius * (0.45 + 0.55 * fade);
                        if r < 0.7 {
                            continue;
                        }
                        let use_white = sp.is_white != inverted;
                        let (cr, cg, cb) = if use_white { (255, 255, 255) } else { (5, 5, 7) };
                        let (or, og, ob) = if use_white { (5, 5, 7) } else { (255, 255, 255) };
                        let dx = sp.angle.cos() * r * sp.stretch;
                        let dy = sp.angle.sin() * r * sp.stretch;
                        let p0 = (sp.x - dx * 0.4, sp.y - dy * 0.4);
                        let p1 = (sp.x + dx, sp.y + dy);
                        draw_harsh_needle(buf, win_w, win_h, p0, p1, r * 1.45 + 1.2, or, og, ob);
                        draw_harsh_needle(buf, win_w, win_h, p0, p1, r * 1.3, cr, cg, cb);
                        if i % 3 == 0 {
                            draw_harsh_circle(buf, win_w, win_h, sp.x, sp.y, r * 0.75, cr, cg, cb);
                        }
                    }

                    // 6. Yutapon angular debris chunks (cel-shaded sharp quads!)
                    for ch in chunks {
                        draw_yutapon_chunk(buf, win_w, win_h, ch, fade, inverted);
                    }

                    // 7. Rough cel-shaded shockwave disc + hatched impact pillar
                    let disc_rx = 76.0 + expand * 95.0;
                    let disc_ry = 14.0 + expand * 11.0;
                    let disc_alpha = fade.powf(0.8);
                    draw_ink_disc(buf, win_w, win_h, *lcx, *lcy, *side, disc_rx, disc_ry, inverted, boil, disc_alpha);
                    draw_ink_pillar(
                        buf,
                        win_w,
                        win_h,
                        *lcx,
                        *lcy,
                        *side,
                        18.0 * (0.45 + 0.55 * fade),
                        200.0,
                        inverted,
                        boil,
                        disc_alpha,
                    );
                }
            }
        }

        if theme != Theme::BrutalImpact {
            apply_theme_palette(buf, theme);
        }

        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                win_x,
                win_y,
                win_w,
                win_h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );

            let pt_dst = POINT { x: win_x, y: win_y };
            let size = SIZE {
                cx: win_w,
                cy: win_h,
            };
            let pt_src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: 0,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: 1,
            };
            let screen_dc = GetDC(None);
            let _ = UpdateLayeredWindow(
                self.hwnd,
                screen_dc,
                Some(&pt_dst),
                Some(&size),
                self.mem_dc,
                Some(&pt_src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            ReleaseDC(None, screen_dc);
        }
    }
}

impl Drop for ShatterOverlay {
    fn drop(&mut self) {
        unsafe {
            if !self.dib.is_invalid() {
                let _ = DeleteObject(self.dib);
            }
            let _ = DeleteDC(self.mem_dc);
        }
    }
}

#[inline]
fn apply_theme_palette(buf: &mut [u32], theme: Theme) {
    if theme == Theme::SakugaBw {
        return;
    }
    let (pri, sec, _) = theme.palette();
    for px in buf.iter_mut() {
        let a = (*px >> 24) & 0xFF;
        if a == 0 {
            continue;
        }
        let r = (*px >> 16) & 0xFF;
        let is_bright = r > (a / 2);
        let (tr, tg, tb) = if is_bright { sec } else { pri };
        let sr = (tr as u32 * a) / 255;
        let sg = (tg as u32 * a) / 255;
        let sb = (tb as u32 * a) / 255;
        *px = (a << 24) | (sr << 16) | (sg << 8) | sb;
    }
}

#[inline]
fn set_px_hard(buf: &mut [u32], w: i32, h: i32, x: i32, y: i32, r: u8, g: u8, b: u8) {
    if x < 0 || y < 0 || x >= w || y >= h {
        return;
    }
    buf[(y * w + x) as usize] = (0xFF << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
}

#[inline]
fn blend_px(buf: &mut [u32], w: i32, h: i32, x: i32, y: i32, r: u8, g: u8, b: u8, a: f32) {
    if x < 0 || y < 0 || x >= w || y >= h || a <= 0.05 {
        return;
    }
    if a >= 0.92 {
        set_px_hard(buf, w, h, x, y, r, g, b);
        return;
    }
    let idx = (y * w + x) as usize;
    let sa = a.clamp(0.0, 1.0);
    let sr = (r as f32 * sa) as u32;
    let sg = (g as f32 * sa) as u32;
    let sb = (b as f32 * sa) as u32;
    let sa_u = (sa * 255.0) as u32;

    let dst = buf[idx];
    let da = (dst >> 24) & 0xFF;
    let dr = (dst >> 16) & 0xFF;
    let dg = (dst >> 8) & 0xFF;
    let db = dst & 0xFF;

    let inv = 255 - sa_u;
    let out_a = (sa_u + ((da * inv) / 255)).min(255);
    let out_r = (sr + ((dr * inv) / 255)).min(255);
    let out_g = (sg + ((dg * inv) / 255)).min(255);
    let out_b = (sb + ((db * inv) / 255)).min(255);

    buf[idx] = (out_a << 24) | (out_r << 16) | (out_g << 8) | out_b;
}

/// Harsh, razor-sharp 1-bit style needle stroke (minimal AA for gritty anime ink look)
fn draw_harsh_needle(
    buf: &mut [u32],
    w: i32,
    h: i32,
    p0: (f32, f32),
    p1: (f32, f32),
    peak_width: f32,
    r: u8,
    g: u8,
    b: u8,
) {
    let min_x = (p0.0.min(p1.0) - peak_width - 1.0).floor().max(0.0) as i32;
    let max_x = (p0.0.max(p1.0) + peak_width + 1.0).ceil().min((w - 1) as f32) as i32;
    let min_y = (p0.1.min(p1.1) - peak_width - 1.0).floor().max(0.0) as i32;
    let max_y = (p0.1.max(p1.1) + peak_width + 1.0).ceil().min((h - 1) as f32) as i32;

    let vx = p1.0 - p0.0;
    let vy = p1.1 - p0.1;
    let len_sq = vx * vx + vy * vy;
    if len_sq < 0.0001 {
        return;
    }

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let px = x as f32 - p0.0;
            let py = y as f32 - p0.1;
            let t = ((px * vx + py * vy) / len_sq).clamp(0.0, 1.0);
            let profile = (1.0 - (2.0 * t - 0.85).abs()).clamp(0.0, 1.0);
            let half_t = (peak_width * 0.5) * profile;
            let proj_x = p0.0 + t * vx;
            let proj_y = p0.1 + t * vy;
            let dist_sq = (x as f32 - proj_x).powi(2) + (y as f32 - proj_y).powi(2);
            let thresh = half_t + 0.45;
            if dist_sq <= thresh * thresh {
                set_px_hard(buf, w, h, x, y, r, g, b);
            }
        }
    }
}

fn draw_harsh_tapered(
    buf: &mut [u32],
    w: i32,
    h: i32,
    p0: (f32, f32),
    p1: (f32, f32),
    w0: f32,
    w1: f32,
    r: u8,
    g: u8,
    b: u8,
) {
    let max_w = w0.max(w1);
    let min_x = (p0.0.min(p1.0) - max_w - 1.0).floor().max(0.0) as i32;
    let max_x = (p0.0.max(p1.0) + max_w + 1.0).ceil().min((w - 1) as f32) as i32;
    let min_y = (p0.1.min(p1.1) - max_w - 1.0).floor().max(0.0) as i32;
    let max_y = (p0.1.max(p1.1) + max_w + 1.0).ceil().min((h - 1) as f32) as i32;

    let vx = p1.0 - p0.0;
    let vy = p1.1 - p0.1;
    let len_sq = vx * vx + vy * vy;
    if len_sq < 0.0001 {
        return;
    }

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let px = x as f32 - p0.0;
            let py = y as f32 - p0.1;
            let t = ((px * vx + py * vy) / len_sq).clamp(0.0, 1.0);
            let half_t = (w0 + (w1 - w0) * t) * 0.5 + 0.4;
            let proj_x = p0.0 + t * vx;
            let proj_y = p0.1 + t * vy;
            let dist_sq = (x as f32 - proj_x).powi(2) + (y as f32 - proj_y).powi(2);
            if dist_sq <= half_t * half_t {
                set_px_hard(buf, w, h, x, y, r, g, b);
            }
        }
    }
}

fn draw_harsh_circle(buf: &mut [u32], w: i32, h: i32, cx: f32, cy: f32, r: f32, cr: u8, cg: u8, cb: u8) {
    let r_i = r.ceil() as i32;
    let cx_i = cx.round() as i32;
    let cy_i = cy.round() as i32;
    let r2 = r * r;
    for dy in -r_i..=r_i {
        for dx in -r_i..=r_i {
            if (dx * dx + dy * dy) as f32 <= r2 {
                set_px_hard(buf, w, h, cx_i + dx, cy_i + dy, cr, cg, cb);
            }
        }
    }
}

fn draw_chaotic_lightning(
    buf: &mut [u32],
    w: i32,
    h: i32,
    lcx: f32,
    lcy: f32,
    boil: u32,
    expand: f32,
    fade: f32,
    inverted: bool,
) {
    let base_angles: &[f32] = &[0.18, 0.72, 1.38, 2.08, 2.72, 3.35, 4.02, 4.72, 5.38, 5.95];
    let reach = (0.55 + expand * 0.85).clamp(0.0, 1.0);
    let (cr, cg, cb) = if inverted { (255, 255, 255) } else { (5, 5, 7) };
    let (or, og, ob) = if inverted { (5, 5, 7) } else { (255, 255, 255) };

    for (bi, &base_a) in base_angles.iter().enumerate() {
        let len = (145.0 + rand_f32(bi as u32 * 53 + boil) * 75.0) * reach;
        let mut prev = (lcx, lcy);
        let mut ang = base_a + (rand_f32(bi as u32 * 19 + boil) - 0.5) * 0.16;
        let segs = 5;
        for s in 1..=segs {
            let t = s as f32 / segs as f32;
            let k = rand_f32((bi * 31 + s * 17) as u32 + boil * 7) - 0.5;
            ang += k * 0.72;
            let curr = (
                prev.0 + ang.cos() * (len / segs as f32),
                prev.1 + ang.sin() * (len / segs as f32),
            );
            let w0 = (4.2 * (1.0 - (t - 0.2).max(0.0)) * (0.45 + 0.55 * fade)).max(0.8);
            let w1 = (4.2 * (1.0 - t) * (0.45 + 0.55 * fade)).max(0.4);
            draw_harsh_tapered(buf, w, h, prev, curr, w0 + 1.8, w1 + 1.2, or, og, ob);
            draw_harsh_tapered(buf, w, h, prev, curr, w0, w1, cr, cg, cb);
            prev = curr;
        }
    }
}

fn draw_yutapon_chunk(
    buf: &mut [u32],
    w: i32,
    h: i32,
    ch: &YutaponChunk,
    fade: f32,
    inverted: bool,
) {
    let sc = 0.55 + 0.45 * fade;
    let hw = ch.w * 0.5 * sc;
    let hh = ch.h * 0.5 * sc;
    if hw < 1.2 || hh < 1.2 {
        return;
    }
    let ca = ch.angle.cos();
    let sa = ch.angle.sin();
    let rot = |lx: f32, ly: f32| -> (f32, f32) {
        (ch.x + lx * ca - ly * sa, ch.y + lx * sa + ly * ca)
    };
    // Irregular angular rock/cube quad
    let p0 = rot(-hw * 1.1, -hh * 0.85);
    let p1 = rot(hw * 0.9, -hh * 1.05);
    let p2 = rot(hw * 1.15, hh * 0.8);
    let p3 = rot(-hw * 0.85, hh * 1.1);

    let use_white = ch.is_white != inverted;
    let (fr, fg, fb) = if use_white { (255, 255, 255) } else { (6, 6, 8) };
    let (or, og, ob) = if use_white { (6, 6, 8) } else { (255, 255, 255) };

    // Crisp cel-shaded quad + hard contrasting outline
    draw_filled_triangle(buf, w, h, p0, p1, p2, fr, fg, fb, 1.0);
    draw_filled_triangle(buf, w, h, p0, p2, p3, fr, fg, fb, 1.0);
    draw_harsh_tapered(buf, w, h, p0, p1, 1.6, 1.6, or, og, ob);
    draw_harsh_tapered(buf, w, h, p1, p2, 1.6, 1.6, or, og, ob);
    draw_harsh_tapered(buf, w, h, p2, p3, 1.6, 1.6, or, og, ob);
    draw_harsh_tapered(buf, w, h, p3, p0, 1.6, 1.6, or, og, ob);
}

fn draw_extending_border_outline(
    buf: &mut [u32],
    w: i32,
    h: i32,
    side: EdgeSide,
    lcx: f32,
    lcy: f32,
    reach: f32,
    peak_hw: f32,
    inverted: bool,
    boil: u32,
    alpha: f32,
) {
    let (core_rgb, edge_rgb) = if inverted {
        ((255, 255, 255), (5, 5, 7))
    } else {
        ((5, 5, 7), (255, 255, 255))
    };

    match side {
        EdgeSide::Left | EdgeSide::Right => {
            let up_span = lcy * reach;
            let down_span = (h as f32 - lcy) * reach;
            let y_min = (lcy - up_span).floor().max(0.0) as i32;
            let y_max = (lcy + down_span).ceil().min((h - 1) as f32) as i32;
            let max_d = up_span.max(down_span).max(1.0);
            let cx_i = lcx.round() as i32;

            for y in y_min..=y_max {
                let d = ((y as f32 - lcy).abs() / max_d).clamp(0.0, 1.0);
                let boil_jit = ((rand_f32((y / 6) as u32 + boil * 41) - 0.5) * 3.5 * (1.0 - d * 0.5)) as i32;
                let hw = 0.8 + peak_hw * (1.0 - d).powf(1.2);
                let outer = (hw + 1.6).ceil() as i32;
                for dx in -outer..=outer {
                    let adx = dx.abs() as f32;
                    if adx <= hw {
                        blend_px(buf, w, h, cx_i + boil_jit + dx, y, core_rgb.0, core_rgb.1, core_rgb.2, alpha);
                    } else {
                        blend_px(buf, w, h, cx_i + boil_jit + dx, y, edge_rgb.0, edge_rgb.1, edge_rgb.2, alpha);
                    }
                }
            }
        }
        EdgeSide::Top | EdgeSide::Bottom => {
            let left_span = lcx * reach;
            let right_span = (w as f32 - lcx) * reach;
            let x_min = (lcx - left_span).floor().max(0.0) as i32;
            let x_max = (lcx + right_span).ceil().min((w - 1) as f32) as i32;
            let max_d = left_span.max(right_span).max(1.0);
            let cy_i = lcy.round() as i32;

            for x in x_min..=x_max {
                let d = ((x as f32 - lcx).abs() / max_d).clamp(0.0, 1.0);
                let boil_jit = ((rand_f32((x / 6) as u32 + boil * 41) - 0.5) * 3.5 * (1.0 - d * 0.5)) as i32;
                let hw = 0.8 + peak_hw * (1.0 - d).powf(1.2);
                let outer = (hw + 1.6).ceil() as i32;
                for dy in -outer..=outer {
                    let ady = dy.abs() as f32;
                    if ady <= hw {
                        blend_px(buf, w, h, x, cy_i + boil_jit + dy, core_rgb.0, core_rgb.1, core_rgb.2, alpha);
                    } else {
                        blend_px(buf, w, h, x, cy_i + boil_jit + dy, edge_rgb.0, edge_rgb.1, edge_rgb.2, alpha);
                    }
                }
            }
        }
    }
}

fn draw_ink_disc(
    buf: &mut [u32],
    w: i32,
    h: i32,
    lcx: f32,
    lcy: f32,
    side: EdgeSide,
    rx_long: f32,
    ry_short: f32,
    inverted: bool,
    boil: u32,
    alpha: f32,
) {
    let (rx, ry) = match side {
        EdgeSide::Top | EdgeSide::Bottom => (rx_long, ry_short),
        EdgeSide::Left | EdgeSide::Right => (ry_short, rx_long),
    };
    let min_x = (lcx - rx - 8.0).floor().max(0.0) as i32;
    let max_x = (lcx + rx + 8.0).ceil().min((w - 1) as f32) as i32;
    let min_y = (lcy - ry - 8.0).floor().max(0.0) as i32;
    let max_y = (lcy + ry + 8.0).ceil().min((h - 1) as f32) as i32;

    let (outer_c, inner_c) = if inverted {
        ((255u8, 255u8, 255u8), (6u8, 6u8, 8u8))
    } else {
        ((6u8, 6u8, 8u8), (255u8, 255u8, 255u8))
    };

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let dx = x as f32 - lcx;
            let dy = y as f32 - lcy;
            let ang = dy.atan2(dx);
            let wobble = 1.0 + (ang * 15.0 + boil as f32).sin() * 0.055 + (ang * 31.0).cos() * 0.03;
            let nx = dx / (rx * wobble);
            let ny = dy / (ry * wobble);
            let d = (nx * nx + ny * ny).sqrt();
            if d <= 1.0 {
                if d > 0.60 {
                    blend_px(buf, w, h, x, y, outer_c.0, outer_c.1, outer_c.2, alpha);
                } else {
                    blend_px(buf, w, h, x, y, inner_c.0, inner_c.1, inner_c.2, alpha);
                }
            }
        }
    }

    for i in 0..22 {
        let ang = (i as f32 / 22.0) * TAU + (rand_f32(boil * 17 + i) - 0.5) * 0.08;
        let r0 = 0.92;
        let r1 = 1.15 + rand_f32(boil * 29 + i) * 0.25;
        let p0 = (lcx + ang.cos() * rx * r0, lcy + ang.sin() * ry * r0);
        let p1 = (lcx + ang.cos() * rx * r1, lcy + ang.sin() * ry * r1);
        draw_harsh_needle(buf, w, h, p0, p1, 1.8, outer_c.0, outer_c.1, outer_c.2);
    }
}

fn draw_ink_pillar(
    buf: &mut [u32],
    w: i32,
    h: i32,
    lcx: f32,
    lcy: f32,
    side: EdgeSide,
    half_width: f32,
    length: f32,
    inverted: bool,
    boil: u32,
    alpha: f32,
) {
    let (core, rim) = if inverted {
        ((255u8, 255u8, 255u8), (5u8, 5u8, 7u8))
    } else {
        ((5u8, 5u8, 7u8), (255u8, 255u8, 255u8))
    };

    let steps = length as i32;
    match side {
        EdgeSide::Top | EdgeSide::Bottom => {
            let dir: f32 = if side == EdgeSide::Top { -1.0 } else { 1.0 };
            let cx_i = lcx.round() as i32;
            for i in 0..=steps {
                let y = (lcy + dir * i as f32).round() as i32;
                let t = i as f32 / length;
                let flare = if t < 0.14 { 1.0 + (0.14 - t) * 2.8 } else { 1.0 };
                let wobble = (i as f32 * 0.31 + boil as f32 * 0.7).sin() * 2.1;
                let hw = half_width * flare + wobble;
                let outer = (hw + 2.0).ceil() as i32;
                for dx in -outer..=outer {
                    let adx = dx.abs() as f32;
                    if adx <= hw {
                        blend_px(buf, w, h, cx_i + dx, y, core.0, core.1, core.2, alpha);
                    } else {
                        blend_px(buf, w, h, cx_i + dx, y, rim.0, rim.1, rim.2, alpha);
                    }
                }
                if i % 7 == 0 && i > 10 {
                    let side_s = if (i / 7) % 2 == 0 { 1.0 } else { -1.0 };
                    let p0 = (lcx + side_s * (hw + 1.0), lcy + dir * i as f32);
                    let p1 = (lcx + side_s * (hw + 20.0), lcy + dir * (i as f32 + 13.0));
                    draw_harsh_needle(buf, w, h, p0, p1, 1.8, core.0, core.1, core.2);
                }
            }
        }
        EdgeSide::Left | EdgeSide::Right => {
            let dir: f32 = if side == EdgeSide::Left { -1.0 } else { 1.0 };
            let cy_i = lcy.round() as i32;
            for i in 0..=steps {
                let x = (lcx + dir * i as f32).round() as i32;
                let t = i as f32 / length;
                let flare = if t < 0.14 { 1.0 + (0.14 - t) * 2.8 } else { 1.0 };
                let wobble = (i as f32 * 0.31 + boil as f32 * 0.7).sin() * 2.1;
                let hw = half_width * flare + wobble;
                let outer = (hw + 2.0).ceil() as i32;
                for dy in -outer..=outer {
                    let ady = dy.abs() as f32;
                    if ady <= hw {
                        blend_px(buf, w, h, x, cy_i + dy, core.0, core.1, core.2, alpha);
                    } else {
                        blend_px(buf, w, h, x, cy_i + dy, rim.0, rim.1, rim.2, alpha);
                    }
                }
                if i % 7 == 0 && i > 10 {
                    let side_s = if (i / 7) % 2 == 0 { 1.0 } else { -1.0 };
                    let p0 = (lcx + dir * i as f32, lcy + side_s * (hw + 1.0));
                    let p1 = (lcx + dir * (i as f32 + 13.0), lcy + side_s * (hw + 20.0));
                    draw_harsh_needle(buf, w, h, p0, p1, 1.8, core.0, core.1, core.2);
                }
            }
        }
    }
}

fn draw_chaotic_starburst(
    buf: &mut [u32],
    w: i32,
    h: i32,
    cx: f32,
    cy: f32,
    outer_r: f32,
    inner_r: f32,
    spikes: usize,
    boil: u32,
    r: u8,
    g: u8,
    b: u8,
) {
    let total = spikes * 2;
    for i in 0..total {
        let a0 = (i as f32 / total as f32) * TAU + (rand_f32(boil * 13 + i as u32) - 0.5) * 0.06;
        let a1 = ((i + 1) as f32 / total as f32) * TAU + (rand_f32(boil * 13 + (i + 1) as u32) - 0.5) * 0.06;
        let r0 = if i % 2 == 0 {
            outer_r * (0.65 + rand_f32(boil * 29 + i as u32) * 0.55)
        } else {
            inner_r * (0.7 + rand_f32(boil * 37 + i as u32) * 0.45)
        };
        let r1 = if (i + 1) % 2 == 0 {
            outer_r * (0.65 + rand_f32(boil * 29 + (i + 1) as u32) * 0.55)
        } else {
            inner_r * (0.7 + rand_f32(boil * 37 + (i + 1) as u32) * 0.45)
        };
        let p0 = (cx, cy);
        let p1 = (cx + a0.cos() * r0, cy + a0.sin() * r0);
        let p2 = (cx + a1.cos() * r1, cy + a1.sin() * r1);
        draw_filled_triangle(buf, w, h, p0, p1, p2, r, g, b, 1.0);
    }
}

fn draw_progress_arc(
    buf: &mut [u32],
    w: i32,
    h: i32,
    cx: f32,
    cy: f32,
    radius: f32,
    progress: f32,
    r: u8,
    g: u8,
    b: u8,
    thickness: f32,
) {
    let steps = (64.0 * progress).ceil() as i32;
    if steps < 2 {
        return;
    }
    let mut prev = (cx, cy - radius);
    for i in 1..=steps {
        let ang = -std::f32::consts::FRAC_PI_2 + (i as f32 / 64.0) * TAU;
        let curr = (cx + ang.cos() * radius, cy + ang.sin() * radius);
        draw_harsh_tapered(buf, w, h, prev, curr, thickness, thickness, r, g, b);
        prev = curr;
    }
}

fn draw_filled_triangle(
    buf: &mut [u32],
    w: i32,
    h: i32,
    p0: (f32, f32),
    p1: (f32, f32),
    p2: (f32, f32),
    r: u8,
    g: u8,
    b: u8,
    alpha: f32,
) {
    let min_x = p0.0.min(p1.0).min(p2.0).floor().max(0.0) as i32;
    let max_x = p0.0.max(p1.0).max(p2.0).ceil().min((w - 1) as f32) as i32;
    let min_y = p0.1.min(p1.1).min(p2.1).floor().max(0.0) as i32;
    let max_y = p0.1.max(p1.1).max(p2.1).ceil().min((h - 1) as f32) as i32;

    let edge = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| -> f32 {
        (c.0 - a.0) * (b.1 - a.1) - (c.1 - a.1) * (b.0 - a.0)
    };

    let area = edge(p0, p1, p2);
    if area.abs() < 0.1 {
        return;
    }
    let sign = if area > 0.0 { 1.0 } else { -1.0 };

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let pt = (x as f32 + 0.5, y as f32 + 0.5);
            let w0 = edge(p1, p2, pt) * sign;
            let w1 = edge(p2, p0, pt) * sign;
            let w2 = edge(p0, p1, pt) * sign;
            if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                if alpha >= 0.99 {
                    set_px_hard(buf, w, h, x, y, r, g, b);
                } else {
                    blend_px(buf, w, h, x, y, r, g, b, alpha);
                }
            }
        }
    }
}

#[inline]
fn fill_rect_premul(
    buf: &mut [u32],
    w: i32,
    h: i32,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    r: u8,
    g: u8,
    b: u8,
    a: u8,
) {
    if a == 0 {
        return;
    }
    let rx0 = x0.max(0);
    let ry0 = y0.max(0);
    let rx1 = x1.min(w);
    let ry1 = y1.min(h);
    if rx0 >= rx1 || ry0 >= ry1 {
        return;
    }
    let sr = (r as u32 * a as u32) / 255;
    let sg = (g as u32 * a as u32) / 255;
    let sb = (b as u32 * a as u32) / 255;
    let px_val = ((a as u32) << 24) | (sr << 16) | (sg << 8) | sb;
    if a == 255 {
        for y in ry0..ry1 {
            let row = (y * w) as usize;
            buf[row + rx0 as usize..row + rx1 as usize].fill(px_val);
        }
    } else {
        let inv = 255 - a as u32;
        for y in ry0..ry1 {
            let row = (y * w) as usize;
            for x in rx0..rx1 {
                let dst = buf[row + x as usize];
                if dst == 0 {
                    buf[row + x as usize] = px_val;
                } else {
                    let da = (dst >> 24) & 0xFF;
                    let dr = (dst >> 16) & 0xFF;
                    let dg = (dst >> 8) & 0xFF;
                    let db = dst & 0xFF;
                    let oa = (a as u32 + (da * inv) / 255).min(255);
                    let or = (sr + (dr * inv) / 255).min(255);
                    let og = (sg + (dg * inv) / 255).min(255);
                    let ob = (sb + (db * inv) / 255).min(255);
                    buf[row + x as usize] = (oa << 24) | (or << 16) | (og << 8) | ob;
                }
            }
        }
    }
}

/// Fast scanline triangle rasterizer for fullscreen brutal anime impact rendering.
fn fill_triangle_fast(
    buf: &mut [u32],
    w: i32,
    h: i32,
    mut p0: (f32, f32),
    mut p1: (f32, f32),
    mut p2: (f32, f32),
    r: u8,
    g: u8,
    b: u8,
    a: u8,
) {
    if a == 0 {
        return;
    }
    if p1.1 < p0.1 {
        std::mem::swap(&mut p0, &mut p1);
    }
    if p2.1 < p0.1 {
        std::mem::swap(&mut p0, &mut p2);
    }
    if p2.1 < p1.1 {
        std::mem::swap(&mut p1, &mut p2);
    }

    let total_h = p2.1 - p0.1;
    if total_h < 0.25 {
        return;
    }

    let y_start = p0.1.ceil().max(0.0) as i32;
    let y_end = p2.1.floor().min((h - 1) as f32) as i32;
    if y_start > y_end {
        return;
    }

    let sr = (r as u32 * a as u32) / 255;
    let sg = (g as u32 * a as u32) / 255;
    let sb = (b as u32 * a as u32) / 255;
    let px_val = ((a as u32) << 24) | (sr << 16) | (sg << 8) | sb;
    let inv = 255 - a as u32;

    for y in y_start..=y_end {
        let fy = y as f32 + 0.5;
        let xa = p0.0 + (p2.0 - p0.0) * ((fy - p0.1) / total_h);
        let xb = if fy < p1.1 {
            let seg = (p1.1 - p0.1).max(0.001);
            p0.0 + (p1.0 - p0.0) * ((fy - p0.1) / seg)
        } else {
            let seg = (p2.1 - p1.1).max(0.001);
            p1.0 + (p2.0 - p1.0) * ((fy - p1.1) / seg)
        };
        let (xl, xr) = if xa < xb { (xa, xb) } else { (xb, xa) };
        let x0 = xl.floor().max(0.0) as i32;
        let x1 = xr.ceil().min((w - 1) as f32) as i32;
        if x0 > x1 {
            continue;
        }
        let row = (y * w) as usize;
        if a == 255 {
            buf[row + x0 as usize..=row + x1 as usize].fill(px_val);
        } else {
            for x in x0..=x1 {
                let dst = buf[row + x as usize];
                if dst == 0 {
                    buf[row + x as usize] = px_val;
                } else {
                    let da = (dst >> 24) & 0xFF;
                    let dr = (dst >> 16) & 0xFF;
                    let dg = (dst >> 8) & 0xFF;
                    let db = dst & 0xFF;
                    let oa = (a as u32 + (da * inv) / 255).min(255);
                    let or = (sr + (dr * inv) / 255).min(255);
                    let og = (sg + (dg * inv) / 255).min(255);
                    let ob = (sb + (db * inv) / 255).min(255);
                    buf[row + x as usize] = (oa << 24) | (or << 16) | (og << 8) | ob;
                }
            }
        }
    }
}

fn draw_fast_tapered_quad(
    buf: &mut [u32],
    w: i32,
    h: i32,
    p0: (f32, f32),
    p1: (f32, f32),
    w0: f32,
    w1: f32,
    r: u8,
    g: u8,
    b: u8,
    a: u8,
) {
    let dx = p1.0 - p0.0;
    let dy = p1.1 - p0.1;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 0.5 {
        return;
    }
    let nx = -dy / len;
    let ny = dx / len;
    let h0 = w0 * 0.5;
    let h1 = w1 * 0.5;
    let a0 = (p0.0 + nx * h0, p0.1 + ny * h0);
    let b0 = (p0.0 - nx * h0, p0.1 - ny * h0);
    let a1 = (p1.0 + nx * h1, p1.1 + ny * h1);
    let b1 = (p1.0 - nx * h1, p1.1 - ny * h1);
    fill_triangle_fast(buf, w, h, a0, b0, a1, r, g, b, a);
    fill_triangle_fast(buf, w, h, b0, b1, a1, r, g, b, a);
}

fn draw_brutal_shockwave_ring(
    buf: &mut [u32],
    w: i32,
    h: i32,
    cx: f32,
    cy: f32,
    radius: f32,
    thickness: f32,
    boil: u32,
    r: u8,
    g: u8,
    b: u8,
    a: u8,
) {
    let segs = 40;
    for i in 0..segs {
        let a0 = (i as f32 / segs as f32) * TAU;
        let a1 = ((i + 1) as f32 / segs as f32) * TAU;
        let j0 = 1.0 + (rand_f32(boil * 41 + i as u32) - 0.5) * 0.14;
        let j1 = 1.0 + (rand_f32(boil * 41 + ((i + 1) % segs) as u32) - 0.5) * 0.14;
        let r0 = radius * j0;
        let r1 = radius * j1;
        let p0 = (cx + a0.cos() * r0, cy + a0.sin() * r0);
        let p1 = (cx + a1.cos() * r1, cy + a1.sin() * r1);
        draw_fast_tapered_quad(buf, w, h, p0, p1, thickness, thickness * 0.85, r, g, b, a);
    }
}

fn draw_brutal_lightning(
    buf: &mut [u32],
    w: i32,
    h: i32,
    ox: f32,
    oy: f32,
    max_dim: f32,
    boil: u32,
    expand: f32,
    fade: f32,
    inverted: bool,
    rgb_split: f32,
) {
    let (cr, cg, cb) = if inverted { (255, 255, 255) } else { (6, 6, 9) };
    let (or, og, ob) = if inverted { (6, 6, 9) } else { (255, 255, 255) };
    let alpha = (fade.powf(0.45) * 255.0).clamp(0.0, 255.0) as u8;
    let reach = (0.35 + expand * 0.85).clamp(0.0, 1.15);

    let bolts = 14;
    for bi in 0..bolts {
        let base_a = (bi as f32 / bolts as f32) * TAU + (rand_f32(bi as u32 * 23 + 5) - 0.5) * 0.22;
        let len = max_dim * (0.42 + rand_f32(bi as u32 * 59 + boil) * 0.48) * reach;
        let mut prev = (ox, oy);
        let mut ang = base_a + (rand_f32(bi as u32 * 19 + boil) - 0.5) * 0.12;
        let segs = 7;
        for s in 1..=segs {
            let t = s as f32 / segs as f32;
            let k = rand_f32((bi * 37 + s * 19) as u32 + boil * 11) - 0.5;
            ang += k * 0.62;
            let curr = (
                prev.0 + ang.cos() * (len / segs as f32),
                prev.1 + ang.sin() * (len / segs as f32),
            );
            let w0 = (11.0 * (1.0 - t * 0.65) * (0.45 + 0.55 * fade)).max(1.5);
            let w1 = (11.0 * (1.0 - t * 0.92) * (0.45 + 0.55 * fade)).max(0.8);

            if rgb_split > 0.5 {
                let sp0 = (prev.0 + rgb_split, prev.1 - rgb_split * 0.45);
                let sp1 = (curr.0 + rgb_split, curr.1 - rgb_split * 0.45);
                draw_fast_tapered_quad(buf, w, h, sp0, sp1, w0 + 3.0, w1 + 2.0, 239, 35, 60, (alpha as f32 * 0.78) as u8);
                let cp0 = (prev.0 - rgb_split, prev.1 + rgb_split * 0.45);
                let cp1 = (curr.0 - rgb_split, curr.1 + rgb_split * 0.45);
                draw_fast_tapered_quad(buf, w, h, cp0, cp1, w0 + 2.0, w1 + 1.5, 34, 211, 238, (alpha as f32 * 0.65) as u8);
            }

            draw_fast_tapered_quad(buf, w, h, prev, curr, w0 + 4.0, w1 + 3.0, or, og, ob, alpha);
            draw_fast_tapered_quad(buf, w, h, prev, curr, w0, w1, cr, cg, cb, alpha);
            prev = curr;
        }
    }
}

fn render_brutal_fullscreen_impact(
    buf: &mut [u32],
    w: i32,
    h: i32,
    side: EdgeSide,
    lcx: f32,
    lcy: f32,
    start: Instant,
    rays: &[PencilRay],
    chunks: &[YutaponChunk],
    splatters: &[InkSplatter],
    snapshot_bits: &[u8],
) {
    let t = start.elapsed().as_secs_f32();
    let norm = (t / BRUTAL_DURATION).clamp(0.0, 1.0);
    let fade = (1.0 - norm).clamp(0.0, 1.0);
    // Anime 14-15fps timing (~67ms per beat) so impact frames & shake read clearly on 165Hz displays
    let boil = (t * 15.0) as u32 + 1;
    let shake_tick = (t * 15.0) as u32 + 1;

    // Decaying chunky anime camera shake offset (15fps directional kicks)
    let shake_amp = 46.0 * (1.0 - norm).powf(1.55);
    let shake_ang = rand_f32(shake_tick * 97 + 13) * TAU;
    let sx = shake_ang.cos() * shake_amp;
    let sy = shake_ang.sin() * shake_amp;

    let ox = lcx + sx;
    let oy = lcy + sy;
    let max_dim = ((w as f32).powi(2) + (h as f32).powi(2)).sqrt();

    // 4-frame 1-bit B&W anime impact inversion strobe at ~14.3 fps (70ms per frame)
    let in_impact_strobe = t < 0.280;
    let invert_desktop = (t < 0.070) || (t >= 0.140 && t < 0.210);
    let inverted = invert_desktop;

    if in_impact_strobe {
        if snapshot_bits.len() == (w * h) as usize {
            let black_px: u32 = 0xFF00_0000;
            let white_px: u32 = 0xFFFF_FFFF;
            let sx_i = sx.round() as i32;
            let sy_i = sy.round() as i32;
            let w_u = w as usize;
            for y in 0..h {
                let src_y = (y - sy_i).clamp(0, h - 1) as usize;
                let dst_row = &mut buf[(y as usize * w_u)..((y as usize + 1) * w_u)];
                let src_row = &snapshot_bits[(src_y * w_u)..((src_y + 1) * w_u)];
                for x in 0..w_u {
                    let src_x = (x as i32 - sx_i).clamp(0, w - 1) as usize;
                    let is_bright = src_row[src_x] != 0;
                    dst_row[x] = if is_bright != invert_desktop {
                        white_px
                    } else {
                        black_px
                    };
                }
            }
        } else if invert_desktop {
            buf.fill(0xFF00_0000);
        } else {
            buf.fill(0xFFFF_FFFF);
        }
    }

    let rgb_split = if t < 0.28 {
        (1.0 - t / 0.28) * 18.0
    } else {
        0.0
    };

    // 2. Fullscreen concentration speedlines (集中線) from outer screen edges toward impact
    let ray_alpha = (fade.powf(0.45) * 255.0).clamp(0.0, 255.0) as u8;
    for (i, ray) in rays.iter().enumerate() {
        let j_ang = ray.angle + (rand_f32(boil * 193 + i as u32) - 0.5) * 0.03;
        let r0 = ray.inner_r * (0.7 + norm * 0.9);
        let r1 = ray.outer_r.max(max_dim * 0.85);
        if r1 > r0 {
            let p0 = (ox + j_ang.cos() * r0, oy + j_ang.sin() * r0);
            let p1 = (ox + j_ang.cos() * r1, oy + j_ang.sin() * r1);
            let w_outer = ray.peak_width * (1.2 + 1.4 * fade);
            let (cr, cg, cb) = if ray.is_white != inverted {
                (255, 255, 255)
            } else {
                (5, 5, 8)
            };
            if rgb_split > 1.0 && i % 3 == 0 {
                draw_fast_tapered_quad(
                    buf,
                    w,
                    h,
                    (p0.0 + rgb_split, p0.1),
                    (p1.0 + rgb_split, p1.1),
                    0.5,
                    w_outer * 1.1,
                    239,
                    35,
                    60,
                    (ray_alpha as f32 * 0.65) as u8,
                );
            }
            draw_fast_tapered_quad(buf, w, h, p0, p1, 0.5, w_outer, cr, cg, cb, ray_alpha);
        }
    }

    // 3. Horizontal screen-tear / impact shear bars (creates violent screen-shake & glitch feel)
    if t < 0.30 {
        let tear_fade = (1.0 - t / 0.30).clamp(0.0, 1.0);
        let tear_alpha = (tear_fade * 225.0) as u8;
        let bars = 12;
        for bi in 0..bars {
            let s = shake_tick * 131 + bi * 29;
            let bar_y = (rand_f32(s) * h as f32) as i32;
            let bar_h = 3 + (rand_f32(s + 1) * 18.0 * tear_fade) as i32;
            let bar_x = ((rand_f32(s + 2) - 0.15) * w as f32 * 0.6) as i32 + sx as i32;
            let bar_w = (w as f32 * (0.28 + rand_f32(s + 3) * 0.65)) as i32;
            let (tr, tg, tb) = match bi % 4 {
                0 => (239, 35, 60),
                1 => (255, 255, 255),
                2 => (34, 211, 238),
                _ => (5, 5, 8),
            };
            fill_rect_premul(buf, w, h, bar_x, bar_y, bar_x + bar_w, bar_y + bar_h, tr, tg, tb, tear_alpha);
        }
    }

    // 4. Giant anime diagonal impact slash across the screen
    if t < 0.26 {
        let sf = 1.0 - t / 0.26;
        let slash_ang: f32 = match side {
            EdgeSide::Left | EdgeSide::Right => 0.42,
            EdgeSide::Top | EdgeSide::Bottom => -0.38,
        };
        let half_len = max_dim * 0.72;
        let p0 = (ox - slash_ang.cos() * half_len, oy - slash_ang.sin() * half_len);
        let p1 = (ox + slash_ang.cos() * half_len, oy + slash_ang.sin() * half_len);
        let sw = 46.0 * sf;
        let sa = (sf.powf(0.4) * 255.0) as u8;
        let (sc, oc) = if inverted {
            ((5, 5, 8), (255, 255, 255))
        } else {
            ((255, 255, 255), (5, 5, 8))
        };
        draw_fast_tapered_quad(buf, w, h, (p0.0 + rgb_split, p0.1 - rgb_split * 0.5), (p1.0 + rgb_split, p1.1 - rgb_split * 0.5), 2.0, sw * 1.15, 239, 35, 60, (sa as f32 * 0.8) as u8);
        draw_fast_tapered_quad(buf, w, h, p0, p1, 2.0, sw + 12.0, oc.0, oc.1, oc.2, sa);
        draw_fast_tapered_quad(buf, w, h, p0, p1, 1.0, sw, sc.0, sc.1, sc.2, sa);
    }

    // 5. Giant screen-spanning lightning cracks
    draw_brutal_lightning(buf, w, h, ox, oy, max_dim, boil, norm, fade, inverted, rgb_split);

    // 6. Double expanding cel-shaded shockwave rings
    let ring_alpha = (fade.powf(0.55) * 255.0).clamp(0.0, 255.0) as u8;
    let r_outer = 90.0 + norm * (max_dim * 0.65);
    let r_inner = 40.0 + norm * (max_dim * 0.42);
    let (rc, roc) = if inverted {
        ((255, 255, 255), (5, 5, 8))
    } else {
        ((5, 5, 8), (255, 255, 255))
    };
    draw_brutal_shockwave_ring(buf, w, h, ox, oy, r_outer, 16.0 * fade + 3.0, boil, roc.0, roc.1, roc.2, ring_alpha);
    draw_brutal_shockwave_ring(buf, w, h, ox, oy, r_outer, 9.0 * fade + 1.5, boil, rc.0, rc.1, rc.2, ring_alpha);
    if rgb_split > 1.0 {
        draw_brutal_shockwave_ring(buf, w, h, ox + rgb_split, oy - rgb_split * 0.5, r_inner, 10.0 * fade + 2.0, boil + 3, 239, 35, 60, (ring_alpha as f32 * 0.8) as u8);
    }
    draw_brutal_shockwave_ring(buf, w, h, ox, oy, r_inner, 8.0 * fade + 2.0, boil + 5, 255, 255, 255, ring_alpha);

    // 7. Brutal ink splatters & Yutapon angular debris flying across the screen (shifted by camera shake!)
    let sp_alpha = (fade.powf(0.5) * 255.0).clamp(0.0, 255.0) as u8;
    for sp in splatters {
        let r = sp.radius * (0.45 + 0.55 * fade);
        if r < 1.0 {
            continue;
        }
        let use_white = sp.is_white != inverted;
        let (cr, cg, cb) = if use_white { (255, 255, 255) } else { (5, 5, 8) };
        let dx = sp.angle.cos() * r * sp.stretch;
        let dy = sp.angle.sin() * r * sp.stretch;
        let p0 = (sp.x + sx - dx * 0.4, sp.y + sy - dy * 0.4);
        let p1 = (sp.x + sx + dx, sp.y + sy + dy);
        draw_fast_tapered_quad(buf, w, h, p0, p1, r * 1.4, 1.0, cr, cg, cb, sp_alpha);
    }

    for ch in chunks {
        let sc = 0.6 + 0.55 * fade;
        let hw = ch.w * 0.5 * sc;
        let hh = ch.h * 0.5 * sc;
        if hw < 1.5 || hh < 1.5 {
            continue;
        }
        let ca = ch.angle.cos();
        let sa = ch.angle.sin();
        let rot = |lx: f32, ly: f32| -> (f32, f32) {
            (ch.x + sx + lx * ca - ly * sa, ch.y + sy + lx * sa + ly * ca)
        };
        let p0 = rot(-hw * 1.15, -hh * 0.85);
        let p1 = rot(hw * 0.95, -hh * 1.1);
        let p2 = rot(hw * 1.2, hh * 0.85);
        let p3 = rot(-hw * 0.9, hh * 1.15);
        let use_white = ch.is_white != inverted;
        let (fr, fg, fb) = if use_white { (255, 255, 255) } else { (6, 6, 8) };
        let (or, og, ob) = if use_white { (6, 6, 8) } else { (255, 255, 255) };
        fill_triangle_fast(buf, w, h, p0, p1, p2, fr, fg, fb, 255);
        fill_triangle_fast(buf, w, h, p0, p2, p3, fr, fg, fb, 255);
        draw_fast_tapered_quad(buf, w, h, p0, p1, 2.2, 2.2, or, og, ob, 255);
        draw_fast_tapered_quad(buf, w, h, p1, p2, 2.2, 2.2, or, og, ob, 255);
        draw_fast_tapered_quad(buf, w, h, p2, p3, 2.2, 2.2, or, og, ob, 255);
        draw_fast_tapered_quad(buf, w, h, p3, p0, 2.2, 2.2, or, og, ob, 255);
    }

    // 8. Shaking outer monitor border frame (makes the entire screen look like it's rattling!)
    let border_t = (26.0 * fade + 4.0) as i32;
    let border_a = (fade.powf(0.4) * 245.0).clamp(0.0, 245.0) as u8;
    let (br, bg, bb) = if inverted { (255, 255, 255) } else { (5, 5, 8) };
    let bsx = sx.round() as i32;
    let bsy = sy.round() as i32;
    // Top, Bottom, Left, Right shaking vignette borders
    fill_rect_premul(buf, w, h, 0, 0, w, (border_t + bsy.abs()).min(h), br, bg, bb, border_a);
    fill_rect_premul(buf, w, h, 0, (h - border_t - bsy.abs()).max(0), w, h, br, bg, bb, border_a);
    fill_rect_premul(buf, w, h, 0, 0, (border_t + bsx.abs()).min(w), h, br, bg, bb, border_a);
    fill_rect_premul(buf, w, h, (w - border_t - bsx.abs()).max(0), 0, w, h, br, bg, bb, border_a);
    // Crimson inner shock rim on border
    if t < 0.25 {
        let rim_a = ((1.0 - t / 0.25) * 200.0) as u8;
        let rt = (border_t + 5).min(60);
        fill_rect_premul(buf, w, h, rt, rt, w - rt, rt + 4, 239, 35, 60, rim_a);
        fill_rect_premul(buf, w, h, rt, h - rt - 4, w - rt, h - rt, 239, 35, 60, rim_a);
    }

    // 9. Central starburst core at impact point
    if t < 0.16 {
        let (fr, fg, fb) = if inverted { (5, 5, 8) } else { (255, 255, 255) };
        let (or, og, ob) = if inverted { (255, 255, 255) } else { (5, 5, 8) };
        let core_r = 280.0 * (1.0 - t / 0.16 * 0.4);
        draw_chaotic_starburst(buf, w, h, ox, oy, core_r, core_r * 0.36, 28, boil, or, og, ob);
        draw_chaotic_starburst(buf, w, h, ox, oy, core_r * 0.9, core_r * 0.31, 28, boil, fr, fg, fb);
    }
}
