pub mod gauges;
pub mod i18n;
pub mod media_theme;

use crate::hotkeys::{
    HotkeyAction, HotkeyManager, HotkeySpec, DEFAULT_GHOST_HOTKEY, DEFAULT_SUMMARY_HOTKEY,
};
use crate::installer::{
    install_current_to_system, install_pawnio_driver, is_autostart_enabled, is_system_installed,
    open_file_location, open_url_non_elevated, set_autostart, uninstall_from_system, APP_VERSION,
};
use crate::models::{HardwareSnapshot, UpdateCheckResult};
use crate::settings::{
    color_to_hex, format_mem_pair, format_mem_single, format_ram_mb, format_speed, format_temp,
    is_portable_mode, load_settings, parse_hex_color, save_settings, temp_unit_suffix, AppSettings,
};
use crate::telemetry::{kill_processes_by_pids, TelemetryHandle};
use crate::updater::{
    check_app_update_only, download_and_apply_app_update, install_windows_updates,
    populate_os_updates,
};
use gauges::{
    draw_circular_gauge, draw_shadowed_osd_text, glass_card, header_fullscreen_btn,
    measure_osd_text_size,
};
use i18n::I18n;
use media_theme::{
    extract_theme_from_rgba, pick_media_file, BackgroundMediaPlayer, ExtractedPalette,
    THEME_PRESETS,
};

use egui::{Color32, RichText, Rounding, Stroke, Vec2, ViewportCommand};
use std::sync::atomic::Ordering;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ViewMode {
    CompactWidget,
    SummaryOsd,
    DetailedWidget,
    FullWindow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DetailTab {
    Overview,
    Hardware,
    Processes,
    Themes,
    Settings,
    Updates,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProcSort {
    Cpu,
    Ram,
    Disk,
    Name,
}

#[derive(Default)]
struct SmoothedMetrics {
    seeded: bool,
    cpu_pct: f32,
    gpu_pct: f32,
    igpu_pct: f32,
    ram_pct: f32,
    cpu_clock: f32,
    gpu_watts: f32,
    device_watts: f32,
    net_down: f32,
    net_up: f32,
    core_loads: Vec<f32>,
}

impl SmoothedMetrics {
    fn step(&mut self, snap: &HardwareSnapshot, dt: f32) -> bool {
        if !self.seeded && snap.ram.total_gb > 0.1 {
            self.seeded = true;
            self.cpu_pct = snap.cpu.usage_percent;
            self.gpu_pct = snap.gpu.usage_percent;
            self.igpu_pct = snap.igpu.usage_percent;
            self.ram_pct = snap.ram.usage_percent;
            self.cpu_clock = snap.cpu.current_clock_ghz;
            self.gpu_watts = snap.gpu.power_watts.unwrap_or(0.0);
            self.device_watts = snap.power.device_total_watts.unwrap_or(0.0);
            self.net_down = snap.network.download_mbps;
            self.net_up = snap.network.upload_mbps;
            self.core_loads = snap.cpu.per_core_usage.clone();
            return false;
        }
        if !self.seeded {
            return false;
        }
        let alpha = (1.0 - (-dt.clamp(0.005, 0.25) * 8.5).exp()).clamp(0.05, 0.55);
        let mut animating = false;
        let mut lerp_to = |cur: &mut f32, target: f32| {
            let diff = (target - *cur).abs();
            if diff > 0.12 {
                *cur += (target - *cur) * alpha;
                animating = true;
            } else {
                *cur = target;
            }
        };
        lerp_to(&mut self.cpu_pct, snap.cpu.usage_percent);
        lerp_to(&mut self.gpu_pct, snap.gpu.usage_percent);
        lerp_to(&mut self.igpu_pct, snap.igpu.usage_percent);
        lerp_to(&mut self.ram_pct, snap.ram.usage_percent);
        lerp_to(&mut self.cpu_clock, snap.cpu.current_clock_ghz);
        lerp_to(&mut self.gpu_watts, snap.gpu.power_watts.unwrap_or(0.0));
        lerp_to(
            &mut self.device_watts,
            snap.power.device_total_watts.unwrap_or(0.0),
        );
        lerp_to(&mut self.net_down, snap.network.download_mbps);
        lerp_to(&mut self.net_up, snap.network.upload_mbps);

        if self.core_loads.len() != snap.cpu.per_core_usage.len() {
            self.core_loads = snap.cpu.per_core_usage.clone();
        } else {
            for (c, &t) in self.core_loads.iter_mut().zip(snap.cpu.per_core_usage.iter()) {
                lerp_to(c, t);
            }
        }
        animating
    }
}

pub struct PulseGlassApp {
    settings: AppSettings,
    settings_saved_snapshot: AppSettings,
    mode: ViewMode,
    prev_non_summary_mode: ViewMode,
    is_fullscreen: bool,
    pre_fullscreen_mode: ViewMode,
    window_topmost: bool,
    window_needs_center: bool,
    tab: DetailTab,
    ghost_mode: bool,
    positioned_initial: bool,
    last_osd_size: Vec2,
    osd_layout_key: u64,
    raise_pending_frames: u8,
    dwm_sync_frames: u8,
    last_topmost_enforce: Instant,

    telemetry: TelemetryHandle,
    hotkeys: HotkeyManager,
    capturing_hotkey: Option<HotkeyAction>,
    hotkey_notice: String,

    // Smooth value animation & safe scaling
    smoothed: SmoothedMetrics,
    last_frame_time: Instant,
    applied_zoom: f32,

    // Theme & Media backgrounds (separate or synced between Widget & Window)
    widget_bg_player: BackgroundMediaPlayer,
    window_bg_player: BackgroundMediaPlayer,

    // Integrated PawnIO installer feedback
    pawnio_installing: Arc<std::sync::atomic::AtomicBool>,
    pawnio_status_msg: Arc<RwLock<String>>,

    // Process view state
    proc_search: String,
    proc_sort: ProcSort,
    proc_sort_asc: bool,
    proc_group: bool,

    // Updates state
    update_result: Arc<RwLock<Option<UpdateCheckResult>>>,
    checking_updates: Arc<std::sync::atomic::AtomicBool>,
    installing_update: Arc<std::sync::atomic::AtomicBool>,
    update_action_msg: Arc<RwLock<String>>,
    last_update_check: Instant,
    startup_update_triggered: bool,

    // Installer UI feedback
    install_desktop_shortcut: bool,
    install_status_msg: String,
    is_installed: bool,
    is_portable: bool,
    autostart_enabled: bool,

    // Optional automated UI screenshot verification (--screenshot-test <path> [--screenshot-mode <name>])
    screenshot_out: Option<String>,
    screenshot_mode: Option<String>,
    screenshot_requested: bool,
    frame_count: u32,

    // Native Win32 manual window drag state: (hwnd, start_cursor_x, start_cursor_y, start_win_x, start_win_y)
    win_drag: Option<(isize, i32, i32, i32, i32)>,
    clamp_pending_frames: u8,

    // Embedded app logo texture (shown in header in Widget & Application modes) + Win32 icon state
    app_icon_tex: Option<egui::TextureHandle>,
    win_icon_applied: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MonitorRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl MonitorRect {
    fn contains_point(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }

    fn intersection_area(&self, x: i32, y: i32, w: i32, h: i32) -> i64 {
        let ix0 = self.left.max(x);
        let iy0 = self.top.max(y);
        let ix1 = self.right.min(x + w);
        let iy1 = self.bottom.min(y + h);
        if ix1 > ix0 && iy1 > iy0 {
            (ix1 - ix0) as i64 * (iy1 - iy0) as i64
        } else {
            0
        }
    }

    fn dist_sq_to_point(&self, x: i32, y: i32) -> i64 {
        let dx = if x < self.left {
            (self.left - x) as i64
        } else if x > self.right {
            (x - self.right) as i64
        } else {
            0
        };
        let dy = if y < self.top {
            (self.top - y) as i64
        } else if y > self.bottom {
            (y - self.bottom) as i64
        } else {
            0
        };
        dx * dx + dy * dy
    }

    fn clamp_inside(&self, x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
        let max_x = (self.right - w).max(self.left);
        let max_y = (self.bottom - h).max(self.top);
        (x.clamp(self.left, max_x), y.clamp(self.top, max_y))
    }
}

fn find_best_monitor(x: i32, y: i32, w: i32, h: i32, monitors: &[MonitorRect]) -> Option<MonitorRect> {
    if monitors.is_empty() {
        return None;
    }
    let cx = x + w / 2;
    let cy = y + h / 2;
    // 1. Prefer monitor with largest overlap area
    let mut best = None;
    let mut best_area = 0i64;
    for &m in monitors {
        let area = m.intersection_area(x, y, w, h);
        if area > best_area {
            best_area = area;
            best = Some(m);
        }
    }
    if best.is_some() {
        return best;
    }
    // 2. Otherwise nearest monitor to window center
    monitors
        .iter()
        .copied()
        .min_by_key(|m| m.dist_sq_to_point(cx, cy))
}

/// Strictly clamps a window rect `(x, y, w, h)` inside the work area of its active/nearest monitor.
/// Guarantees zero off-screen pixels in every mode (Compact, Detailed, Summary OSD, FullWindow).
pub(crate) fn clamp_pos_strict_monitor(
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    monitors: &[MonitorRect],
) -> (i32, i32) {
    let Some(m) = find_best_monitor(x, y, w, h, monitors) else {
        return (x, y);
    };
    m.clamp_inside(x, y, w, h)
}

/// Clamps a window during active mouse drag:
/// - Single monitor: strictly inside `[left..right-w, top..bottom-h]`
/// - Multiple monitors: allows smooth crossing across shared monitor borders while never escaping outer screen edges or L-shaped dead corners.
pub(crate) fn clamp_pos_during_drag(
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    cursor_x: i32,
    cursor_y: i32,
    monitors: &[MonitorRect],
) -> (i32, i32) {
    if monitors.is_empty() {
        return (x, y);
    }
    if monitors.len() == 1 {
        return monitors[0].clamp_inside(x, y, w, h);
    }

    let cur_mon = monitors
        .iter()
        .copied()
        .find(|m| m.contains_point(cursor_x, cursor_y))
        .or_else(|| {
            monitors
                .iter()
                .copied()
                .min_by_key(|m| m.dist_sq_to_point(cursor_x, cursor_y))
        })
        .unwrap_or(monitors[0]);

    // Horizontal span of all monitors whose vertical range overlaps the window
    let mut min_x = cur_mon.left;
    let mut max_x = cur_mon.right;
    for &m in monitors {
        if m.top < y + h && m.bottom > y {
            min_x = min_x.min(m.left);
            max_x = max_x.max(m.right);
        }
    }
    let nx = x.clamp(min_x, (max_x - w).max(min_x));

    // Vertical span of all monitors whose horizontal range overlaps the clamped window
    let mut min_y = cur_mon.top;
    let mut max_y = cur_mon.bottom;
    for &m in monitors {
        if m.left < nx + w && m.right > nx {
            min_y = min_y.min(m.top);
            max_y = max_y.max(m.bottom);
        }
    }
    let ny = y.clamp(min_y, (max_y - h).max(min_y));

    // Verify all 4 corners lie within the union of connected monitors (prevents hanging into L-shaped dead corners)
    let corners = [
        (nx, ny),
        (nx + (w - 1).max(0), ny),
        (nx, ny + (h - 1).max(0)),
        (nx + (w - 1).max(0), ny + (h - 1).max(0)),
    ];
    let all_in_union = corners
        .iter()
        .all(|&(cx, cy)| monitors.iter().any(|m| m.contains_point(cx, cy)));
    if all_in_union {
        (nx, ny)
    } else {
        // Clamp into the monitor under the cursor so crossing into smaller/offset monitors snaps cleanly
        cur_mon.clamp_inside(nx, ny, w, h)
    }
}

#[cfg(windows)]
fn enumerate_monitor_work_areas() -> Vec<MonitorRect> {
    use windows_sys::Win32::Foundation::{BOOL, LPARAM, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
    };

    unsafe extern "system" fn enum_cb(
        hmon: HMONITOR,
        _hdc: HDC,
        _rc: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let out = &mut *(data as *mut Vec<MonitorRect>);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(hmon, &mut info) != 0 {
            out.push(MonitorRect {
                left: info.rcWork.left,
                top: info.rcWork.top,
                right: info.rcWork.right,
                bottom: info.rcWork.bottom,
            });
        }
        1
    }

    let mut mons = Vec::with_capacity(4);
    unsafe {
        let _ = EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(enum_cb),
            (&mut mons as *mut Vec<MonitorRect>) as LPARAM,
        );
    }
    mons
}

fn load_app_icon_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let bytes = include_bytes!("../../Assets/app.png");
    let img = image::load_from_memory(bytes)
        .ok()?
        .resize(64, 64, image::imageops::FilterType::Lanczos3)
        .into_rgba8();
    let (w, h) = img.dimensions();
    let color_image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &img.into_raw());
    Some(ctx.load_texture("babbs_app_icon", color_image, egui::TextureOptions::LINEAR))
}

#[cfg(windows)]
fn apply_win32_window_icon(window_title: &str) -> bool {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, LoadImageW, SendMessageW, SetClassLongPtrW, GCLP_HICON, GCLP_HICONSM,
        ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTSIZE, LR_SHARED, WM_SETICON,
    };
    let title_w: Vec<u16> = window_title.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title_w.as_ptr());
        if hwnd.is_null() {
            return false;
        }
        let hinst = GetModuleHandleW(std::ptr::null());
        let icon_id = 1usize as *const u16; // MAKEINTRESOURCEW(1) -> embedded RT_GROUP_ICON #1
        let h_big = LoadImageW(hinst, icon_id, IMAGE_ICON, 0, 0, LR_DEFAULTSIZE | LR_SHARED);
        let h_small = LoadImageW(hinst, icon_id, IMAGE_ICON, 16, 16, LR_SHARED);
        if !h_big.is_null() {
            SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, h_big as isize);
            SetClassLongPtrW(hwnd, GCLP_HICON, h_big as isize);
        }
        if !h_small.is_null() {
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, h_small as isize);
            SetClassLongPtrW(hwnd, GCLP_HICONSM, h_small as isize);
        }
        !h_big.is_null() || !h_small.is_null()
    }
}

/// Applies sleek Dark Mode + theme-matched titlebar, rounded corners & subtle border to the native
/// Windows window frame (Windows 10 1903+ & Windows 11 22H2+ via `dwmapi.dll` `DwmSetWindowAttribute`).
#[cfg(windows)]
fn apply_win32_dark_titlebar(
    window_title: &str,
    caption_rgb: Color32,
    text_rgb: Color32,
    border_rgb: Color32,
) {
    use std::ffi::c_void;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW;

    type FnDwmSetWindowAttribute =
        unsafe extern "system" fn(*mut c_void, u32, *const c_void, u32) -> i32;
    static DWM_SET_ATTR: std::sync::OnceLock<Option<FnDwmSetWindowAttribute>> =
        std::sync::OnceLock::new();

    let Some(dwm_set) = *DWM_SET_ATTR.get_or_init(|| {
        let w: Vec<u16> = "dwmapi.dll\0".encode_utf16().collect();
        unsafe {
            let m = LoadLibraryW(w.as_ptr());
            if m.is_null() {
                return None;
            }
            let p = GetProcAddress(m, b"DwmSetWindowAttribute\0".as_ptr())?;
            Some(std::mem::transmute::<_, FnDwmSetWindowAttribute>(p))
        }
    }) else {
        return;
    };

    let title_w: Vec<u16> = window_title.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title_w.as_ptr());
        if hwnd.is_null() {
            return;
        }
        let dark: u32 = 1;
        // DWMWA_USE_IMMERSIVE_DARK_MODE = 20 (Win10 20H1+ / Win11), 19 (older Win10)
        let _ = dwm_set(hwnd, 20, &dark as *const u32 as *const c_void, 4);
        let _ = dwm_set(hwnd, 19, &dark as *const u32 as *const c_void, 4);
        // DWMWA_WINDOW_CORNER_PREFERENCE = 33 -> DWMWCP_ROUND (2)
        let round_pref: u32 = 2;
        let _ = dwm_set(hwnd, 33, &round_pref as *const u32 as *const c_void, 4);
        // Win11 22H2+ native border, titlebar background & text colors (COLORREF = 0x00BBGGRR)
        let border_cr: u32 = ((border_rgb.b() as u32) << 16)
            | ((border_rgb.g() as u32) << 8)
            | (border_rgb.r() as u32);
        let caption_cr: u32 = ((caption_rgb.b() as u32) << 16)
            | ((caption_rgb.g() as u32) << 8)
            | (caption_rgb.r() as u32);
        let text_cr: u32 = ((text_rgb.b() as u32) << 16)
            | ((text_rgb.g() as u32) << 8)
            | (text_rgb.r() as u32);
        let _ = dwm_set(hwnd, 34, &border_cr as *const u32 as *const c_void, 4);
        let _ = dwm_set(hwnd, 35, &caption_cr as *const u32 as *const c_void, 4);
        let _ = dwm_set(hwnd, 36, &text_cr as *const u32 as *const c_void, 4);
    }
}

/// Centers the native desktop window cleanly inside the active monitor's work area (never off-screen,
/// never hiding the titlebar or Min/Max/Close buttons, just like Chrome / Discord / Windows Settings).
#[cfg(windows)]
fn center_win32_window_on_monitor(window_title: &str) {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetWindowRect, IsZoomed, SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER,
    };
    let title_w: Vec<u16> = window_title.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title_w.as_ptr());
        if hwnd.is_null() || IsZoomed(hwnd) != 0 {
            return;
        }
        let mut rc = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetWindowRect(hwnd, &mut rc) == 0 {
            return;
        }
        let mons = enumerate_monitor_work_areas();
        if mons.is_empty() {
            return;
        }
        let cur_w = (rc.right - rc.left).max(400);
        let cur_h = (rc.bottom - rc.top).max(300);
        let mon = find_best_monitor(rc.left, rc.top, cur_w, cur_h, &mons).unwrap_or(mons[0]);
        let work_w = (mon.right - mon.left).max(400);
        let work_h = (mon.bottom - mon.top).max(300);
        let target_w = cur_w.min((work_w - 32).max(400));
        let target_h = cur_h.min((work_h - 32).max(300));
        let nx = mon.left + ((work_w - target_w) / 2).max(0);
        let ny = mon.top + ((work_h - target_h) / 2).max(0);
        let _ = SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            nx,
            ny,
            target_w,
            target_h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

#[cfg(windows)]
fn apply_win32_z_order(
    window_title: &str,
    topmost: bool,
    desktop_pinned: bool,
    bring_front: bool,
) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, FindWindowW, SetForegroundWindow, SetWindowPos, HWND_BOTTOM,
        HWND_NOTOPMOST, HWND_TOP, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SWP_SHOWWINDOW,
    };
    let title_w: Vec<u16> = window_title.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title_w.as_ptr());
        if hwnd.is_null() {
            return;
        }
        if desktop_pinned && !bring_front {
            let _ = SetWindowPos(
                hwnd,
                HWND_BOTTOM,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            return;
        }
        if topmost {
            let flags = if bring_front {
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW
            } else {
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE
            };
            let _ = SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags);
            if bring_front {
                let _ = BringWindowToTop(hwnd);
                let _ = SetForegroundWindow(hwnd);
            }
        } else {
            // Leaving AlwaysOnTop with HWND_NOTOPMOST alone can drop the window behind others;
            // immediately follow with HWND_TOP + BringWindowToTop + SetForegroundWindow!
            let _ = SetWindowPos(
                hwnd,
                HWND_NOTOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            if bring_front {
                let _ = SetWindowPos(
                    hwnd,
                    HWND_TOP,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                );
                let _ = BringWindowToTop(hwnd);
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }
}

/// Non-intrusive Win32 Always-on-Top watchdog: verifies WS_EX_TOPMOST is intact AND re-asserts
/// HWND_TOPMOST (with SWP_NOACTIVATE so it NEVER steals focus!) whenever another topmost window,
/// taskbar, or borderless fullscreen app slides above PulseGlass.
#[cfg(windows)]
fn enforce_win32_topmost_if_needed(window_title: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetWindow, GetWindowLongPtrW, IsIconic, IsWindowVisible, SetWindowPos,
        GWL_EXSTYLE, GW_HWNDPREV, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SWP_SHOWWINDOW, WS_EX_TOPMOST,
    };
    let title_w: Vec<u16> = window_title.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title_w.as_ptr());
        if hwnd.is_null() || IsIconic(hwnd) != 0 || IsWindowVisible(hwnd) == 0 {
            return;
        }
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let mut need_reassert = (ex_style & WS_EX_TOPMOST) == 0;
        if !need_reassert {
            // Walk up Z-order; if any visible window sits above us, re-assert HWND_TOPMOST
            let mut prev = GetWindow(hwnd, GW_HWNDPREV);
            let mut hops = 0;
            while !prev.is_null() && hops < 16 {
                if IsWindowVisible(prev) != 0 {
                    need_reassert = true;
                    break;
                }
                prev = GetWindow(prev, GW_HWNDPREV);
                hops += 1;
            }
        }
        if need_reassert {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }
}

impl PulseGlassApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let settings = load_settings();
        load_system_fonts(&cc.egui_ctx);
        configure_visuals(&cc.egui_ctx);
        let app_icon_tex = load_app_icon_texture(&cc.egui_ctx);

        let telemetry = TelemetryHandle::spawn(&settings, cc.egui_ctx.clone());
        let hotkeys = HotkeyManager::start(
            cc.egui_ctx.clone(),
            &settings.hotkey_summary,
            &settings.hotkey_ghost,
        );

        let args: Vec<String> = std::env::args().collect();
        let screenshot_out = args
            .windows(2)
            .find(|w| w[0] == "--screenshot-test")
            .map(|w| w[1].clone());
        let screenshot_mode = args
            .windows(2)
            .find(|w| w[0] == "--screenshot-mode")
            .map(|w| w[1].to_ascii_lowercase());

        let default_mode = if settings.startup_mode.eq_ignore_ascii_case("window") {
            ViewMode::FullWindow
        } else {
            ViewMode::CompactWidget
        };
        let (initial_mode, initial_tab) = match screenshot_mode.as_deref() {
            Some("summary") => (ViewMode::SummaryOsd, DetailTab::Overview),
            Some("detailed") => (ViewMode::DetailedWidget, DetailTab::Overview),
            Some("hardware") => (ViewMode::DetailedWidget, DetailTab::Hardware),
            Some("themes") => (ViewMode::DetailedWidget, DetailTab::Themes),
            Some("settings") => (ViewMode::DetailedWidget, DetailTab::Settings),
            Some("updates") => (ViewMode::DetailedWidget, DetailTab::Updates),
            Some("window") => (ViewMode::FullWindow, DetailTab::Overview),
            _ => (default_mode, DetailTab::Overview),
        };

        let saved_copy = settings.clone();
        Self {
            autostart_enabled: is_autostart_enabled(),
            is_installed: is_system_installed(),
            is_portable: is_portable_mode(),
            settings,
            settings_saved_snapshot: saved_copy,
            mode: initial_mode,
            prev_non_summary_mode: ViewMode::CompactWidget,
            is_fullscreen: false,
            pre_fullscreen_mode: ViewMode::DetailedWidget,
            window_topmost: false,
            window_needs_center: initial_mode == ViewMode::FullWindow,
            tab: initial_tab,
            ghost_mode: false,
            positioned_initial: false,
            last_osd_size: Vec2::ZERO,
            osd_layout_key: 0,
            raise_pending_frames: 0,
            dwm_sync_frames: 0,
            last_topmost_enforce: Instant::now(),
            telemetry,
            hotkeys,
            capturing_hotkey: None,
            hotkey_notice: String::new(),
            smoothed: SmoothedMetrics::default(),
            last_frame_time: Instant::now(),
            applied_zoom: 1.0,
            widget_bg_player: BackgroundMediaPlayer::default(),
            window_bg_player: BackgroundMediaPlayer::default(),
            pawnio_installing: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            pawnio_status_msg: Arc::new(RwLock::new(String::new())),
            proc_search: String::new(),
            proc_sort: ProcSort::Cpu,
            proc_sort_asc: false,
            proc_group: true,
            update_result: Arc::new(RwLock::new(None)),
            checking_updates: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            installing_update: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            update_action_msg: Arc::new(RwLock::new(String::new())),
            last_update_check: Instant::now(),
            startup_update_triggered: false,
            install_desktop_shortcut: true,
            install_status_msg: String::new(),
            screenshot_out,
            screenshot_mode,
            screenshot_requested: false,
            frame_count: 0,
            win_drag: None,
            clamp_pending_frames: 6,
            app_icon_tex,
            win_icon_applied: false,
        }
    }

    fn begin_window_drag(&mut self, ctx: &egui::Context) {
        if self.ghost_mode {
            return;
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::{POINT, RECT};
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                FindWindowW, GetCursorPos, GetWindowRect,
            };
            let title: Vec<u16> = "babbs Hardware Monitor\0".encode_utf16().collect();
            unsafe {
                let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
                if !hwnd.is_null() {
                    let mut pt = POINT { x: 0, y: 0 };
                    let mut rc = RECT {
                        left: 0,
                        top: 0,
                        right: 0,
                        bottom: 0,
                    };
                    if GetCursorPos(&mut pt) != 0 && GetWindowRect(hwnd, &mut rc) != 0 {
                        self.win_drag = Some((hwnd as isize, pt.x, pt.y, rc.left, rc.top));
                        ctx.request_repaint();
                        return;
                    }
                }
            }
        }
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }

    fn tick_window_drag(&mut self, ctx: &egui::Context) {
        #[cfg(windows)]
        if let Some((hwnd_raw, sx, sy, wx, wy)) = self.win_drag {
            use windows_sys::Win32::Foundation::{POINT, RECT};
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
                GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON,
            };
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                GetCursorPos, GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE,
                SWP_NOZORDER,
            };
            unsafe {
                let l_down = (GetAsyncKeyState(VK_LBUTTON as i32) as u16 & 0x8000) != 0;
                let m_down = (GetAsyncKeyState(VK_MBUTTON as i32) as u16 & 0x8000) != 0;
                if l_down || m_down {
                    let mut pt = POINT { x: 0, y: 0 };
                    let mut rc = RECT {
                        left: 0,
                        top: 0,
                        right: 0,
                        bottom: 0,
                    };
                    if GetCursorPos(&mut pt) != 0 && GetWindowRect(hwnd_raw as _, &mut rc) != 0 {
                        let win_w = (rc.right - rc.left).max(1);
                        let win_h = (rc.bottom - rc.top).max(1);
                        let raw_x = wx + (pt.x - sx);
                        let raw_y = wy + (pt.y - sy);
                        let mons = enumerate_monitor_work_areas();
                        let (nx, ny) = clamp_pos_during_drag(
                            raw_x, raw_y, win_w, win_h, pt.x, pt.y, &mons,
                        );
                        let _ = SetWindowPos(
                            hwnd_raw as _,
                            std::ptr::null_mut(),
                            nx,
                            ny,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                        if self.mode == ViewMode::CompactWidget || self.mode == ViewMode::SummaryOsd
                        {
                            let ppp = ctx.pixels_per_point().max(1.0);
                            self.settings.pos_x = Some(nx as f32 / ppp);
                            self.settings.pos_y = Some(ny as f32 / ppp);
                        }
                    }
                    ctx.request_repaint();
                } else {
                    self.win_drag = None;
                    // On drag release, ensure no edge hangs off-screen on asymmetric multi-monitor layouts
                    self.clamp_current_win32_window(ctx);
                }
            }
        }
        #[cfg(not(windows))]
        {
            let _ = ctx;
        }
    }

    fn clamp_current_win32_window(&mut self, ctx: &egui::Context) {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::RECT;
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                FindWindowW, GetWindowRect, IsIconic, SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE,
                SWP_NOZORDER,
            };
            let title: Vec<u16> = "babbs Hardware Monitor\0".encode_utf16().collect();
            unsafe {
                let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
                if hwnd.is_null() || IsIconic(hwnd) != 0 {
                    return;
                }
                let mut rc = RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                if GetWindowRect(hwnd, &mut rc) == 0 {
                    return;
                }
                let w = (rc.right - rc.left).max(1);
                let h = (rc.bottom - rc.top).max(1);
                let mons = enumerate_monitor_work_areas();
                if mons.is_empty() {
                    return;
                }
                let (cx, cy) = clamp_pos_strict_monitor(rc.left, rc.top, w, h, &mons);
                if cx != rc.left || cy != rc.top {
                    let _ = SetWindowPos(
                        hwnd,
                        std::ptr::null_mut(),
                        cx,
                        cy,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    if self.mode == ViewMode::CompactWidget || self.mode == ViewMode::SummaryOsd {
                        let ppp = ctx.pixels_per_point().max(1.0);
                        self.settings.pos_x = Some(cx as f32 / ppp);
                        self.settings.pos_y = Some(cy as f32 / ppp);
                    }
                }
            }
        }
        #[cfg(not(windows))]
        {
            if let (Some(rect), Some(mon)) = (
                ctx.input(|i| i.viewport().outer_rect),
                ctx.input(|i| i.viewport().monitor_size),
            ) {
                let w = rect.width().max(1.0);
                let h = rect.height().max(1.0);
                let cx = rect.min.x.clamp(0.0, (mon.x - w).max(0.0));
                let cy = rect.min.y.clamp(0.0, (mon.y - h).max(0.0));
                if (cx - rect.min.x).abs() > 1.0 || (cy - rect.min.y).abs() > 1.0 {
                    ctx.send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2(cx, cy)));
                }
            }
        }
    }

    fn primary_color(&self) -> Color32 {
        parse_hex_color(&self.settings.primary_hex, Color32::from_rgb(255, 77, 109))
    }

    fn secondary_color(&self) -> Color32 {
        parse_hex_color(
            &self.settings.secondary_hex,
            Color32::from_rgb(255, 176, 133),
        )
    }

    fn bg_base_color(&self) -> Color32 {
        parse_hex_color(&self.settings.bg_hex, Color32::from_rgb(20, 14, 22))
    }

    /// Slightly darker surface for the Desktop App's left navigation sidebar & native Windows titlebar
    /// (gives the exact two-tone depth of Windows 11 Settings / Discord / VS Code).
    fn desktop_chrome_color(&self) -> Color32 {
        let b = self.bg_base_color();
        Color32::from_rgb(
            ((b.r() as f32) * 0.72).round().clamp(6.0, 255.0) as u8,
            ((b.g() as f32) * 0.72).round().clamp(6.0, 255.0) as u8,
            ((b.b() as f32) * 0.72).round().clamp(8.0, 255.0) as u8,
        )
    }

    fn card_base_color(&self) -> Color32 {
        parse_hex_color(&self.settings.card_hex, Color32::from_rgb(34, 27, 38))
    }

    fn text_base_color(&self) -> Color32 {
        parse_hex_color(&self.settings.text_hex, Color32::from_rgb(255, 241, 235))
    }

    fn apply_extracted_palette(&mut self, pal: &ExtractedPalette) {
        self.settings.primary_hex = pal.primary_hex.clone();
        self.settings.secondary_hex = pal.secondary_hex.clone();
        self.settings.bg_hex = pal.bg_hex.clone();
        self.settings.card_hex = pal.card_hex.clone();
        self.settings.text_hex = pal.text_hex.clone();
        self.settings.custom_theme_name = "Otomatik (Görsel)".to_string();
    }

    fn apply_all_live_settings(&mut self, ctx: &egui::Context) {
        self.telemetry
            .refresh_ms
            .store(self.settings.refresh_ms.clamp(500, 10_000), Ordering::Relaxed);
        if let Ok(mut g) = self.telemetry.thresholds.write() {
            *g = (
                self.settings.cpu_temp_thresh,
                self.settings.gpu_temp_thresh,
                self.settings.cpu_use_thresh,
                self.settings.ram_use_thresh,
            );
        }
        self.hotkeys
            .rebind(&self.settings.hotkey_summary, &self.settings.hotkey_ghost);
        self.apply_window_geometry(ctx);
    }

    fn trigger_pawnio_install(&self, ctx: &egui::Context, en: bool) {
        if self.pawnio_installing.swap(true, Ordering::SeqCst) {
            return;
        }
        let flag = Arc::clone(&self.pawnio_installing);
        let msg_arc = Arc::clone(&self.pawnio_status_msg);
        if let Ok(mut g) = msg_arc.write() {
            *g = if en {
                "Downloading & installing signed PawnIO driver...".to_string()
            } else {
                "İmzalı PawnIO sürücüsü indiriliyor ve kuruluyor...".to_string()
            };
        }
        let ctx_bg = ctx.clone();
        std::thread::Builder::new()
            .name("babbs-pawnio-setup".to_string())
            .spawn(move || {
                let res = match install_pawnio_driver(en) {
                    Ok(m) => m,
                    Err(e) => e,
                };
                if let Ok(mut g) = msg_arc.write() {
                    *g = res;
                }
                flag.store(false, Ordering::SeqCst);
                ctx_bg.request_repaint();
            })
            .ok();
    }

    /// Independent opacities:
    /// - Summary OSD: ALWAYS completely transparent (0 alpha)
    /// - Compact/Detailed Widget: uses settings.widget_opacity ONLY
    /// - Full Window: uses settings.window_opacity ONLY
    fn active_bg_color(&self) -> Color32 {
        match self.mode {
            ViewMode::SummaryOsd => Color32::TRANSPARENT,
            ViewMode::FullWindow => {
                let base = self.bg_base_color();
                let a = (self.settings.window_opacity.clamp(0.35, 1.0) * 255.0) as u8;
                Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), a)
            }
            ViewMode::CompactWidget | ViewMode::DetailedWidget => {
                let base = self.bg_base_color();
                let a = (self.settings.widget_opacity.clamp(0.25, 1.0) * 255.0) as u8;
                Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), a)
            }
        }
    }

    fn toggle_fullscreen(&mut self, ctx: &egui::Context) {
        if self.is_fullscreen {
            self.is_fullscreen = false;
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
            self.mode = self.pre_fullscreen_mode;
            self.apply_window_geometry_with_focus(ctx, true);
            self.raise_pending_frames = 4;
        } else {
            if self.mode == ViewMode::SummaryOsd {
                self.pre_fullscreen_mode = self.prev_non_summary_mode;
            } else {
                self.pre_fullscreen_mode = self.mode;
            }
            self.is_fullscreen = true;
            self.settings.desktop_pinned = false;
            self.mode = ViewMode::FullWindow;
            ctx.send_viewport_cmd(ViewportCommand::Decorations(false));
            ctx.send_viewport_cmd(ViewportCommand::Resizable(true));
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
    }

    fn toggle_summary(&mut self, ctx: &egui::Context) {
        if self.is_fullscreen {
            self.is_fullscreen = false;
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
        }
        // Never send the app behind other windows when entering or exiting Summary OSD!
        if self.settings.desktop_pinned {
            self.settings.desktop_pinned = false;
        }
        if self.mode == ViewMode::SummaryOsd {
            self.mode = self.prev_non_summary_mode;
        } else {
            self.prev_non_summary_mode = self.mode;
            self.mode = ViewMode::SummaryOsd;
            self.last_osd_size = Vec2::ZERO;
            self.osd_layout_key = 0;
        }
        self.apply_window_geometry_with_focus(ctx, true);
        self.raise_pending_frames = 5;
        ctx.send_viewport_cmd(ViewportCommand::Focus);
    }

    fn toggle_ghost(&mut self, ctx: &egui::Context) {
        self.ghost_mode = !self.ghost_mode;
        ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(self.ghost_mode));
    }

    fn apply_window_geometry(&mut self, ctx: &egui::Context) {
        self.apply_window_geometry_with_focus(ctx, false);
    }

    fn apply_window_geometry_with_focus(&mut self, ctx: &egui::Context, bring_front: bool) {
        // Scale ALL interfaces proportionally with ui_scale EXCEPT Summary OSD (always 1.0 zoom, uses summary_font_size!)
        let s = if self.mode == ViewMode::SummaryOsd {
            1.0
        } else {
            self.settings.ui_scale.clamp(0.85, 1.35)
        };
        let mon = ctx.input(|i| i.viewport().monitor_size);
        let cap_size = |w: f32, h: f32| -> Vec2 {
            let mut sw = (w * s).round();
            let mut sh = (h * s).round();
            if let Some(m) = mon {
                sw = sw.min((m.x - 24.0).max(320.0));
                sh = sh.min((m.y - 48.0).max(220.0));
            }
            Vec2::new(sw, sh)
        };

        match self.mode {
            ViewMode::SummaryOsd => {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
                ctx.send_viewport_cmd(ViewportCommand::Decorations(false));
                ctx.send_viewport_cmd(ViewportCommand::Resizable(false));
                ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(Vec2::new(120.0, 24.0)));
                ctx.send_viewport_cmd(ViewportCommand::WindowLevel(egui::WindowLevel::AlwaysOnTop));
                if self.last_osd_size.x > 10.0 && self.last_osd_size.y > 10.0 {
                    ctx.send_viewport_cmd(ViewportCommand::InnerSize(self.last_osd_size));
                } else {
                    ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(520.0, 34.0)));
                }
                #[cfg(windows)]
                apply_win32_z_order("babbs Hardware Monitor", true, false, bring_front);
            }
            ViewMode::CompactWidget => {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
                ctx.send_viewport_cmd(ViewportCommand::Decorations(false));
                ctx.send_viewport_cmd(ViewportCommand::Resizable(false));
                ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(Vec2::new(120.0, 24.0)));
                let lvl = if self.settings.desktop_pinned && !bring_front {
                    egui::WindowLevel::AlwaysOnBottom
                } else if self.settings.topmost {
                    egui::WindowLevel::AlwaysOnTop
                } else {
                    egui::WindowLevel::Normal
                };
                ctx.send_viewport_cmd(ViewportCommand::WindowLevel(lvl));
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(cap_size(520.0, 294.0)));
                if let (Some(x), Some(y)) = (self.settings.pos_x, self.settings.pos_y) {
                    if x > -5000.0 && y > -5000.0 {
                        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2(x, y)));
                    }
                }
                #[cfg(windows)]
                apply_win32_z_order(
                    "babbs Hardware Monitor",
                    self.settings.topmost,
                    self.settings.desktop_pinned,
                    bring_front,
                );
            }
            ViewMode::DetailedWidget => {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
                ctx.send_viewport_cmd(ViewportCommand::Decorations(false));
                ctx.send_viewport_cmd(ViewportCommand::Resizable(false));
                ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(Vec2::new(120.0, 24.0)));
                let lvl = if self.settings.desktop_pinned && !bring_front {
                    egui::WindowLevel::AlwaysOnBottom
                } else if self.settings.topmost {
                    egui::WindowLevel::AlwaysOnTop
                } else {
                    egui::WindowLevel::Normal
                };
                ctx.send_viewport_cmd(ViewportCommand::WindowLevel(lvl));
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(cap_size(680.0, 580.0)));
                #[cfg(windows)]
                apply_win32_z_order(
                    "babbs Hardware Monitor",
                    self.settings.topmost,
                    self.settings.desktop_pinned,
                    bring_front,
                );
            }
            ViewMode::FullWindow => {
                self.settings.desktop_pinned = false;
                // True standard desktop application window (like Chrome / Discord / Windows Settings):
                // - Native OS dark titlebar, Minimize, Maximize + Win11 Snap Layouts, Close, 4-edge resize
                // - Normal desktop Z-order by default (window_topmost = false, does NOT float over other apps)
                // - Opens centered on the active monitor at comfortable desktop size (1120x720)
                ctx.send_viewport_cmd(ViewportCommand::Decorations(!self.is_fullscreen));
                ctx.send_viewport_cmd(ViewportCommand::Resizable(true));
                ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(Vec2::new(820.0, 520.0)));
                let lvl = if self.window_topmost {
                    egui::WindowLevel::AlwaysOnTop
                } else {
                    egui::WindowLevel::Normal
                };
                ctx.send_viewport_cmd(ViewportCommand::WindowLevel(lvl));
                if !self.is_fullscreen {
                    let target_sz = cap_size(1120.0, 720.0);
                    ctx.send_viewport_cmd(ViewportCommand::InnerSize(target_sz));
                    if let Some(m) = mon {
                        let cx = ((m.x - target_sz.x) * 0.5).max(24.0);
                        let cy = ((m.y - target_sz.y - 36.0) * 0.5).max(24.0);
                        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2(cx, cy)));
                    }
                    self.window_needs_center = true;
                    self.dwm_sync_frames = 6;
                }
                #[cfg(windows)]
                {
                    apply_win32_z_order(
                        "babbs Hardware Monitor",
                        self.window_topmost,
                        false,
                        bring_front,
                    );
                    if !self.is_fullscreen {
                        let titlebar_bg = self.desktop_chrome_color();
                        let sec = self.secondary_color();
                        let border_col = Color32::from_rgb(
                            (sec.r() as u16 / 3) as u8,
                            (sec.g() as u16 / 3) as u8,
                            (sec.b() as u16 / 3) as u8,
                        );
                        apply_win32_dark_titlebar(
                            "babbs Hardware Monitor",
                            titlebar_bg,
                            self.text_base_color(),
                            border_col,
                        );
                    }
                }
            }
        }
        self.clamp_pending_frames = if self.mode == ViewMode::FullWindow { 0 } else { 6 };
        #[cfg(windows)]
        {
            let _ = apply_win32_window_icon("babbs Hardware Monitor");
        }
    }

    fn trigger_update_check(&mut self, ctx: &egui::Context) {
        if self.checking_updates.swap(true, Ordering::SeqCst) {
            return;
        }
        self.last_update_check = Instant::now();
        let en = self.settings.language.eq_ignore_ascii_case("en");
        let res_arc = Arc::clone(&self.update_result);
        let flag = Arc::clone(&self.checking_updates);
        let ctx_bg = ctx.clone();

        std::thread::Builder::new()
            .name("babbs-updater".to_string())
            .spawn(move || {
                // Phase 1: Fast GitHub Release check (<1s) — show PulseGlass status right away
                let mut r = check_app_update_only(en);
                if let Ok(mut g) = res_arc.write() {
                    *g = Some(r.clone());
                }
                ctx_bg.request_repaint();

                // Phase 2: Windows/OS updates scan (can take 5-15s)
                populate_os_updates(&mut r, en);
                if let Ok(mut g) = res_arc.write() {
                    *g = Some(r);
                }
                flag.store(false, Ordering::SeqCst);
                ctx_bg.request_repaint();
            })
            .ok();
    }

    /// Worst-case fixed-width template for Summary OSD so the window NEVER shrinks/grows as values change!
    fn summary_layout_key(&self, igpu_avail: bool) -> u64 {
        let mut mask: u64 = 0;
        let flags = [
            self.settings.sum_cpu_pct,
            self.settings.sum_cpu_temp,
            self.settings.sum_gpu_pct,
            self.settings.sum_gpu_temp,
            self.settings.sum_igpu_pct && igpu_avail,
            self.settings.sum_ram_pct,
            self.settings.sum_ssd_temp,
            self.settings.sum_gpu_watts,
            self.settings.sum_device_watts,
            self.settings.sum_fps,
            self.settings.language.eq_ignore_ascii_case("en"),
            self.settings.summary_bg_enabled,
        ];
        for (i, &f) in flags.iter().enumerate() {
            if f {
                mask |= 1u64 << i;
            }
        }
        let font_q = (self.settings.summary_font_size.clamp(9.0, 28.0) * 10.0).round() as u64;
        let unit_q: u64 = match self.settings.temp_unit.as_str() {
            "F" | "f" => 1,
            "K" | "k" => 2,
            _ => 0,
        };
        mask | (font_q << 24) | (unit_q << 40)
    }

    fn build_summary_template_line(&self, igpu_avail: bool, tr: &I18n) -> String {
        let mut parts = Vec::new();
        let tu = temp_unit_suffix(&self.settings.temp_unit);
        let max_t = match self.settings.temp_unit.as_str() {
            "K" | "k" => format!("399{}", tu),
            "F" | "f" => format!("212{}", tu),
            _ => format!("99{}", tu),
        };
        if self.settings.sum_cpu_pct || self.settings.sum_cpu_temp {
            let mut s = String::from("CPU");
            if self.settings.sum_cpu_pct {
                s.push_str(" 100%");
            }
            if self.settings.sum_cpu_temp {
                s.push_str(&format!(" {}", max_t));
            }
            parts.push(s);
        }
        if self.settings.sum_gpu_pct || self.settings.sum_gpu_temp {
            let mut s = String::from("GPU");
            if self.settings.sum_gpu_pct {
                s.push_str(" 100%");
            }
            if self.settings.sum_gpu_temp {
                s.push_str(&format!(" {}", max_t));
            }
            parts.push(s);
        }
        if self.settings.sum_igpu_pct && igpu_avail {
            parts.push("iGPU 100%".to_string());
        }
        if self.settings.sum_ram_pct {
            parts.push("RAM 100%".to_string());
        }
        if self.settings.sum_ssd_temp {
            parts.push(format!("SSD {}", max_t));
        }
        if self.settings.sum_gpu_watts {
            parts.push("GPU 350W".to_string());
        }
        if self.settings.sum_device_watts {
            parts.push(format!("{} ~350W", tr.t("Cihaz", "Sys")));
        }
        if self.settings.sum_fps {
            parts.push("FPS 999".to_string());
        }
        if parts.is_empty() {
            tr.t("Özet boş", "Empty").to_string()
        } else {
            parts.join(" · ")
        }
    }

    /// Ultra-compact summary format with customizable units and iGPU-only fallback (minimal footprint, zero jitter).
    fn build_summary_line(&self, snap: &HardwareSnapshot, tr: &I18n) -> String {
        let mut parts = Vec::new();
        let tu = &self.settings.temp_unit;
        if self.settings.sum_cpu_pct || self.settings.sum_cpu_temp {
            let mut s = String::from("CPU");
            if self.settings.sum_cpu_pct {
                s.push_str(&format!(" {:.0}%", snap.cpu.usage_percent));
            }
            if self.settings.sum_cpu_temp {
                s.push_str(&format!(" {}", format_temp(snap.cpu.temperature_c, tu)));
            }
            parts.push(s);
        }
        // On iGPU-only systems (no discrete GPU), automatically use iGPU for the primary GPU metric!
        let primary_gpu = if snap.gpu.is_available || !snap.igpu.is_available {
            &snap.gpu
        } else {
            &snap.igpu
        };
        let gpu_used_igpu = !snap.gpu.is_available && snap.igpu.is_available;
        if self.settings.sum_gpu_pct || self.settings.sum_gpu_temp {
            let mut s = String::from("GPU");
            if self.settings.sum_gpu_pct {
                s.push_str(&format!(" {:.0}%", primary_gpu.usage_percent));
            }
            if self.settings.sum_gpu_temp {
                s.push_str(&format!(" {}", format_temp(primary_gpu.temperature_c, tu)));
            }
            parts.push(s);
        }
        if self.settings.sum_igpu_pct && snap.igpu.is_available && !gpu_used_igpu {
            parts.push(format!("iGPU {:.0}%", snap.igpu.usage_percent));
        }
        if self.settings.sum_ram_pct {
            parts.push(format!("RAM {:.0}%", snap.ram.usage_percent));
        }
        if self.settings.sum_ssd_temp {
            parts.push(format!("SSD {}", format_temp(snap.storage.temperature_c, tu)));
        }
        if self.settings.sum_gpu_watts {
            let w_txt = match snap.power.gpu_watts {
                Some(w) => format!("{:.0}W", w),
                None => "--W".to_string(),
            };
            parts.push(format!("GPU {}", w_txt));
        }
        if self.settings.sum_device_watts {
            let d_txt = match snap.power.device_total_watts {
                Some(w) if snap.power.is_estimated => format!("~{:.0}W", w),
                Some(w) => format!("{:.0}W", w),
                None => "--W".to_string(),
            };
            parts.push(format!("{} {}", tr.t("Cihaz", "Sys"), d_txt));
        }
        if self.settings.sum_fps {
            match snap.fps {
                Some(f) => parts.push(format!("FPS {}", f)),
                None => parts.push("FPS --".to_string()),
            }
        }
        if parts.is_empty() {
            tr.t("Özet boş", "Empty").to_string()
        } else {
            parts.join(" · ")
        }
    }
}

fn header_btn(ui: &mut egui::Ui, text: &str, active: bool, primary: Color32, secondary: Color32) -> egui::Response {
    let fill = if active {
        Color32::from_rgb(68, 30, 44)
    } else {
        Color32::from_rgb(40, 32, 44)
    };
    let txt_col = if active {
        secondary
    } else {
        Color32::from_rgb(241, 224, 222)
    };
    let stroke = if active {
        Stroke::new(1.0_f32, primary)
    } else {
        Stroke::new(0.8_f32, Color32::from_rgb(62, 50, 66))
    };
    ui.add(
        egui::Button::new(RichText::new(text).size(10.0).color(txt_col))
            .fill(fill)
            .stroke(stroke)
            .rounding(Rounding::same(7.0))
            .min_size(Vec2::new(20.0, 22.0)),
    )
}

fn tab_pill_btn(ui: &mut egui::Ui, text: &str, selected: bool, secondary: Color32) -> egui::Response {
    let fill = if selected {
        Color32::from_rgb(66, 28, 42)
    } else {
        Color32::TRANSPARENT
    };
    let txt_col = if selected {
        secondary
    } else {
        Color32::from_rgb(160, 174, 192)
    };
    ui.add(
        egui::Button::new(RichText::new(text).size(11.5).strong().color(txt_col))
            .fill(fill)
            .stroke(Stroke::NONE)
            .rounding(Rounding::same(8.0))
            .min_size(Vec2::new(56.0, 26.0)),
    )
}

fn shortcut_pill_btn(ui: &mut egui::Ui, text: &str, secondary: Color32) -> egui::Response {
    ui.add_sized(
        [ui.available_width(), 30.0],
        egui::Button::new(RichText::new(text).size(11.5).strong().color(Color32::from_rgb(248, 236, 232)))
            .fill(Color32::from_rgb(38, 30, 42))
            .stroke(Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(secondary.r(), secondary.g(), secondary.b(), 55),
            ))
            .rounding(Rounding::same(9.0)),
    )
}

impl eframe::App for PulseGlassApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.telemetry.stop.store(true, Ordering::Relaxed);
        save_settings(&self.settings);
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frame_count = self.frame_count.saturating_add(1);

        // Handle --screenshot-test <path> [--screenshot-mode <name>] for automated visual verification
        if let Some(ref out_path) = self.screenshot_out.clone() {
            if self.frame_count == 1 && self.screenshot_mode.is_some() {
                self.apply_window_geometry(ctx);
                if self.screenshot_mode.as_deref() == Some("updates") {
                    self.trigger_update_check(ctx);
                }
            }
            let snap_ready = self
                .telemetry
                .snapshot
                .read()
                .map(|s| s.ram.total_gb > 0.5)
                .unwrap_or(false);
            let updates_ready = self
                .update_result
                .read()
                .map(|r| r.is_some())
                .unwrap_or(false);
            let data_ready = match self.screenshot_mode.as_deref() {
                Some("updates") => updates_ready || self.last_update_check.elapsed() > Duration::from_secs(7),
                Some("settings") | Some("themes") => self.frame_count >= 6,
                _ => (snap_ready && self.frame_count >= 10) || self.last_update_check.elapsed() > Duration::from_secs(5),
            };
            if !self.screenshot_requested && data_ready {
                self.screenshot_requested = true;
                ctx.send_viewport_cmd(ViewportCommand::Screenshot);
            } else if !self.screenshot_requested {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            let captured = ctx.input(|i| {
                i.events.iter().find_map(|e| {
                    if let egui::Event::Screenshot { image, .. } = e {
                        Some(Arc::clone(image))
                    } else {
                        None
                    }
                })
            });
            if let Some(img) = captured {
                let rgba: Vec<u8> = img
                    .pixels
                    .iter()
                    .flat_map(|c| [c.r(), c.g(), c.b(), c.a()])
                    .collect();
                let _ = image::save_buffer(
                    out_path,
                    &rgba,
                    img.width() as u32,
                    img.height() as u32,
                    image::ColorType::Rgba8,
                );
                ctx.send_viewport_cmd(ViewportCommand::Close);
                return;
            }
        }

        // Apply Win32 executable resource icon to HWND (Taskbar, Alt+Tab, Window frame)
        #[cfg(windows)]
        if !self.win_icon_applied && self.frame_count <= 20 {
            if apply_win32_window_icon("babbs Hardware Monitor") {
                self.win_icon_applied = true;
            }
        }

        // 1. Default top-right positioning on first launch (multi-monitor aware & clamped)
        if !self.positioned_initial {
            self.positioned_initial = true;
            if self.mode == ViewMode::FullWindow {
                self.apply_window_geometry_with_focus(ctx, true);
            } else {
                if let (Some(x), Some(y)) = (self.settings.pos_x, self.settings.pos_y) {
                    if x > -16000.0 && y > -16000.0 {
                        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2(x, y)));
                    }
                } else if let Some(m) = ctx.input(|i| i.viewport().monitor_size) {
                    let x = (m.x - 520.0 - 16.0).max(16.0);
                    ctx.send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2(x, 16.0)));
                    self.settings.pos_x = Some(x);
                    self.settings.pos_y = Some(16.0);
                }
                if (self.settings.ui_scale - 1.0).abs() > 0.01 {
                    ctx.set_zoom_factor(self.settings.ui_scale.clamp(0.85, 1.35));
                }
                if self.settings.desktop_pinned || !self.settings.topmost {
                    self.apply_window_geometry(ctx);
                }
                self.clamp_pending_frames = 6;
            }
        }

        // Enforce strict screen bounds in borderless Widget & Summary OSD modes
        // (skip in native decorated FullWindow & Fullscreen so Windows Maximize & Aero Snap work natively!)
        if !self.is_fullscreen
            && self.mode != ViewMode::FullWindow
            && self.win_drag.is_none()
            && (self.clamp_pending_frames > 0 || self.frame_count % 15 == 0)
        {
            if self.clamp_pending_frames > 0 {
                self.clamp_pending_frames -= 1;
            }
            self.clamp_current_win32_window(ctx);
        }

        // Sync native Dark Mode titlebar, icon & one-shot monitor centering after entering/theming FullWindow
        // (runs after winit applies Decorations(true) + InnerSize so outer frame dimensions are exact!)
        #[cfg(windows)]
        if self.mode == ViewMode::FullWindow
            && !self.is_fullscreen
            && (self.dwm_sync_frames > 0 || self.frame_count % 45 == 0)
        {
            if self.dwm_sync_frames > 0 {
                self.dwm_sync_frames -= 1;
            }
            if self.window_needs_center && self.dwm_sync_frames <= 4 {
                self.window_needs_center = false;
                center_win32_window_on_monitor("babbs Hardware Monitor");
            }
            let titlebar_bg = self.desktop_chrome_color();
            let sec = self.secondary_color();
            let border_col = Color32::from_rgb(
                (sec.r() as u16 / 3) as u8,
                (sec.g() as u16 / 3) as u8,
                (sec.b() as u16 / 3) as u8,
            );
            apply_win32_dark_titlebar(
                "babbs Hardware Monitor",
                titlebar_bg,
                self.text_base_color(),
                border_col,
            );
            let _ = apply_win32_window_icon("babbs Hardware Monitor");
        }

        // F11 toggles Fullscreen; Esc exits Fullscreen when not capturing a hotkey
        if self.capturing_hotkey.is_none() {
            let f11 = ctx.input(|i| i.key_pressed(egui::Key::F11));
            let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
            if f11 || (esc && self.is_fullscreen) {
                self.toggle_fullscreen(ctx);
            }
        }

        // Re-assert foreground Z-order after Summary OSD / Topmost / Window toggle (runs after winit processes WindowLevel!)
        #[cfg(windows)]
        if self.raise_pending_frames > 0 {
            self.raise_pending_frames -= 1;
            let want_top = match self.mode {
                ViewMode::SummaryOsd => true,
                ViewMode::FullWindow => self.window_topmost,
                ViewMode::CompactWidget | ViewMode::DetailedWidget => {
                    self.settings.topmost && !self.settings.desktop_pinned
                }
            };
            apply_win32_z_order("babbs Hardware Monitor", want_top, false, true);
            ctx.request_repaint();
        } else {
            let want_top = match self.mode {
                ViewMode::SummaryOsd => true,
                ViewMode::FullWindow => self.window_topmost,
                ViewMode::CompactWidget | ViewMode::DetailedWidget => {
                    self.settings.topmost && !self.settings.desktop_pinned
                }
            };
            if want_top
                && self.win_drag.is_none()
                && self.last_topmost_enforce.elapsed() >= Duration::from_millis(900)
            {
                self.last_topmost_enforce = Instant::now();
                enforce_win32_topmost_if_needed("babbs Hardware Monitor");
            }
        }

        // Save current position only when on-screen and not minimized (-32000 on Windows)
        if self.mode == ViewMode::CompactWidget || self.mode == ViewMode::SummaryOsd {
            if let Some(rect) = ctx.input(|i| i.viewport().outer_rect) {
                if rect.min.x > -16000.0 && rect.min.y > -16000.0 {
                    self.settings.pos_x = Some(rect.min.x);
                    self.settings.pos_y = Some(rect.min.y);
                }
            }
        }

        // 2. Process customizable global hotkeys OR capture new hotkey in Settings
        if let Some(target_action) = self.capturing_hotkey {
            // Drain global hotkey queue while rebinding so old/new combo doesn't toggle mid-capture
            while self.hotkeys.rx.try_recv().is_ok() {}
            let events = ctx.input(|i| i.events.clone());
            for ev in events {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = ev
                {
                    if key == egui::Key::Escape {
                        self.capturing_hotkey = None;
                        self.hotkey_notice.clear();
                        break;
                    }
                    if let Some(spec) = HotkeySpec::from_egui_key(modifiers, key) {
                        let combo = spec.format();
                        let other = match target_action {
                            HotkeyAction::ToggleSummary => &self.settings.hotkey_ghost,
                            HotkeyAction::ToggleGhost => &self.settings.hotkey_summary,
                        };
                        if combo.eq_ignore_ascii_case(other) {
                            self.hotkey_notice = if self.settings.language.eq_ignore_ascii_case("en") {
                                format!("{} is already assigned to the other action.", combo)
                            } else {
                                format!("{} zaten diğer kısayola atanmış.", combo)
                            };
                        } else {
                            match target_action {
                                HotkeyAction::ToggleSummary => {
                                    self.settings.hotkey_summary = combo;
                                }
                                HotkeyAction::ToggleGhost => {
                                    self.settings.hotkey_ghost = combo;
                                }
                            }
                            self.hotkeys
                                .rebind(&self.settings.hotkey_summary, &self.settings.hotkey_ghost);
                            save_settings(&self.settings);
                            self.capturing_hotkey = None;
                            self.hotkey_notice.clear();
                        }
                        break;
                    }
                }
            }
        } else {
            while let Ok(action) = self.hotkeys.rx.try_recv() {
                match action {
                    HotkeyAction::ToggleSummary => self.toggle_summary(ctx),
                    HotkeyAction::ToggleGhost => self.toggle_ghost(ctx),
                }
            }
        }

        // 3. Startup (after 6s) + 6-hour periodic update check
        if (!self.startup_update_triggered && self.last_update_check.elapsed() > Duration::from_secs(6))
            || self.last_update_check.elapsed() > Duration::from_secs(6 * 3600)
        {
            self.startup_update_triggered = true;
            self.trigger_update_check(ctx);
        }

        // Only poll OS process list when the Processes tab is actually open (saves significant CPU & RAM!)
        let need_procs = matches!(self.mode, ViewMode::DetailedWidget | ViewMode::FullWindow)
            && self.tab == DetailTab::Processes;
        self.telemetry
            .include_processes
            .store(need_procs, Ordering::Relaxed);
        self.telemetry
            .group_processes
            .store(self.proc_group, Ordering::Relaxed);

        let snap = self
            .telemetry
            .snapshot
            .read()
            .map(|g| g.clone())
            .unwrap_or_default();

        let tr = I18n::new(self.settings.language.eq_ignore_ascii_case("en"));
        let primary = self.primary_color();
        let secondary = self.secondary_color();
        let card_col = self.card_base_color();
        let text_col = self.text_base_color();

        // Safe frame-start UI zoom (ONLY applied before layout, NEVER mid-drag! Summary OSD is ALWAYS 1.0)
        let desired_zoom = if self.mode == ViewMode::SummaryOsd {
            1.0
        } else {
            self.settings.ui_scale.clamp(0.85, 1.35)
        };
        if (desired_zoom - self.applied_zoom).abs() > 0.005 {
            self.applied_zoom = desired_zoom;
            ctx.set_zoom_factor(desired_zoom);
        }

        // Apply custom card & text theme colors dynamically
        ctx.style_mut(|st| {
            st.visuals.extreme_bg_color = card_col;
            st.visuals.override_text_color = Some(text_col);
        });

        // Smooth value transitions (ONLY needed when circular gauges / core bars are visible;
        // skipping 60 FPS animation in Summary OSD drops gaming overlay overhead to near-0% CPU/GPU!)
        let now_frame = Instant::now();
        let dt = now_frame
            .duration_since(self.last_frame_time)
            .as_secs_f32()
            .clamp(0.005, 0.25);
        self.last_frame_time = now_frame;
        if self.mode != ViewMode::SummaryOsd && self.smoothed.step(&snap, dt) {
            ctx.request_repaint_after(Duration::from_millis(16));
        }

        // Sync background media loaders (same or separate for Widget vs Window)
        let widget_path = self.settings.widget_bg_media.clone();
        let window_path = if self.settings.bg_sync_modes {
            self.settings.widget_bg_media.clone()
        } else {
            self.settings.window_bg_media.clone()
        };
        let widget_changed = self
            .widget_bg_player
            .load_if_changed(ctx, &widget_path, "widget", tr.en);
        let window_changed = if self.settings.bg_sync_modes {
            false
        } else {
            self.window_bg_player
                .load_if_changed(ctx, &window_path, "window", tr.en)
        };
        if self.settings.auto_theme_from_bg {
            if widget_changed {
                if let Some(ref rgba) = self.widget_bg_player.first_frame_rgba {
                    let pal = extract_theme_from_rgba(rgba);
                    self.apply_extracted_palette(&pal);
                }
            } else if window_changed {
                if let Some(ref rgba) = self.window_bg_player.first_frame_rgba {
                    let pal = extract_theme_from_rgba(rgba);
                    self.apply_extracted_palette(&pal);
                }
            }
        }

        // Continue active Win32 drag smoothly every frame until mouse button released
        self.tick_window_drag(ctx);

        let primary_pressed = ctx.input(|i| i.pointer.primary_pressed());
        let middle_pressed = ctx.input(|i| i.pointer.button_pressed(egui::PointerButton::Middle));

        // Middle-click drag works from ANYWHERE on borderless widget/OSD modes (native Window uses OS titlebar)
        if middle_pressed && !self.ghost_mode && self.mode != ViewMode::FullWindow {
            self.begin_window_drag(ctx);
        }

        // 4. SUMMARY OSD MODE — ONLY selected values, ZERO chrome, transparent by default (optional bg, text & outline colors), FIXED size!
        if self.mode == ViewMode::SummaryOsd {
            let osd_text_col = if self.settings.summary_custom_text_color {
                parse_hex_color(&self.settings.summary_text_hex, text_col)
            } else {
                text_col
            };
            let osd_outline_col = if self.settings.summary_text_outline_enabled {
                let oc = parse_hex_color(&self.settings.summary_text_outline_hex, Color32::BLACK);
                Some(Color32::from_rgba_unmultiplied(oc.r(), oc.g(), oc.b(), 240))
            } else {
                None
            };
            let osd_frame = if self.settings.summary_bg_enabled {
                let bg_rgb =
                    parse_hex_color(&self.settings.summary_bg_hex, Color32::from_rgb(20, 14, 22));
                let a = (self.settings.summary_bg_opacity.clamp(0.15, 1.0) * 255.0) as u8;
                let fill = Color32::from_rgba_unmultiplied(bg_rgb.r(), bg_rgb.g(), bg_rgb.b(), a);
                let pill_border = if self.settings.summary_text_outline_enabled
                    && !self.settings.summary_text_outline_hex.eq_ignore_ascii_case("#000000")
                {
                    let oc = parse_hex_color(&self.settings.summary_text_outline_hex, secondary);
                    Color32::from_rgba_unmultiplied(oc.r(), oc.g(), oc.b(), 150)
                } else {
                    Color32::from_rgba_unmultiplied(secondary.r(), secondary.g(), secondary.b(), 95)
                };
                egui::Frame::none()
                    .fill(fill)
                    .stroke(Stroke::new(1.0_f32, pill_border))
                    .rounding(Rounding::same(7.0))
                    .outer_margin(egui::Margin::same(1.0))
                    .inner_margin(egui::Margin::symmetric(4.0, 1.0))
            } else {
                egui::Frame::none()
                    .fill(Color32::TRANSPARENT)
                    .outer_margin(egui::Margin::ZERO)
                    .inner_margin(egui::Margin::ZERO)
            };
            let pad_extra = if self.settings.summary_bg_enabled {
                Vec2::new(10.0, 4.0)
            } else {
                Vec2::ZERO
            };
            egui::CentralPanel::default()
                .frame(osd_frame)
                .show(ctx, |ui| {
                    let font_sz = self.settings.summary_font_size.clamp(9.0, 28.0);
                    let key = self.summary_layout_key(snap.igpu.is_available);
                    if key != self.osd_layout_key || self.last_osd_size.x < 10.0 {
                        let tmpl = self.build_summary_template_line(snap.igpu.is_available, &tr);
                        let fixed = measure_osd_text_size(ui, &tmpl, font_sz) + pad_extra;
                        self.osd_layout_key = key;
                        self.last_osd_size = fixed;
                        ctx.send_viewport_cmd(ViewportCommand::InnerSize(fixed));
                        self.clamp_pending_frames = 4;
                    }
                    let line = self.build_summary_line(&snap, &tr);
                    let inner_box = (self.last_osd_size - pad_extra).max(Vec2::new(52.0, 18.0));
                    let (_rect, resp) = draw_shadowed_osd_text(
                        ui,
                        &line,
                        osd_text_col,
                        osd_outline_col,
                        font_sz,
                        Some(inner_box),
                    );
                    if !self.ghost_mode && (resp.hovered() && primary_pressed) {
                        self.begin_window_drag(ctx);
                    }
                });
            return;
        }

        // 5. STANDARD DESKTOP APPLICATION WINDOW (FullWindow / Fullscreen) vs FLOATING GLASSMORPHIC WIDGET
        let is_desktop_app = self.mode == ViewMode::FullWindow;
        let use_window_bg = is_desktop_app && !self.settings.bg_sync_modes;
        let has_bg_media = if use_window_bg {
            self.window_bg_player.is_loaded()
        } else {
            self.widget_bg_player.is_loaded()
        };
        let active_opacity = if is_desktop_app {
            self.settings.window_opacity.clamp(0.35, 1.0)
        } else {
            self.settings.widget_opacity.clamp(0.25, 1.0)
        };
        let rounding = if is_desktop_app || self.is_fullscreen {
            Rounding::ZERO
        } else {
            Rounding::same(self.settings.corner_radius.clamp(4.0, 24.0))
        };

        if has_bg_media {
            let screen_rect = if is_desktop_app || self.is_fullscreen {
                ctx.screen_rect()
            } else {
                ctx.screen_rect().shrink(4.0)
            };
            let bg_painter = ctx.layer_painter(egui::LayerId::background());
            let fit = self.settings.bg_media_fit.clone();
            let dim = self.settings.bg_media_dim;
            let media_op = if is_desktop_app { 1.0 } else { active_opacity };
            if use_window_bg {
                self.window_bg_player
                    .paint(ctx, &bg_painter, screen_rect, &fit, dim, media_op, rounding);
            } else {
                self.widget_bg_player
                    .paint(ctx, &bg_painter, screen_rect, &fit, dim, media_op, rounding);
            }
        }

        // Standard Desktop Application Layout (Left Navigation Sidebar + Right Content Area,
        // just like Windows 11 Settings / Discord / Chrome!)
        if is_desktop_app {
            self.render_desktop_app_layout(
                ctx,
                &snap,
                &tr,
                primary,
                secondary,
                text_col,
                has_bg_media,
            );
            return;
        }

        let bg_fill = if has_bg_media {
            Color32::TRANSPARENT
        } else {
            self.active_bg_color()
        };
        let border_color = if !snap.alerts.is_empty() {
            primary
        } else {
            Color32::from_rgba_unmultiplied(secondary.r(), secondary.g(), secondary.b(), 88)
        };
        let border_w = self.settings.border_width.clamp(0.5, 3.0);

        let frame = egui::Frame::none()
            .fill(bg_fill)
            .stroke(Stroke::new(border_w, border_color))
            .rounding(rounding)
            .outer_margin(egui::Margin::same(4.0))
            .inner_margin(egui::Margin::symmetric(14.0, 11.0));

        egui::CentralPanel::default()
            .frame(frame)
            .show(ctx, |ui| {
                let mut wants_drag = false;
                let mut btn_hovered = false;

                // --- BORDERLESS FLOATING WIDGET HEADER BAR ---
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let icon_px = 17.0;
                    if let Some(ref tex) = self.app_icon_tex {
                        let icon_resp = ui.add(
                            egui::Image::new((tex.id(), Vec2::splat(icon_px)))
                                .rounding(Rounding::same(4.0))
                                .sense(egui::Sense::click_and_drag()),
                        );
                        if !snap.alerts.is_empty() {
                            ui.painter().circle_filled(
                                icon_resp.rect.right_top() + Vec2::new(-2.0, 2.0),
                                3.2,
                                Color32::from_rgb(239, 68, 68),
                            );
                        }
                        if icon_resp.hovered() && primary_pressed {
                            wants_drag = true;
                        }
                    } else {
                        let dot_color = if !snap.alerts.is_empty() {
                            Color32::from_rgb(239, 68, 68)
                        } else {
                            primary
                        };
                        let (dot_rect, dot_resp) = ui.allocate_exact_size(
                            Vec2::splat(10.0),
                            egui::Sense::click_and_drag(),
                        );
                        ui.painter().circle_filled(dot_rect.center(), 4.2, dot_color);
                        if dot_resp.hovered() && primary_pressed {
                            wants_drag = true;
                        }
                    }

                    let title_resp = ui.add(
                        egui::Label::new(
                            RichText::new("babbs")
                                .strong()
                                .size(13.5)
                                .color(Color32::from_rgb(255, 241, 235)),
                        )
                        .sense(egui::Sense::click_and_drag()),
                    );
                    if title_resp.hovered() && primary_pressed {
                        wants_drag = true;
                    }

                    if let Some(alert) = snap.alerts.first() {
                        ui.label(
                            RichText::new(format!("! {}", alert))
                                .size(10.0)
                                .strong()
                                .color(primary),
                        );
                    } else if self.ghost_mode {
                        ui.label(
                            RichText::new(tr.t("Geçirgen", "Ghost"))
                                .size(10.0)
                                .color(secondary),
                        );
                    }

                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let r = header_btn(ui, "×", false, primary, secondary)
                                .on_hover_text(tr.t("Kapat", "Close"));
                            btn_hovered |= r.hovered();
                            if r.clicked() {
                                ctx.send_viewport_cmd(ViewportCommand::Close);
                            }

                            // Fullscreen toggle button positioned cleanly between Minimize (—) and Close (×)
                            let fs_tip = if self.is_fullscreen {
                                tr.t("Tam Ekrandan Çık (F11 / Esc)", "Exit Fullscreen (F11 / Esc)")
                            } else {
                                tr.t("Tam Ekran (F11)", "Fullscreen (F11)")
                            };
                            let r = header_fullscreen_btn(ui, self.is_fullscreen, primary, secondary)
                                .on_hover_text(fs_tip);
                            btn_hovered |= r.hovered();
                            if r.clicked() {
                                self.toggle_fullscreen(ctx);
                            }

                            let r = header_btn(ui, "—", false, primary, secondary)
                                .on_hover_text(tr.t("Küçült", "Minimize"));
                            btn_hovered |= r.hovered();
                            if r.clicked() {
                                ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                            }

                            let det_lbl = if self.mode == ViewMode::DetailedWidget {
                                tr.t("Kompakt", "Compact")
                            } else {
                                tr.t("Detay", "Detail")
                            };
                            let r = header_btn(ui, det_lbl, self.mode == ViewMode::DetailedWidget, primary, secondary);
                            btn_hovered |= r.hovered();
                            if r.clicked() {
                                if self.is_fullscreen {
                                    self.is_fullscreen = false;
                                    ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
                                }
                                self.mode = if self.mode == ViewMode::DetailedWidget {
                                    ViewMode::CompactWidget
                                } else {
                                    ViewMode::DetailedWidget
                                };
                                self.apply_window_geometry(ctx);
                            }

                            let r = header_btn(ui, tr.t("Pencere", "Window"), false, primary, secondary)
                                .on_hover_text(tr.t("Masaüstü uygulama penceresini aç", "Open standard desktop window"));
                            btn_hovered |= r.hovered();
                            if r.clicked() {
                                if self.is_fullscreen {
                                    self.is_fullscreen = false;
                                    ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
                                }
                                self.mode = ViewMode::FullWindow;
                                self.apply_window_geometry_with_focus(ctx, true);
                                self.raise_pending_frames = 4;
                                ctx.send_viewport_cmd(ViewportCommand::Focus);
                            }

                            let sum_tip = if tr.en {
                                format!("Summary OSD ({})", self.settings.hotkey_summary)
                            } else {
                                format!("Özet Modu ({})", self.settings.hotkey_summary)
                            };
                            let r = header_btn(ui, tr.t("Özet", "Summary"), false, primary, secondary)
                                .on_hover_text(sum_tip);
                            btn_hovered |= r.hovered();
                            if r.clicked() {
                                self.toggle_summary(ctx);
                            }

                            let r = header_btn(
                                ui,
                                tr.t("Masaüstü", "Desk"),
                                self.settings.desktop_pinned,
                                primary,
                                secondary,
                            )
                            .on_hover_text(tr.t("Masaüstüne sabitle", "Pin to desktop"));
                            btn_hovered |= r.hovered();
                            if r.clicked() {
                                self.settings.desktop_pinned = !self.settings.desktop_pinned;
                                if self.settings.desktop_pinned {
                                    self.settings.topmost = false;
                                }
                                save_settings(&self.settings);
                                self.apply_window_geometry(ctx);
                            }

                            let r = header_btn(
                                ui,
                                tr.t("Üstte", "Pin"),
                                self.settings.topmost && !self.settings.desktop_pinned,
                                primary,
                                secondary,
                            )
                            .on_hover_text(tr.t("Her zaman üstte", "Always on top"));
                            btn_hovered |= r.hovered();
                            if r.clicked() {
                                self.settings.desktop_pinned = false;
                                self.settings.topmost = !self.settings.topmost;
                                save_settings(&self.settings);
                                self.apply_window_geometry_with_focus(ctx, self.settings.topmost);
                                if self.settings.topmost {
                                    self.raise_pending_frames = 5;
                                    self.last_topmost_enforce = Instant::now();
                                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                                }
                            }

                            let ghost_tip = if tr.en {
                                format!("Ghost Click-Through ({})", self.settings.hotkey_ghost)
                            } else {
                                format!("Geçirgen Mod ({})", self.settings.hotkey_ghost)
                            };
                            let r = header_btn(ui, tr.t("Hayalet", "Ghost"), self.ghost_mode, primary, secondary)
                                .on_hover_text(ghost_tip);
                            btn_hovered |= r.hovered();
                            if r.clicked() {
                                self.toggle_ghost(ctx);
                            }

                            // Empty spacer between title and buttons is also immediately draggable
                            let rem = ui.available_size();
                            if rem.x > 4.0 {
                                let (_, sp) = ui.allocate_exact_size(Vec2::new(rem.x, 22.0), egui::Sense::click_and_drag());
                                if sp.hovered() && primary_pressed {
                                    wants_drag = true;
                                }
                            }
                        },
                    );
                });

                ui.add_space(7.0);

                match self.mode {
                    ViewMode::CompactWidget => {
                        let shortcut_hovered =
                            self.render_compact_widget(ui, ctx, &snap, &tr, primary, secondary);
                        if !self.ghost_mode && primary_pressed && !btn_hovered && !shortcut_hovered {
                            wants_drag = true;
                        }
                    }
                    ViewMode::DetailedWidget => {
                        self.render_detailed_dashboard(ui, ctx, &snap, &tr, primary, secondary);
                    }
                    ViewMode::FullWindow | ViewMode::SummaryOsd => {}
                }

                if wants_drag && !self.ghost_mode && !self.is_fullscreen {
                    self.begin_window_drag(ctx);
                }
            });
    }
}

impl PulseGlassApp {
    /// True standard desktop application layout (Windows 11 Settings / Discord / Spotify format):
    /// Left Navigation Sidebar (brand, vertical page list with active left accent bar, live vitals & mode dock)
    /// + Right Main Content Pane (page title header + spacious scrollable dashboard).
    #[allow(clippy::too_many_arguments)]
    fn render_desktop_app_layout(
        &mut self,
        ctx: &egui::Context,
        snap: &HardwareSnapshot,
        tr: &I18n,
        primary: Color32,
        secondary: Color32,
        text_col: Color32,
        has_bg_media: bool,
    ) {
        let chrome_rgb = self.desktop_chrome_color();
        let base_rgb = self.bg_base_color();
        let sidebar_fill = if has_bg_media {
            Color32::from_rgba_unmultiplied(chrome_rgb.r(), chrome_rgb.g(), chrome_rgb.b(), 220)
        } else {
            chrome_rgb
        };
        let content_fill = if has_bg_media {
            Color32::TRANSPARENT
        } else {
            Color32::from_rgb(base_rgb.r(), base_rgb.g(), base_rgb.b())
        };
        let divider_col = Color32::from_rgba_unmultiplied(secondary.r(), secondary.g(), secondary.b(), 38);
        let muted_text = Color32::from_rgba_unmultiplied(text_col.r(), text_col.g(), text_col.b(), 155);

        let has_update_badge = self
            .update_result
            .read()
            .ok()
            .and_then(|g| g.as_ref().map(|r| r.app_update_available || !r.important_updates.is_empty()))
            .unwrap_or(false);

        // --- LEFT NAVIGATION SIDEBAR ---
        egui::SidePanel::left("pg_desktop_sidebar")
            .exact_width(224.0)
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(sidebar_fill)
                    .stroke(Stroke::NONE)
                    .inner_margin(egui::Margin {
                        left: 12.0,
                        right: 12.0,
                        top: 14.0,
                        bottom: 12.0,
                    }),
            )
            .show(ctx, |ui| {
                // Subtle 1px right hairline divider spanning full sidebar height
                let panel_rect = ui.max_rect().expand2(Vec2::new(12.0, 14.0));
                ui.painter().line_segment(
                    [panel_rect.right_top(), panel_rect.right_bottom()],
                    Stroke::new(1.0_f32, divider_col),
                );

                // Top App Identity Block
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if let Some(ref tex) = self.app_icon_tex {
                        ui.add(
                            egui::Image::new((tex.id(), Vec2::splat(28.0)))
                                .rounding(Rounding::same(6.0)),
                        );
                    } else {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(28.0), egui::Sense::hover());
                        ui.painter().circle_filled(r.center(), 10.0, primary);
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.label(
                            RichText::new("babbs")
                                .strong()
                                .size(15.0)
                                .color(text_col),
                        );
                        ui.label(
                            RichText::new(format!("v{}", APP_VERSION))
                                .size(10.5)
                                .color(muted_text),
                        );
                    });
                });

                if let Some(alert) = snap.alerts.first() {
                    ui.add_space(8.0);
                    egui::Frame::none()
                        .fill(Color32::from_rgba_unmultiplied(primary.r(), primary.g(), primary.b(), 34))
                        .stroke(Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(primary.r(), primary.g(), primary.b(), 140)))
                        .rounding(Rounding::same(6.0))
                        .inner_margin(egui::Margin::symmetric(8.0, 4.0))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("! {}", alert))
                                    .size(10.5)
                                    .strong()
                                    .color(primary),
                            );
                        });
                }

                ui.add_space(14.0);
                ui.label(
                    RichText::new(tr.t("MENÜ", "MENU"))
                        .size(10.0)
                        .strong()
                        .color(muted_text),
                );
                ui.add_space(4.0);

                // Navigation Items (Windows 11 Settings / Discord vertical rail with left accent pill)
                let nav_items = [
                    (DetailTab::Overview, 0u8, tr.t("Genel Bakış", "Overview"), false),
                    (DetailTab::Hardware, 1u8, tr.t("Donanım", "Hardware"), false),
                    (DetailTab::Processes, 2u8, tr.t("Uygulamalar", "Processes"), false),
                    (DetailTab::Themes, 3u8, tr.t("Tema & Medya", "Themes & Media"), false),
                    (DetailTab::Settings, 4u8, tr.t("Ayarlar", "Settings"), false),
                    (DetailTab::Updates, 5u8, tr.t("Güncellemeler", "Updates"), has_update_badge),
                ];
                ui.spacing_mut().item_spacing.y = 3.0;
                for (tab_id, icon_kind, label, badge) in nav_items {
                    if desktop_sidebar_nav_item(
                        ui,
                        icon_kind,
                        label,
                        self.tab == tab_id,
                        badge,
                        primary,
                        secondary,
                        text_col,
                    )
                    .clicked()
                    {
                        self.tab = tab_id;
                    }
                }

                // Push footer dock cleanly to the bottom of the sidebar in standard top-down layout
                // (avoids egui bottom_up + columns clipping quirks and keeps every button 100% visible!)
                let footer_h = 186.0;
                let spare = (ui.available_height() - footer_h).max(12.0);
                ui.add_space(spare);

                // Subtle hairline divider above footer dock
                let (line_rect, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), egui::Sense::hover());
                ui.painter().line_segment(
                    [line_rect.left_center(), line_rect.right_center()],
                    Stroke::new(1.0_f32, divider_col),
                );
                ui.add_space(8.0);

                // Live Vitals Mini-Card (like Discord's bottom status dock)
                let tu = &self.settings.temp_unit;
                let card_bg = Color32::from_rgba_unmultiplied(
                    self.card_base_color().r(),
                    self.card_base_color().g(),
                    self.card_base_color().b(),
                    210,
                );
                egui::Frame::none()
                    .fill(card_bg)
                    .stroke(Stroke::new(1.0_f32, divider_col))
                    .rounding(Rounding::same(8.0))
                    .inner_margin(egui::Margin::symmetric(10.0, 7.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let gpu_pct = if snap.gpu.is_available {
                            self.smoothed.gpu_pct
                        } else {
                            self.smoothed.igpu_pct
                        };
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("CPU {:.0}%", self.smoothed.cpu_pct))
                                    .size(11.0)
                                    .strong()
                                    .color(text_col),
                            );
                            ui.label(RichText::new("•").size(10.0).color(muted_text));
                            ui.label(
                                RichText::new(format!("GPU {:.0}%", gpu_pct))
                                    .size(11.0)
                                    .strong()
                                    .color(secondary),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("RAM {:.0}%", self.smoothed.ram_pct))
                                    .size(10.5)
                                    .color(muted_text),
                            );
                            ui.label(RichText::new("•").size(10.0).color(muted_text));
                            ui.label(
                                RichText::new(format_temp(snap.cpu.temperature_c, tu))
                                    .size(10.5)
                                    .color(secondary),
                            );
                        });
                    });

                ui.add_space(7.0);

                // Primary Switch Back to Widget Button
                if desktop_sidebar_mini_btn(
                    ui,
                    tr.t("Widget Moduna Geç", "Switch to Widget"),
                    false,
                    primary,
                    secondary,
                    text_col,
                )
                .on_hover_text(tr.t(
                    "Kompakt yüzen masaüstü widget moduna dön",
                    "Return to floating compact desktop widget",
                ))
                .clicked()
                {
                    if self.is_fullscreen {
                        self.is_fullscreen = false;
                        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
                    }
                    self.mode = ViewMode::CompactWidget;
                    self.apply_window_geometry_with_focus(ctx, true);
                }

                ui.add_space(5.0);

                // Row 1: Özet Modu + Tam Ekran (F11)
                ui.columns(2, |cols| {
                    let sum_tip = if tr.en {
                        format!("Summary OSD ({})", self.settings.hotkey_summary)
                    } else {
                        format!("Özet Modu ({})", self.settings.hotkey_summary)
                    };
                    if desktop_sidebar_mini_btn(
                        &mut cols[0],
                        tr.t("Özet", "Summary"),
                        false,
                        primary,
                        secondary,
                        text_col,
                    )
                    .on_hover_text(sum_tip)
                    .clicked()
                    {
                        self.toggle_summary(ctx);
                    }

                    let fs_lbl = if self.is_fullscreen {
                        tr.t("Normal", "Normal")
                    } else {
                        tr.t("Tam Ekran", "Fullscreen")
                    };
                    if desktop_sidebar_mini_btn(
                        &mut cols[1],
                        fs_lbl,
                        self.is_fullscreen,
                        primary,
                        secondary,
                        text_col,
                    )
                    .on_hover_text(tr.t("Tam Ekran (F11 / Esc)", "Fullscreen (F11 / Esc)"))
                    .clicked()
                    {
                        self.toggle_fullscreen(ctx);
                    }
                });

                ui.add_space(5.0);

                // Row 2: Üstte (window_topmost, OFF by default!) + Hayalet
                ui.columns(2, |cols| {
                    let pin_r = desktop_sidebar_mini_btn(
                        &mut cols[0],
                        tr.t("Üstte", "Pin"),
                        self.window_topmost,
                        primary,
                        secondary,
                        text_col,
                    )
                    .on_hover_text(tr.t(
                        "Masaüstü penceresini her zaman üstte tut (varsayılan kapalı)",
                        "Keep desktop window always on top (off by default)",
                    ));
                    if pin_r.clicked() {
                        self.window_topmost = !self.window_topmost;
                        self.apply_window_geometry_with_focus(ctx, self.window_topmost);
                        if self.window_topmost {
                            self.raise_pending_frames = 4;
                            self.last_topmost_enforce = Instant::now();
                        }
                    }

                    let ghost_tip = if tr.en {
                        format!("Ghost Click-Through ({})", self.settings.hotkey_ghost)
                    } else {
                        format!("Geçirgen Mod ({})", self.settings.hotkey_ghost)
                    };
                    if desktop_sidebar_mini_btn(
                        &mut cols[1],
                        tr.t("Hayalet", "Ghost"),
                        self.ghost_mode,
                        primary,
                        secondary,
                        text_col,
                    )
                    .on_hover_text(ghost_tip)
                    .clicked()
                    {
                        self.toggle_ghost(ctx);
                    }
                });
            });

        // --- RIGHT MAIN CONTENT PANE (Windows 11 Settings / Discord style) ---
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(content_fill)
                    .stroke(Stroke::NONE)
                    .rounding(Rounding::ZERO)
                    .outer_margin(egui::Margin::ZERO)
                    .inner_margin(egui::Margin {
                        left: 24.0,
                        right: 24.0,
                        top: 18.0,
                        bottom: 16.0,
                    }),
            )
            .show(ctx, |ui| {
                // Clean Desktop Page Header (Title + Subtitle + optional Fullscreen exit controls)
                let (page_title, page_sub) = match self.tab {
                    DetailTab::Overview => (
                        tr.t("Genel Bakış", "Overview"),
                        tr.t(
                            "Anlık işlemci, ekran kartı, bellek, güç tüketimi ve ağ durumu",
                            "Live processor, GPU, memory, power draw, and network telemetry",
                        ),
                    ),
                    DetailTab::Hardware => (
                        tr.t("Donanım", "Hardware"),
                        tr.t(
                            "Ayrıntılı işlemci, ekran kartı, NVMe/SSD sensörleri ve PawnIO sürücü durumu",
                            "Detailed CPU, GPU, NVMe/SSD sensors, and PawnIO driver status",
                        ),
                    ),
                    DetailTab::Processes => (
                        tr.t("Uygulamalar", "Processes"),
                        tr.t(
                            "Çalışan uygulamaların anlık işlemci ve bellek kullanımı",
                            "Real-time CPU and memory usage of running applications",
                        ),
                    ),
                    DetailTab::Themes => (
                        tr.t("Tema & Medya", "Themes & Media"),
                        tr.t(
                            "Renk temaları, arkaplan görselleri, GIF/video ve otomatik renk uyumu",
                            "Color themes, custom image/GIF/video backgrounds, and auto-palette",
                        ),
                    ),
                    DetailTab::Settings => (
                        tr.t("Ayarlar", "Settings"),
                        tr.t(
                            "Ölçüm birimleri, kısayollar, ölçekleme, özet modu ve sistem ayarları",
                            "Measurement units, hotkeys, scaling, Summary OSD, and system preferences",
                        ),
                    ),
                    DetailTab::Updates => (
                        tr.t("Güncellemeler", "Updates"),
                        tr.t(
                            "babbs sürüm denetimi ve işletim sistemi güncellemeleri",
                            "babbs version check and operating system updates",
                        ),
                    ),
                };

                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(RichText::new(page_title).strong().size(20.0).color(text_col));
                        ui.label(RichText::new(page_sub).size(11.5).color(muted_text));
                    });
                    if self.is_fullscreen {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if header_btn(ui, "×", false, primary, secondary)
                                .on_hover_text(tr.t("Kapat", "Close"))
                                .clicked()
                            {
                                ctx.send_viewport_cmd(ViewportCommand::Close);
                            }
                            if header_btn(
                                ui,
                                tr.t("Tam Ekrandan Çık (Esc)", "Exit Fullscreen (Esc)"),
                                true,
                                primary,
                                secondary,
                            )
                            .clicked()
                            {
                                self.toggle_fullscreen(ctx);
                            }
                        });
                    }
                });

                ui.add_space(10.0);
                let (sep_rect, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), egui::Sense::hover());
                ui.painter().line_segment(
                    [sep_rect.left_center(), sep_rect.right_center()],
                    Stroke::new(1.0_f32, divider_col),
                );
                ui.add_space(12.0);

                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.tab {
                        DetailTab::Overview => {
                            self.render_tab_overview(ui, snap, tr, primary, secondary)
                        }
                        DetailTab::Hardware => {
                            self.render_tab_hardware(ui, ctx, snap, tr, primary, secondary)
                        }
                        DetailTab::Processes => {
                            self.render_tab_processes(ui, snap, tr, primary, secondary)
                        }
                        DetailTab::Themes => {
                            self.render_tab_themes(ui, ctx, tr, primary, secondary)
                        }
                        DetailTab::Settings => {
                            self.render_tab_settings(ui, ctx, tr, primary, secondary)
                        }
                        DetailTab::Updates => {
                            self.render_tab_updates(ui, ctx, tr, primary, secondary)
                        }
                    });
            });
    }
    fn render_compact_widget(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        snap: &HardwareSnapshot,
        tr: &I18n,
        primary: Color32,
        secondary: Color32,
    ) -> bool {
        // 4 Circular Gauges (matching original compact-widget.png, respecting user unit preferences!)
        let tu = &self.settings.temp_unit;
        let su = &self.settings.speed_unit;
        let mu = &self.settings.mem_unit;
        ui.columns(4, |cols| {
            cols[0].vertical_centered(|ui| {
                draw_circular_gauge(
                    ui,
                    76.0,
                    self.smoothed.cpu_pct,
                    "CPU",
                    &format_temp(snap.cpu.temperature_c, tu),
                    secondary,
                    primary,
                    self.settings.cpu_use_thresh,
                );
                ui.add_space(2.0);
                ui.label(RichText::new("CPU").strong().size(11.5).color(Color32::from_rgb(255, 232, 224)));
                ui.label(
                    RichText::new(format!("{:.2} GHz", self.smoothed.cpu_clock))
                        .size(10.5)
                        .color(secondary),
                );
            });

            cols[1].vertical_centered(|ui| {
                draw_circular_gauge(
                    ui,
                    76.0,
                    if snap.gpu.is_available { self.smoothed.gpu_pct } else { 0.0 },
                    "GPU",
                    &if snap.gpu.is_available {
                        format_temp(snap.gpu.temperature_c, tu)
                    } else {
                        "N/A".to_string()
                    },
                    secondary,
                    primary,
                    85.0,
                );
                ui.add_space(2.0);
                ui.label(RichText::new(tr.t("Harici GPU", "Discrete GPU")).strong().size(11.0).color(Color32::from_rgb(255, 232, 224)));
                let gpu_sub = if snap.gpu.is_available {
                    format_mem_pair(snap.gpu.used_vram_gb, snap.gpu.total_vram_gb, mu)
                } else {
                    tr.t("Yok", "None").to_string()
                };
                ui.label(RichText::new(gpu_sub).size(10.5).color(secondary));
            });

            cols[2].vertical_centered(|ui| {
                let igpu_temp = if snap.igpu.is_available {
                    format_temp(snap.igpu.temperature_c, tu)
                } else {
                    "N/A".to_string()
                };
                draw_circular_gauge(
                    ui,
                    76.0,
                    if snap.igpu.is_available { self.smoothed.igpu_pct } else { 0.0 },
                    "iGPU",
                    &igpu_temp,
                    secondary,
                    primary,
                    85.0,
                );
                ui.add_space(2.0);
                ui.label(RichText::new(tr.t("Dahili GPU", "Integrated GPU")).strong().size(11.0).color(Color32::from_rgb(255, 232, 224)));
                let sub = if snap.igpu.is_available {
                    if snap.igpu.dedicated_vram_gb < 0.5 && snap.igpu.shared_total_gb >= 0.1 {
                        format!(
                            "{}: {}",
                            tr.t("Payl", "Shr"),
                            format_mem_pair(snap.igpu.shared_used_gb, snap.igpu.shared_total_gb, mu)
                        )
                    } else if snap.igpu.used_vram_gb >= 0.05 && snap.igpu.total_vram_gb >= 0.1 {
                        format_mem_pair(snap.igpu.used_vram_gb, snap.igpu.total_vram_gb, mu)
                    } else {
                        format_mem_single(snap.igpu.dedicated_vram_gb, mu)
                    }
                } else {
                    tr.t("Yok", "None").to_string()
                };
                ui.label(RichText::new(sub).size(10.5).color(secondary));
            });

            cols[3].vertical_centered(|ui| {
                let ram_sub = if mu == "MB" {
                    format!("{:.0} MB", snap.ram.used_gb * 1024.0)
                } else if snap.ram.used_gb >= 1.0 {
                    format!("{:.0} GB", snap.ram.used_gb.round())
                } else {
                    format!("{:.0} MB", snap.ram.used_gb * 1024.0)
                };
                draw_circular_gauge(
                    ui,
                    76.0,
                    self.smoothed.ram_pct,
                    "RAM",
                    &ram_sub,
                    secondary,
                    primary,
                    75.0_f32.min(self.settings.ram_use_thresh),
                );
                ui.add_space(2.0);
                ui.label(RichText::new("RAM").strong().size(11.5).color(Color32::from_rgb(255, 232, 224)));
                let ram_pair = if mu == "MB" {
                    format!("{:.0} / {:.0} MB", snap.ram.used_gb * 1024.0, snap.ram.installed_gb * 1024.0)
                } else {
                    format!("{:.1} / {:.0} GB", snap.ram.used_gb, snap.ram.installed_gb)
                };
                ui.label(RichText::new(ram_pair).size(10.5).color(secondary));
            });
        });

        ui.add_space(8.0);

        // Compact Telemetry Footer: SSD (M.2/SATA + Temp) + Power (GPU W / Device W) + Network + FPS
        glass_card(ui, secondary, |ui| {
            ui.horizontal(|ui| {
                let ssd_iface = if snap.storage.primary_interface.is_empty() {
                    "SSD".to_string()
                } else {
                    format!("SSD [{}]", snap.storage.primary_interface)
                };
                ui.label(
                    RichText::new(format!(
                        "{}: %{:.0}  •  {}  •  GPU {} / {}: {}",
                        ssd_iface,
                        snap.storage.usage_percent,
                        format_temp(snap.storage.temperature_c, tu),
                        snap.power.gpu_text(),
                        tr.t("Cihaz", "Sys"),
                        snap.power.device_text()
                    ))
                    .size(10.5)
                    .color(secondary),
                );
            });

            ui.add_space(3.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "↓ {}    ↑ {}",
                        format_speed(snap.network.download_mbps, su),
                        format_speed(snap.network.upload_mbps, su)
                    ))
                    .size(10.5)
                    .color(Color32::from_rgb(203, 213, 225)),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let fps_txt = match snap.fps {
                        Some(f) => format!("FPS: {}", f),
                        None => "FPS: --".to_string(),
                    };
                    ui.label(RichText::new(fps_txt).strong().size(11.5).color(primary));
                });
            });
        });

        ui.add_space(8.0);

        // Restored 2 bottom shortcut buttons matching original compact-widget.png (Apps & Hardware)
        let mut shortcut_hovered = false;
        ui.columns(2, |cols| {
            let r1 = shortcut_pill_btn(&mut cols[0], tr.t("Uygulamalar", "Apps"), secondary);
            shortcut_hovered |= r1.hovered();
            if r1.clicked() {
                self.tab = DetailTab::Processes;
                self.mode = ViewMode::DetailedWidget;
                self.apply_window_geometry(ctx);
            }
            let r2 = shortcut_pill_btn(&mut cols[1], tr.t("Donanım", "Hardware"), secondary);
            shortcut_hovered |= r2.hovered();
            if r2.clicked() {
                self.tab = DetailTab::Hardware;
                self.mode = ViewMode::DetailedWidget;
                self.apply_window_geometry(ctx);
            }
        });
        shortcut_hovered
    }

    fn render_detailed_dashboard(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        snap: &HardwareSnapshot,
        tr: &I18n,
        primary: Color32,
        secondary: Color32,
    ) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let tabs = [
                (DetailTab::Overview, tr.t("Genel Bakış", "Overview")),
                (DetailTab::Hardware, tr.t("Donanım", "Hardware")),
                (DetailTab::Processes, tr.t("Uygulamalar", "Processes")),
                (DetailTab::Themes, tr.t("Tema", "Themes")),
                (DetailTab::Settings, tr.t("Ayarlar", "Settings")),
                (DetailTab::Updates, tr.t("Güncellemeler", "Updates")),
            ];
            for (t, label) in tabs {
                if tab_pill_btn(ui, label, self.tab == t, secondary).clicked() {
                    self.tab = t;
                }
            }
        });
        ui.add_space(6.0);

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| match self.tab {
                DetailTab::Overview => self.render_tab_overview(ui, snap, tr, primary, secondary),
                DetailTab::Hardware => self.render_tab_hardware(ui, ctx, snap, tr, primary, secondary),
                DetailTab::Processes => self.render_tab_processes(ui, snap, tr, primary, secondary),
                DetailTab::Themes => self.render_tab_themes(ui, ctx, tr, primary, secondary),
                DetailTab::Settings => self.render_tab_settings(ui, ctx, tr, primary, secondary),
                DetailTab::Updates => self.render_tab_updates(ui, ctx, tr, primary, secondary),
            });
    }

    fn render_tab_overview(
        &mut self,
        ui: &mut egui::Ui,
        snap: &HardwareSnapshot,
        tr: &I18n,
        primary: Color32,
        secondary: Color32,
    ) {
        // 4 Rounded Gauge Cards matching detailed-overview.png (respecting user unit preferences!)
        let tu = &self.settings.temp_unit;
        let su = &self.settings.speed_unit;
        let mu = &self.settings.mem_unit;
        ui.columns(4, |cols| {
            glass_card(&mut cols[0], secondary, |ui| {
                ui.vertical_centered(|ui| {
                    draw_circular_gauge(
                        ui,
                        82.0,
                        self.smoothed.cpu_pct,
                        "CPU",
                        &format_temp(snap.cpu.temperature_c, tu),
                        secondary,
                        primary,
                        self.settings.cpu_use_thresh,
                    );
                    ui.add_space(4.0);
                    ui.label(RichText::new(tr.t("İşlemci (CPU)", "Processor (CPU)")).strong().size(11.0).color(Color32::from_rgb(255, 241, 235)));
                    ui.label(
                        RichText::new(format!(
                            "{:.2} GHz ({}C/{}T)",
                            self.smoothed.cpu_clock, snap.cpu.physical_cores, snap.cpu.logical_processors
                        ))
                        .size(10.0)
                        .color(secondary),
                    );
                });
            });

            glass_card(&mut cols[1], secondary, |ui| {
                ui.vertical_centered(|ui| {
                    draw_circular_gauge(
                        ui,
                        82.0,
                        if snap.gpu.is_available { self.smoothed.gpu_pct } else { 0.0 },
                        "GPU",
                        &if snap.gpu.is_available {
                            format_temp(snap.gpu.temperature_c, tu)
                        } else {
                            "N/A".to_string()
                        },
                        secondary,
                        primary,
                        85.0,
                    );
                    ui.add_space(4.0);
                    ui.label(RichText::new(tr.t("Harici GPU", "Discrete GPU")).strong().size(11.0).color(Color32::from_rgb(255, 241, 235)));
                    let gpu_sub = if snap.gpu.is_available {
                        format_mem_pair(snap.gpu.used_vram_gb, snap.gpu.total_vram_gb, mu)
                    } else {
                        tr.t("Algılanmadı", "Not Detected").to_string()
                    };
                    ui.label(RichText::new(gpu_sub).size(10.0).color(secondary));
                });
            });

            glass_card(&mut cols[2], secondary, |ui| {
                ui.vertical_centered(|ui| {
                    let igpu_t = if snap.igpu.is_available {
                        format_temp(snap.igpu.temperature_c, tu)
                    } else {
                        "N/A".to_string()
                    };
                    draw_circular_gauge(
                        ui,
                        82.0,
                        if snap.igpu.is_available { self.smoothed.igpu_pct } else { 0.0 },
                        "iGPU",
                        &igpu_t,
                        secondary,
                        primary,
                        85.0,
                    );
                    ui.add_space(4.0);
                    ui.label(RichText::new(tr.t("Dahili GPU (iGPU)", "Integrated GPU")).strong().size(11.0).color(Color32::from_rgb(255, 241, 235)));
                    let sub = if snap.igpu.is_available {
                        if snap.igpu.dedicated_vram_gb < 0.5 && snap.igpu.shared_total_gb >= 0.1 {
                            format!(
                                "{}: {}",
                                tr.t("Payl", "Shr"),
                                format_mem_pair(snap.igpu.shared_used_gb, snap.igpu.shared_total_gb, mu)
                            )
                        } else if snap.igpu.used_vram_gb >= 0.05 && snap.igpu.total_vram_gb >= 0.1 {
                            format_mem_pair(snap.igpu.used_vram_gb, snap.igpu.total_vram_gb, mu)
                        } else {
                            format_mem_single(snap.igpu.dedicated_vram_gb, mu)
                        }
                    } else {
                        tr.t("Algılanmadı", "Not Detected").to_string()
                    };
                    ui.label(RichText::new(sub).size(10.0).color(secondary));
                });
            });

            glass_card(&mut cols[3], secondary, |ui| {
                ui.vertical_centered(|ui| {
                    let ram_sub = if mu == "MB" {
                        format!("{:.0} MB", snap.ram.used_gb * 1024.0)
                    } else if snap.ram.used_gb >= 1.0 {
                        format!("{:.0} GB", snap.ram.used_gb.round())
                    } else {
                        format!("{:.0} MB", snap.ram.used_gb * 1024.0)
                    };
                    draw_circular_gauge(
                        ui,
                        82.0,
                        self.smoothed.ram_pct,
                        "RAM",
                        &ram_sub,
                        secondary,
                        primary,
                        75.0_f32.min(self.settings.ram_use_thresh),
                    );
                    ui.add_space(4.0);
                    let ram_title = if !snap.ram.memory_type.is_empty() && snap.ram.configured_speed_mhz > 0 {
                        format!("{} ({} {} MHz)", tr.t("Bellek", "RAM"), snap.ram.memory_type, snap.ram.configured_speed_mhz)
                    } else if !snap.ram.memory_type.is_empty() {
                        format!("{} ({})", tr.t("Bellek", "RAM"), snap.ram.memory_type)
                    } else {
                        tr.t("Bellek (RAM)", "Memory (RAM)").to_string()
                    };
                    ui.label(RichText::new(ram_title).strong().size(11.0).color(Color32::from_rgb(255, 241, 235)));
                    let ram_pair = if mu == "MB" {
                        format!("{:.0} / {:.0} MB", snap.ram.used_gb * 1024.0, snap.ram.installed_gb * 1024.0)
                    } else {
                        format!("{:.1} / {:.0} GB", snap.ram.used_gb, snap.ram.installed_gb)
                    };
                    ui.label(RichText::new(ram_pair).size(10.0).color(secondary));
                });
            });
        });

        ui.add_space(8.0);

        // Storage + Network + FPS Strip (2 clean rows with live SSD Read/Write + Hardware Max)
        glass_card(ui, secondary, |ui| {
            ui.horizontal_wrapped(|ui| {
                let ssd_iface = if snap.storage.primary_interface.is_empty() {
                    "SSD".to_string()
                } else {
                    format!("SSD [{}]", snap.storage.primary_interface)
                };
                let max_io_part = snap
                    .storage
                    .disks
                    .first()
                    .filter(|d| d.hardware_read_mbps > 0)
                    .map(|d| {
                        format!(
                            "  •  {}: ~{}/~{} MB/s",
                            tr.t("Maks", "Max"),
                            d.hardware_read_mbps,
                            d.hardware_write_mbps
                        )
                    })
                    .unwrap_or_default();
                ui.label(
                    RichText::new(format!(
                        "{}: %{:.0}  •  {}  •  {}: {} / {}: {}{}",
                        ssd_iface,
                        snap.storage.usage_percent,
                        format_temp(snap.storage.temperature_c, tu),
                        tr.t("Oku", "R"),
                        format_speed(snap.storage.read_mbps, su),
                        tr.t("Yaz", "W"),
                        format_speed(snap.storage.write_mbps, su),
                        max_io_part,
                    ))
                    .size(11.0)
                    .color(secondary),
                );
            });
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "{}: ↓{}   ↑{}",
                        tr.t("Ağ", "Net"),
                        format_speed(snap.network.download_mbps, su),
                        format_speed(snap.network.upload_mbps, su)
                    ))
                    .size(11.0)
                    .color(Color32::from_rgb(203, 213, 225)),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let fps_txt = match snap.fps {
                        Some(f) => format!("FPS: {}", f),
                        None => "FPS: --".to_string(),
                    };
                    ui.label(RichText::new(fps_txt).strong().size(12.5).color(primary));
                });
            });
        });

        ui.add_space(8.0);

        // Power & Wattage Card (GPU & Total Device only)
        glass_card(ui, secondary, |ui| {
            ui.label(
                RichText::new(tr.t("Güç Tüketimi (Watt)", "Power Consumption (Watts)"))
                    .strong()
                    .size(12.0)
                    .color(secondary),
            );
            ui.add_space(4.0);
            ui.columns(2, |cols| {
                cols[0].vertical(|ui| {
                    ui.label(RichText::new(tr.t("Ekran Kartı (GPU)", "GPU Power")).size(10.5).color(Color32::GRAY));
                    ui.label(RichText::new(snap.gpu.power_text()).strong().size(14.5).color(primary));
                });
                cols[1].vertical(|ui| {
                    ui.label(RichText::new(tr.t("Genel Cihaz", "Total Device")).size(10.5).color(Color32::GRAY));
                    ui.label(
                        RichText::new(snap.power.device_text())
                            .strong()
                            .size(14.5)
                            .color(Color32::from_rgb(255, 241, 235)),
                    );
                });
            });
            if !snap.power.source_note.is_empty() {
                let bat = snap
                    .power
                    .battery_percent
                    .map(|b| format!("  •  Pil: {}%", b))
                    .unwrap_or_default();
                ui.label(
                    RichText::new(format!("{}{}", snap.power.source_note, bat))
                        .size(10.0)
                        .color(Color32::from_rgb(160, 175, 190)),
                );
            }
        });

        ui.add_space(8.0);

        // Core Load Bars
        glass_card(ui, secondary, |ui| {
            ui.label(
                RichText::new(format!(
                    "{} ({}C / {}T)",
                    tr.t("Çekirdek Yükleri", "CPU Core Loads"),
                    snap.cpu.physical_cores,
                    snap.cpu.logical_processors
                ))
                .strong()
                .size(11.5)
                .color(secondary),
            );
            ui.add_space(4.0);
            let core_slice: &[f32] = if self.smoothed.core_loads.len() == snap.cpu.per_core_usage.len() {
                &self.smoothed.core_loads
            } else {
                &snap.cpu.per_core_usage
            };
            let cols = if core_slice.len() > 8 { 4 } else { 2 };
            egui::Grid::new("core_grid").num_columns(cols).spacing([10.0, 4.0]).show(ui, |ui| {
                for (i, &u) in core_slice.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("C{:02}", i)).size(10.0).color(Color32::GRAY));
                        let bar = egui::ProgressBar::new((u / 100.0).clamp(0.0, 1.0))
                            .desired_width(64.0)
                            .desired_height(9.0)
                            .fill(if u >= self.settings.cpu_use_thresh { primary } else { secondary });
                        ui.add(bar);
                        ui.label(RichText::new(format!("{:.0}%", u)).size(10.0));
                    });
                    if (i + 1) % cols == 0 {
                        ui.end_row();
                    }
                }
            });
        });
    }

    fn render_tab_hardware(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        snap: &HardwareSnapshot,
        tr: &I18n,
        primary: Color32,
        secondary: Color32,
    ) {
        let tu = &self.settings.temp_unit;
        let su = &self.settings.speed_unit;
        let mu = &self.settings.mem_unit;

        // 0. SYSTEM / MOTHERBOARD / BIOS BRAND & MODEL
        if !snap.system.system_model.is_empty()
            || !snap.system.board_model.is_empty()
            || !snap.system.bios_version.is_empty()
        {
            glass_card(ui, secondary, |ui| {
                ui.label(
                    RichText::new(tr.t("SİSTEM & ANAKART (MARKA / MODEL)", "SYSTEM & MOTHERBOARD (BRAND / MODEL)"))
                        .strong()
                        .size(11.0)
                        .color(secondary),
                );
                let sys_full = [snap.system.system_vendor.as_str(), snap.system.system_model.as_str()]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                let board_full = [snap.system.board_vendor.as_str(), snap.system.board_model.as_str()]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                let bios_full = [snap.system.bios_vendor.as_str(), snap.system.bios_version.as_str()]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                if !sys_full.is_empty() {
                    ui.label(
                        RichText::new(sys_full)
                            .strong()
                            .size(13.0)
                            .color(Color32::from_rgb(255, 241, 235)),
                    );
                }
                let mut meta_parts: Vec<String> = Vec::new();
                if !board_full.is_empty() {
                    meta_parts.push(format!("{}: {}", tr.t("Anakart", "Motherboard"), board_full));
                }
                if !bios_full.is_empty() {
                    meta_parts.push(format!("BIOS: {}", bios_full));
                }
                if !snap.system.cpu_socket.is_empty() {
                    meta_parts.push(format!("{}: {}", tr.t("Soket", "Socket"), snap.system.cpu_socket));
                }
                if !meta_parts.is_empty() {
                    ui.label(
                        RichText::new(meta_parts.join("   |   "))
                            .size(11.0)
                            .color(Color32::from_rgb(203, 213, 225)),
                    );
                }
            });
            ui.add_space(6.0);
        }

        glass_card(ui, secondary, |ui| {
            ui.label(RichText::new(tr.t("İŞLEMCİ (CPU)", "PROCESSOR (CPU)")).strong().size(11.0).color(secondary));
            ui.label(RichText::new(&snap.cpu.name).strong().size(13.0).color(Color32::from_rgb(255, 241, 235)));
            ui.label(
                RichText::new(format!(
                    "{}: {} / {}   |   {}: {:.2} GHz   |   {}: {:.1}%   |   {}: {}",
                    tr.t("Çekirdek", "Cores"),
                    snap.cpu.physical_cores,
                    snap.cpu.logical_processors,
                    tr.t("Frekans", "Clock"),
                    snap.cpu.current_clock_ghz,
                    tr.t("Kullanım", "Usage"),
                    snap.cpu.usage_percent,
                    tr.t("Sıcaklık", "Temp"),
                    format_temp(snap.cpu.temperature_c, tu)
                ))
                .size(11.0)
                .color(Color32::from_rgb(203, 213, 225)),
            );

            #[cfg(windows)]
            {
                ui.add_space(4.0);
                let installing = self.pawnio_installing.load(Ordering::Relaxed);
                let p_msg = self
                    .pawnio_status_msg
                    .read()
                    .map(|g| g.clone())
                    .unwrap_or_default();
                if snap.pawnio_installed {
                    ui.label(
                        RichText::new(tr.t(
                            "• PawnIO Donanım Sürücüsü aktif (CPU Watt & Çekirdek Sıcaklığı — WinRing0 yok).",
                            "• PawnIO Hardware Driver active (CPU Watts & Core Temp — zero WinRing0).",
                        ))
                        .size(10.5)
                        .color(Color32::from_rgb(110, 231, 183)),
                    );
                } else {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(tr.t(
                                "Kesin donanım CPU Watt & çekirdek sıcaklığı için dahili PawnIO sürücüsü (WinRing0 yerine):",
                                "For exact hardware CPU Watts & core temps, install integrated PawnIO (replaces WinRing0):",
                            ))
                            .size(10.5)
                            .color(secondary),
                        );
                        if ui
                            .add_enabled(
                                !installing,
                                egui::Button::new(
                                    RichText::new(if installing {
                                        tr.t("Kuruluyor...", "Installing...")
                                    } else {
                                        tr.t("PawnIO Sürücüsünü Kur", "Install PawnIO Driver")
                                    })
                                    .strong()
                                    .size(10.5)
                                    .color(primary),
                                ),
                            )
                            .clicked()
                        {
                            self.trigger_pawnio_install(ctx, tr.en);
                        }
                        if ui.link(RichText::new("pawnio.eu").size(10.0).color(secondary)).clicked() {
                            open_url_non_elevated("https://pawnio.eu");
                        }
                    });
                }
                if !p_msg.is_empty() {
                    ui.label(RichText::new(p_msg).size(10.0).color(secondary));
                }
            }
        });

        ui.add_space(6.0);

        glass_card(ui, secondary, |ui| {
            ui.label(RichText::new(tr.t("HARİCİ EKRAN KARTI (dGPU)", "DISCRETE GPU")).strong().size(11.0).color(secondary));
            ui.label(RichText::new(if snap.gpu.name.is_empty() { tr.t("Algılanmadı", "Not Detected") } else { &snap.gpu.name }).strong().size(13.0).color(Color32::from_rgb(255, 241, 235)));
            ui.label(
                RichText::new(format!(
                    "VRAM: {}   |   {}: {:.0}%   |   {}: {}   |   {}: {}\n{}: {}   |   Fan: {}   |   {}: {}",
                    format_mem_pair(snap.gpu.used_vram_gb, snap.gpu.total_vram_gb, mu),
                    tr.t("Kullanım", "Usage"),
                    snap.gpu.usage_percent,
                    tr.t("Sıcaklık", "Temp"),
                    format_temp(snap.gpu.temperature_c, tu),
                    tr.t("Güç", "Power"),
                    snap.gpu.power_text(),
                    tr.t("Saat Hızı", "Clock"),
                    snap.gpu.clock_mhz.map(|c| format!("{} MHz", c)).unwrap_or_else(|| "N/A".to_string()),
                    snap.gpu.fan_percent.map(|f| format!("{}%", f)).unwrap_or_else(|| "N/A".to_string()),
                    tr.t("Sürücü", "Driver"),
                    if snap.gpu.driver_version.is_empty() { "N/A" } else { &snap.gpu.driver_version }
                ))
                .size(11.0)
                .color(Color32::from_rgb(203, 213, 225)),
            );
        });

        ui.add_space(6.0);

        if snap.igpu.is_available {
            glass_card(ui, secondary, |ui| {
                ui.label(RichText::new(tr.t("DAHİLİ GPU (iGPU)", "INTEGRATED GPU")).strong().size(11.0).color(secondary));
                ui.label(RichText::new(&snap.igpu.name).strong().size(12.5).color(Color32::from_rgb(255, 241, 235)));
                let temp_base = format_temp(snap.igpu.temperature_c, tu);
                let temp_disp = match (&snap.igpu.temperature_c, &snap.igpu.sensor_note) {
                    (Some(_), Some(note)) => format!("{} ({})", temp_base, note),
                    _ => temp_base,
                };
                ui.label(
                    RichText::new(format!(
                        "{}: {:.0}%   |   {}: {}   |   {}: {}   |   {}: {}\n{}: {}   |   {}: {}   |   {}: {}",
                        tr.t("Kullanım", "Usage"),
                        snap.igpu.usage_percent,
                        tr.t("Sıcaklık", "Temp"),
                        temp_disp,
                        tr.t("Saat Hızı", "Clock"),
                        snap.igpu.clock_mhz.map(|c| format!("{} MHz", c)).unwrap_or_else(|| "N/A".to_string()),
                        tr.t("Güç", "Power"),
                        snap.igpu.power_text(),
                        tr.t("Adanmış VRAM", "Dedicated VRAM"),
                        format_mem_single(snap.igpu.dedicated_vram_gb, mu),
                        tr.t("Paylaşılan Bellek", "Shared Memory"),
                        format_mem_pair(snap.igpu.shared_used_gb, snap.igpu.shared_total_gb, mu),
                        tr.t("Sürücü", "Driver"),
                        if snap.igpu.driver_version.is_empty() { "N/A" } else { &snap.igpu.driver_version }
                    ))
                    .size(11.0)
                    .color(Color32::from_rgb(203, 213, 225)),
                );
            });
            ui.add_space(6.0);
        }

        glass_card(ui, secondary, |ui| {
            ui.label(RichText::new(tr.t("GÜÇ & WATT DEĞERLERİ", "POWER & WATTAGE")).strong().size(11.0).color(secondary));
            ui.label(
                RichText::new(format!(
                    "{}: {}   |   {}: {}\n{}: {}   |   {}: {}",
                    tr.t("Ekran Kartı (GPU)", "GPU"),
                    snap.gpu.power_text(),
                    tr.t("Genel Cihaz", "Total Device"),
                    snap.power.device_text(),
                    tr.t("Kaynak", "Source"),
                    if snap.power.source_note.is_empty() { "N/A" } else { &snap.power.source_note },
                    tr.t("Güç Durumu", "Power Mode"),
                    if snap.power.on_battery { tr.t("Pil", "Battery") } else { tr.t("Adaptör / AC", "AC Power") }
                ))
                .size(11.0)
                .color(Color32::from_rgb(203, 213, 225)),
            );
        });

        ui.add_space(6.0);

        glass_card(ui, secondary, |ui| {
            let ram_ddr = if snap.ram.memory_type.is_empty() {
                "RAM".to_string()
            } else {
                snap.ram.memory_type.clone()
            };
            let ram_hdr = if snap.ram.speed_mhz > 0 {
                let active_mhz = if snap.ram.configured_speed_mhz > 0 {
                    snap.ram.configured_speed_mhz
                } else {
                    snap.ram.speed_mhz
                };
                if snap.ram.total_slots > 0 {
                    format!(
                        "{} — {} • {} MHz ({}: {} MHz) • {}/{} Slot",
                        tr.t("BELLEK (RAM)", "MEMORY (RAM)"),
                        ram_ddr,
                        snap.ram.speed_mhz,
                        tr.t("Aktif", "Active"),
                        active_mhz,
                        snap.ram.populated_slots,
                        snap.ram.total_slots,
                    )
                } else {
                    format!(
                        "{} — {} • {} MHz ({}: {} MHz)",
                        tr.t("BELLEK (RAM)", "MEMORY (RAM)"),
                        ram_ddr,
                        snap.ram.speed_mhz,
                        tr.t("Aktif", "Active"),
                        active_mhz,
                    )
                }
            } else {
                tr.t("BELLEK (RAM)", "MEMORY (RAM)").to_string()
            };
            ui.label(RichText::new(ram_hdr).strong().size(11.0).color(secondary));

            let bw_txt = if snap.ram.hardware_bandwidth_gbs > 0.1 {
                format!(
                    "{}: ~{:.1} GB/s   |   ",
                    tr.t("Donanımsal Bant Genişliği", "Hardware Peak Bandwidth"),
                    snap.ram.hardware_bandwidth_gbs
                )
            } else {
                String::new()
            };
            ui.label(
                RichText::new(format!(
                    "{:.1} GB {} ({:.1} GB {})  |  {}: {:.2} GB  |  {}: {:.2} GB ({:.0}%)\n{}{}: {}",
                    snap.ram.installed_gb,
                    tr.t("Takılı", "Installed"),
                    snap.ram.total_gb,
                    tr.t("Kullanılabilir", "Usable"),
                    tr.t("Şu An Kullanılan", "Currently Used"),
                    snap.ram.used_gb,
                    tr.t("Boş", "Free"),
                    snap.ram.free_gb,
                    snap.ram.usage_percent,
                    bw_txt,
                    tr.t("Anlık Bellek I/O", "Live Memory I/O"),
                    format_speed(snap.ram.live_io_mbps, su),
                ))
                .size(11.0)
                .color(Color32::from_rgb(203, 213, 225)),
            );

            if !snap.ram.modules.is_empty() {
                ui.add_space(4.0);
                for m in &snap.ram.modules {
                    let brand_model = [m.manufacturer.as_str(), m.part_number.as_str()]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(" ");
                    let name_disp = if brand_model.is_empty() {
                        tr.t("Bellek Modülü", "Memory Module").to_string()
                    } else {
                        brand_model
                    };
                    let mut details: Vec<String> = Vec::new();
                    details.push(format!("{:.0} GB", m.capacity_gb));
                    if !m.memory_type.is_empty() {
                        details.push(m.memory_type.clone());
                    }
                    if m.rated_speed_mhz > 0 {
                        if m.configured_speed_mhz > 0 && m.configured_speed_mhz != m.rated_speed_mhz {
                            details.push(format!(
                                "{} MHz ({}: {} MHz)",
                                m.rated_speed_mhz,
                                tr.t("Aktif", "Active"),
                                m.configured_speed_mhz
                            ));
                        } else {
                            details.push(format!("{} MHz", m.rated_speed_mhz));
                        }
                    }
                    if !m.form_factor.is_empty() {
                        details.push(m.form_factor.clone());
                    }
                    if !m.slot.is_empty() {
                        details.push(m.slot.clone());
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("• {}", name_disp))
                                .strong()
                                .size(11.0)
                                .color(Color32::from_rgb(255, 241, 235)),
                        );
                        ui.label(
                            RichText::new(format!("— {}", details.join(" • ")))
                                .size(10.5)
                                .color(Color32::from_rgb(203, 213, 225)),
                        );
                    });
                }
            }
        });

        ui.add_space(6.0);

        glass_card(ui, secondary, |ui| {
            ui.label(
                RichText::new(format!(
                    "{} — {:.0} GB ({}: {:.0} GB)  |  {}: {} / {}: {}",
                    tr.t("DEPOLAMA BİRİMLERİ (M.2 / NVMe / SATA)", "STORAGE DRIVES (M.2 / NVMe / SATA)"),
                    snap.storage.total_gb,
                    tr.t("Boş", "Free"),
                    snap.storage.free_gb,
                    tr.t("Okuma", "Read"),
                    format_speed(snap.storage.read_mbps, su),
                    tr.t("Yazma", "Write"),
                    format_speed(snap.storage.write_mbps, su),
                ))
                .strong()
                .size(11.0)
                .color(secondary),
            );
            ui.add_space(4.0);
            if snap.storage.disks.is_empty() {
                ui.label(RichText::new(tr.t("Fiziksel disk bilgisi okunamadı.", "Physical disk details unavailable.")).size(11.0));
            } else {
                for d in &snap.storage.disks {
                    let display_model = if !d.vendor.is_empty()
                        && !d.model.to_lowercase().contains(&d.vendor.to_lowercase())
                    {
                        format!("{} {}", d.vendor, d.model)
                    } else {
                        d.model.clone()
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("• {}", display_model))
                                .strong()
                                .size(11.5)
                                .color(Color32::from_rgb(255, 241, 235)),
                        );
                        egui::Frame::none()
                            .fill(Color32::from_rgba_unmultiplied(48, 42, 58, 220))
                            .stroke(Stroke::new(
                                0.9_f32,
                                Color32::from_rgba_unmultiplied(
                                    secondary.r(),
                                    secondary.g(),
                                    secondary.b(),
                                    135,
                                ),
                            ))
                            .rounding(Rounding::same(5.0))
                            .inner_margin(egui::Margin::symmetric(6.0, 1.0))
                            .show(ui, |ui| {
                                ui.label(RichText::new(&d.interface_label).strong().size(10.0).color(secondary));
                            });
                        let size_part = if d.total_gb >= 1.0 {
                            format!("  •  {:.0} GB", d.total_gb)
                        } else {
                            String::new()
                        };
                        ui.label(
                            RichText::new(format!(
                                "{}{}  •  {}",
                                d.media_type,
                                size_part,
                                format_temp(d.temperature_c, tu)
                            ))
                            .size(11.0)
                            .color(Color32::from_rgb(203, 213, 225)),
                        );
                    });
                    // Hardware rated Read/Write vs Live current Read/Write speed
                    let hw_spec_txt = if d.hardware_read_mbps > 0 {
                        let link_p = if !d.link_spec.is_empty() {
                            format!(" ({})", d.link_spec)
                        } else {
                            String::new()
                        };
                        format!(
                            "   {}: ~{} / ~{} MB/s{}   |   {}: {} / {}",
                            tr.t("Donanımsal Okuma/Yazma", "Hardware Max Read/Write"),
                            d.hardware_read_mbps,
                            d.hardware_write_mbps,
                            link_p,
                            tr.t("Şu An Kullanım (Oku/Yaz)", "Live Usage (R/W)"),
                            format_speed(d.live_read_mbps, su),
                            format_speed(d.live_write_mbps, su),
                        )
                    } else {
                        format!(
                            "   {}: {} / {}",
                            tr.t("Şu An Kullanım (Oku/Yaz)", "Live Usage (R/W)"),
                            format_speed(d.live_read_mbps, su),
                            format_speed(d.live_write_mbps, su),
                        )
                    };
                    ui.label(
                        RichText::new(hw_spec_txt)
                            .size(10.5)
                            .color(Color32::from_rgb(175, 190, 210)),
                    );
                    ui.add_space(2.0);
                }
            }
        });

        ui.add_space(6.0);

        // NETWORK ADAPTER BRAND / MODEL + LINK SPEED + LIVE TRAFFIC
        glass_card(ui, secondary, |ui| {
            ui.label(
                RichText::new(tr.t("AĞ ADAPTÖRÜ (MARKA / MODEL)", "NETWORK ADAPTER (BRAND / MODEL)"))
                    .strong()
                    .size(11.0)
                    .color(secondary),
            );
            let nic_title = if !snap.network.hardware_model.is_empty() {
                snap.network.hardware_model.as_str()
            } else {
                snap.network.adapter_name.as_str()
            };
            ui.label(
                RichText::new(nic_title)
                    .strong()
                    .size(12.0)
                    .color(Color32::from_rgb(255, 241, 235)),
            );
            let link_txt = if snap.network.link_speed_mbps >= 1000 {
                format!("{:.1} Gbps", snap.network.link_speed_mbps as f32 / 1000.0)
            } else if snap.network.link_speed_mbps > 0 {
                format!("{} Mbps", snap.network.link_speed_mbps)
            } else {
                "N/A".to_string()
            };
            ui.label(
                RichText::new(format!(
                    "{}: {}   |   {}: {}   |   ↓{}   ↑{}",
                    tr.t("Arayüz", "Interface"),
                    snap.network.adapter_name,
                    tr.t("Donanımsal Bağlantı Hızı", "Link Speed"),
                    link_txt,
                    format_speed(snap.network.download_mbps, su),
                    format_speed(snap.network.upload_mbps, su),
                ))
                .size(11.0)
                .color(Color32::from_rgb(203, 213, 225)),
            );
            ui.add_space(3.0);
            ui.label(
                RichText::new(format!(
                    "OS: {}  •  {}: {}",
                    snap.os_name,
                    tr.t("Yetki", "Privilege"),
                    if snap.is_admin { tr.t("Yönetici", "Administrator") } else { tr.t("Standart", "Standard") }
                ))
                .size(10.0)
                .color(Color32::GRAY),
            );
        });
    }

    /// Fixed-width 4-column Processes list with RIGHT-CLICK context menu (Open Location, Copy Path, Terminate).
    fn render_tab_processes(
        &mut self,
        ui: &mut egui::Ui,
        snap: &HardwareSnapshot,
        tr: &I18n,
        primary: Color32,
        secondary: Color32,
    ) {
        ui.horizontal_wrapped(|ui| {
            ui.label(tr.t("Ara:", "Search:"));
            ui.add(egui::TextEdit::singleline(&mut self.proc_search).desired_width(145.0));
            ui.checkbox(&mut self.proc_group, tr.t("Grupla", "Group"));
            egui::ComboBox::from_id_salt("proc_sort")
                .selected_text(match self.proc_sort {
                    ProcSort::Cpu => "CPU %",
                    ProcSort::Ram => "RAM",
                    ProcSort::Disk => "Disk",
                    ProcSort::Name => tr.t("Ad", "Name"),
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.proc_sort, ProcSort::Cpu, "CPU %");
                    ui.selectable_value(&mut self.proc_sort, ProcSort::Ram, "RAM");
                    ui.selectable_value(&mut self.proc_sort, ProcSort::Disk, "Disk");
                    ui.selectable_value(&mut self.proc_sort, ProcSort::Name, tr.t("Ad", "Name"));
                });
            let dir_lbl = if self.proc_sort_asc {
                tr.t("Azdan Çoğa ▲", "Ascending ▲")
            } else {
                tr.t("Çoktan Aza ▼", "Descending ▼")
            };
            if ui.button(RichText::new(dir_lbl).size(10.5).color(secondary)).clicked() {
                self.proc_sort_asc = !self.proc_sort_asc;
            }
        });

        ui.label(
            RichText::new(tr.t(
                "İpucu: Sütun başlıklarına tıklayarak sıralayabilir, bir uygulamaya sağ tıklayarak dosya konumunu açabilir veya görevi sonlandırabilirsiniz.",
                "Tip: Click column headers to sort, or right-click any process to open file location, copy path, or terminate.",
            ))
            .size(10.0)
            .color(Color32::from_rgb(155, 168, 185)),
        );
        ui.add_space(4.0);

        let q = self.proc_search.trim().to_lowercase();
        let mut list: Vec<_> = snap
            .processes
            .iter()
            .filter(|p| q.is_empty() || p.name.to_lowercase().contains(&q))
            .collect();

        let asc = self.proc_sort_asc;
        list.sort_by(|a, b| {
            let ord = match self.proc_sort {
                ProcSort::Cpu => a.cpu_percent.total_cmp(&b.cpu_percent),
                ProcSort::Ram => a.ram_mb.total_cmp(&b.ram_mb),
                ProcSort::Disk => a.disk_mbps.total_cmp(&b.disk_mbps),
                ProcSort::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            };
            if asc {
                ord
            } else {
                ord.reverse()
            }
        });

        // Reserve room for Frame horizontal margins (16px) + ScrollArea bar (14px) + 3 column gaps (18px)
        let avail_w = (ui.available_width() - 14.0).max(340.0);
        let inner_w = (avail_w - 16.0).max(320.0);
        let col_cpu = 62.0;
        let col_ram = 76.0;
        let col_disk = 76.0;
        let col_name = (inner_w - col_cpu - col_ram - col_disk - 18.0).max(110.0);

        // Clickable Sortable Table Header
        let arrow = |col: ProcSort| -> &'static str {
            if self.proc_sort == col {
                if self.proc_sort_asc { " ▲" } else { " ▼" }
            } else {
                ""
            }
        };
        let mut clicked_col: Option<ProcSort> = None;
        egui::Frame::none()
            .fill(Color32::from_rgb(46, 26, 38))
            .rounding(Rounding::same(6.0))
            .inner_margin(egui::Margin::symmetric(8.0, 5.0))
            .show(ui, |ui| {
                ui.set_width(inner_w);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if ui
                        .add_sized(
                            [col_name, 16.0],
                            egui::Label::new(
                                RichText::new(format!("{}{}", tr.t("Uygulama", "Process"), arrow(ProcSort::Name)))
                                    .strong()
                                    .size(11.0)
                                    .color(secondary),
                            )
                            .truncate()
                            .sense(egui::Sense::click()),
                        )
                        .clicked()
                    {
                        clicked_col = Some(ProcSort::Name);
                    }
                    if ui
                        .add_sized(
                            [col_cpu, 16.0],
                            egui::Label::new(
                                RichText::new(format!("CPU{}", arrow(ProcSort::Cpu)))
                                    .strong()
                                    .size(11.0)
                                    .color(secondary),
                            )
                            .sense(egui::Sense::click()),
                        )
                        .clicked()
                    {
                        clicked_col = Some(ProcSort::Cpu);
                    }
                    if ui
                        .add_sized(
                            [col_ram, 16.0],
                            egui::Label::new(
                                RichText::new(format!("RAM{}", arrow(ProcSort::Ram)))
                                    .strong()
                                    .size(11.0)
                                    .color(secondary),
                            )
                            .sense(egui::Sense::click()),
                        )
                        .clicked()
                    {
                        clicked_col = Some(ProcSort::Ram);
                    }
                    if ui
                        .add_sized(
                            [col_disk, 16.0],
                            egui::Label::new(
                                RichText::new(format!("Disk{}", arrow(ProcSort::Disk)))
                                    .strong()
                                    .size(11.0)
                                    .color(secondary),
                            )
                            .sense(egui::Sense::click()),
                        )
                        .clicked()
                    {
                        clicked_col = Some(ProcSort::Disk);
                    }
                });
            });
        if let Some(c) = clicked_col {
            if self.proc_sort == c {
                self.proc_sort_asc = !self.proc_sort_asc;
            } else {
                self.proc_sort = c;
                self.proc_sort_asc = c == ProcSort::Name;
            }
        }

        ui.add_space(2.0);

        for (idx, p) in list.into_iter().take(90).enumerate() {
            let name = if p.instance_count > 1 {
                format!("{} ({})", p.name, p.instance_count)
            } else {
                p.name.clone()
            };
            let row_bg = if idx % 2 == 0 {
                Color32::from_rgb(30, 24, 34)
            } else {
                Color32::from_rgb(24, 19, 28)
            };

            let row_resp = egui::Frame::none()
                .fill(row_bg)
                .rounding(Rounding::same(4.0))
                .inner_margin(egui::Margin::symmetric(8.0, 4.0))
                .show(ui, |ui| {
                    ui.set_width(inner_w);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.add_sized(
                            [col_name, 16.0],
                            egui::Label::new(RichText::new(&name).size(11.0).color(Color32::from_rgb(240, 232, 230)))
                                .truncate(),
                        );
                        ui.add_sized(
                            [col_cpu, 16.0],
                            egui::Label::new(RichText::new(format!("{:.1}%", p.cpu_percent)).size(11.0)),
                        );
                        ui.add_sized(
                            [col_ram, 16.0],
                            egui::Label::new(
                                RichText::new(format_ram_mb(p.ram_mb, &self.settings.mem_unit)).size(11.0),
                            ),
                        );
                        ui.add_sized(
                            [col_disk, 16.0],
                            egui::Label::new(
                                RichText::new(format_speed(p.disk_mbps, &self.settings.speed_unit)).size(11.0),
                            ),
                        );
                    });
                })
                .response;

            // Make entire row right-clickable for context menu
            let click_resp = ui.interact(
                row_resp.rect,
                egui::Id::new(("proc_row", p.pid, idx)),
                egui::Sense::click(),
            );
            let pids = p.pids.clone();
            let exe_path = p.exe_path.clone();
            let tr_open = tr.t("Dosya Konumunu Aç", "Open File Location").to_string();
            let tr_copy = tr.t("Dosya Yolunu Kopyala", "Copy File Path").to_string();
            let tr_kill = tr.t("Görevi Sonlandır", "Terminate Process").to_string();

            click_resp.context_menu(|ui| {
                ui.set_min_width(170.0);
                ui.label(RichText::new(&name).strong().color(secondary));
                ui.separator();
                if ui
                    .add_enabled(!exe_path.is_empty(), egui::Button::new(tr_open))
                    .clicked()
                {
                    open_file_location(&exe_path);
                    ui.close_menu();
                }
                if ui
                    .add_enabled(!exe_path.is_empty(), egui::Button::new(tr_copy))
                    .clicked()
                {
                    ui.output_mut(|o| o.copied_text = exe_path.clone());
                    ui.close_menu();
                }
                ui.separator();
                if ui
                    .button(RichText::new(tr_kill).strong().color(primary))
                    .clicked()
                {
                    let _ = kill_processes_by_pids(&pids);
                    ui.close_menu();
                }
            });
        }
    }

    fn render_tab_themes(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &I18n,
        primary: Color32,
        secondary: Color32,
    ) {
        // 1. Background Media Customization (Image / Animated GIF / Video — synced or separate Widget vs Window!)
        glass_card(ui, secondary, |ui| {
            ui.label(
                RichText::new(tr.t(
                    "ARKA PLAN MEDYASI (GÖRSEL / GIF / VİDEO)",
                    "BACKGROUND MEDIA (IMAGE / GIF / VIDEO)",
                ))
                .strong()
                .size(11.0)
                .color(secondary),
            );
            ui.add_space(3.0);

            ui.checkbox(
                &mut self.settings.bg_sync_modes,
                tr.t(
                    "Widget ve Pencere modları için aynı arka planı kullan",
                    "Use the same background for Widget & Window modes",
                ),
            );
            ui.checkbox(
                &mut self.settings.auto_theme_from_bg,
                tr.t(
                    "Görsel seçildiğinde tema renklerini otomatik uyarla",
                    "Auto-adapt theme colors from selected media",
                ),
            );

            ui.add_space(4.0);
            // Widget (or Shared) Background Row
            ui.horizontal_wrapped(|ui| {
                let lbl = if self.settings.bg_sync_modes {
                    tr.t("Ortak Arka Plan:", "Shared Background:")
                } else {
                    tr.t("Widget Arka Planı:", "Widget Background:")
                };
                ui.label(RichText::new(lbl).strong().size(11.0));
                if ui.button(tr.t("Görsel / GIF / Video Seç...", "Pick Image / GIF / Video...")).clicked() {
                    if let Some(p) = pick_media_file(tr.en) {
                        self.settings.widget_bg_media = p;
                        if self.settings.bg_sync_modes {
                            self.settings.window_bg_media = self.settings.widget_bg_media.clone();
                        }
                    }
                }
                if !self.settings.widget_bg_media.is_empty()
                    && ui.small_button(tr.t("Temizle", "Clear")).clicked()
                {
                    self.settings.widget_bg_media.clear();
                    self.widget_bg_player.clear();
                    if self.settings.bg_sync_modes {
                        self.settings.window_bg_media.clear();
                        self.window_bg_player.clear();
                    }
                }
            });
            if !self.settings.widget_bg_media.is_empty() {
                ui.label(
                    RichText::new(&self.settings.widget_bg_media)
                        .size(9.5)
                        .color(Color32::GRAY),
                );
            }
            if !self.widget_bg_player.status_msg.is_empty() {
                ui.label(
                    RichText::new(&self.widget_bg_player.status_msg)
                        .size(10.0)
                        .color(secondary),
                );
            }

            // Separate Window Background Row when unsynced
            if !self.settings.bg_sync_modes {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(tr.t("Pencere Arka Planı:", "Window Background:")).strong().size(11.0));
                    if ui.button(tr.t("Pencere İçin Seç...", "Pick for Window...")).clicked() {
                        if let Some(p) = pick_media_file(tr.en) {
                            self.settings.window_bg_media = p;
                        }
                    }
                    if !self.settings.window_bg_media.is_empty()
                        && ui.small_button(tr.t("Temizle", "Clear")).clicked()
                    {
                        self.settings.window_bg_media.clear();
                        self.window_bg_player.clear();
                    }
                });
                if !self.settings.window_bg_media.is_empty() {
                    ui.label(
                        RichText::new(&self.settings.window_bg_media)
                            .size(9.5)
                            .color(Color32::GRAY),
                    );
                }
                if !self.window_bg_player.status_msg.is_empty() {
                    ui.label(
                        RichText::new(&self.window_bg_player.status_msg)
                            .size(10.0)
                            .color(secondary),
                    );
                }
            }

            ui.add_space(4.0);
            ui.add(
                egui::Slider::new(&mut self.settings.bg_media_dim, 0.0..=0.90)
                    .text(tr.t("Arka Plan Karartma (Okunabilirlik)", "Background Dim Veil")),
            );
            ui.horizontal(|ui| {
                ui.label(tr.t("Yerleşim:", "Fit Mode:"));
                for (val, label) in [
                    ("cover", tr.t("Kapla (Cover)", "Cover")),
                    ("contain", tr.t("Sığdır (Contain)", "Contain")),
                    ("stretch", tr.t("Uzat (Stretch)", "Stretch")),
                ] {
                    if ui
                        .selectable_label(self.settings.bg_media_fit == val, label)
                        .clicked()
                    {
                        self.settings.bg_media_fit = val.to_string();
                    }
                }
            });

            if let Some(rgba) = self
                .widget_bg_player
                .first_frame_rgba
                .clone()
                .or_else(|| self.window_bg_player.first_frame_rgba.clone())
            {
                ui.add_space(3.0);
                if ui
                    .button(
                        RichText::new(tr.t(
                            "Görselden Otomatik Tema Renklerini Uygula",
                            "Extract & Apply Theme Colors from Media",
                        ))
                        .strong()
                        .color(primary),
                    )
                    .clicked()
                {
                    let pal = extract_theme_from_rgba(&rgba);
                    self.apply_extracted_palette(&pal);
                }
            }
        });

        ui.add_space(6.0);

        // 2. Minimal, Clean Curated Visual Themes (12 Presets — neat 4-column sleek chips, zero overflow)
        glass_card(ui, secondary, |ui| {
            ui.label(
                RichText::new(tr.t("HAZIR TEMALAR", "THEME PRESETS"))
                    .strong()
                    .size(11.0)
                    .color(secondary),
            );
            ui.add_space(5.0);
            for (row_idx, row) in THEME_PRESETS.chunks(4).enumerate() {
                ui.columns(4, |cols| {
                    for (col_idx, preset) in row.iter().enumerate() {
                        let i = row_idx * 4 + col_idx;
                        let p_col = parse_hex_color(preset.primary, primary);
                        let name = if tr.en { preset.name_en } else { preset.name_tr };
                        let active = self.settings.primary_hex.eq_ignore_ascii_case(preset.primary)
                            && self.settings.bg_hex.eq_ignore_ascii_case(preset.bg);

                        let chip_fill = if active {
                            Color32::from_rgba_unmultiplied(p_col.r(), p_col.g(), p_col.b(), 34)
                        } else {
                            Color32::from_rgba_unmultiplied(255, 255, 255, 9)
                        };
                        let chip_stroke = if active {
                            Stroke::new(1.2_f32, p_col)
                        } else {
                            Stroke::new(0.6_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 26))
                        };

                        let resp = egui::Frame::none()
                            .fill(chip_fill)
                            .stroke(chip_stroke)
                            .rounding(Rounding::same(12.0))
                            .inner_margin(egui::Margin::symmetric(8.0, 5.0))
                            .show(&mut cols[col_idx], |ui| {
                                ui.set_width((ui.available_width()).max(60.0));
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let (dot, _) =
                                        ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
                                    ui.painter().circle_filled(dot.center(), 3.8, p_col);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(name)
                                                .size(10.5)
                                                .color(if active {
                                                    Color32::WHITE
                                                } else {
                                                    Color32::from_rgb(218, 214, 224)
                                                }),
                                        )
                                        .truncate(),
                                    );
                                });
                            })
                            .response;

                        let click = cols[col_idx].interact(
                            resp.rect,
                            egui::Id::new(("theme_preset", i)),
                            egui::Sense::click(),
                        );
                        if click.clicked() {
                            self.settings.primary_hex = preset.primary.to_string();
                            self.settings.secondary_hex = preset.secondary.to_string();
                            self.settings.bg_hex = preset.bg.to_string();
                            self.settings.card_hex = preset.card.to_string();
                            self.settings.text_hex = preset.text.to_string();
                            self.settings.custom_theme_name = name.to_string();
                        }
                    }
                });
                ui.add_space(5.0);
            }
        });

        ui.add_space(6.0);

        // 3. Full Custom Theme Studio (Interactive Color Pickers + Geometry)
        glass_card(ui, secondary, |ui| {
            ui.label(
                RichText::new(tr.t("KENDİ TEMANI OLUŞTUR (RENK & ŞEKİL)", "CUSTOM THEME STUDIO (COLORS & SHAPE)"))
                    .strong()
                    .size(11.0)
                    .color(secondary),
            );
            ui.add_space(4.0);

            let pick_row = |ui: &mut egui::Ui, label: &str, hex: &mut String, fallback: Color32| {
                ui.horizontal(|ui| {
                    let mut col = parse_hex_color(hex, fallback);
                    if egui::color_picker::color_edit_button_srgba(
                        ui,
                        &mut col,
                        egui::color_picker::Alpha::Opaque,
                    )
                    .changed()
                    {
                        *hex = color_to_hex(col);
                    }
                    ui.label(RichText::new(label).size(11.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add(egui::TextEdit::singleline(hex).desired_width(74.0));
                    });
                });
            };

            ui.columns(2, |cols| {
                pick_row(&mut cols[0], tr.t("Ana Vurgu Rengi", "Primary Accent"), &mut self.settings.primary_hex, primary);
                pick_row(&mut cols[0], tr.t("İkincil / Kenarlık", "Secondary / Border"), &mut self.settings.secondary_hex, secondary);
                pick_row(&mut cols[0], tr.t("Metin Rengi", "Text Color"), &mut self.settings.text_hex, Color32::WHITE);
                pick_row(&mut cols[1], tr.t("Arka Plan Rengi", "Background Color"), &mut self.settings.bg_hex, Color32::from_rgb(20, 14, 22));
                pick_row(&mut cols[1], tr.t("Kart Yüzey Rengi", "Card Surface"), &mut self.settings.card_hex, Color32::from_rgb(34, 27, 38));
            });

            ui.add_space(4.0);
            ui.add(
                egui::Slider::new(&mut self.settings.corner_radius, 4.0..=24.0)
                    .text(tr.t("Köşe Yuvarlaklığı (px)", "Corner Radius (px)")),
            );
            ui.add(
                egui::Slider::new(&mut self.settings.border_width, 0.5..=3.0)
                    .text(tr.t("Kenarlık Kalınlığı (px)", "Border Width (px)")),
            );
            ui.horizontal(|ui| {
                ui.label(tr.t("Açılış Görünümü:", "Startup Mode:"));
                if ui
                    .selectable_label(
                        !self.settings.startup_mode.eq_ignore_ascii_case("window"),
                        tr.t("Kompakt Widget", "Compact Widget"),
                    )
                    .clicked()
                {
                    self.settings.startup_mode = "widget".to_string();
                }
                if ui
                    .selectable_label(
                        self.settings.startup_mode.eq_ignore_ascii_case("window"),
                        tr.t("Masaüstü Penceresi", "Desktop Window"),
                    )
                    .clicked()
                {
                    self.settings.startup_mode = "window".to_string();
                }
            });

            ui.add(
                egui::Slider::new(&mut self.settings.widget_opacity, 0.25..=1.0)
                    .text(tr.t("Widget Opaklığı", "Widget Opacity")),
            );
            ui.add(
                egui::Slider::new(&mut self.settings.window_opacity, 0.35..=1.0)
                    .text(tr.t("Pencere Opaklığı", "Window Opacity")),
            );

            ui.add_space(6.0);
            self.render_settings_action_bar(ui, ctx, tr, primary, secondary);
        });

        ui.add_space(6.0);

        // 4. Optional Summary OSD Appearance (Background, Background Color & Text Color)
        glass_card(ui, secondary, |ui| {
            ui.label(
                RichText::new(tr.t(
                    "ÖZET MODU (OSD) GÖRÜNÜMÜ (OPSİYONEL)",
                    "SUMMARY OSD APPEARANCE (OPTIONAL)",
                ))
                .strong()
                .size(11.0)
                .color(secondary),
            );
            ui.add_space(3.0);
            self.render_summary_appearance_controls(ui, tr, secondary);
        });
    }

    fn render_summary_appearance_controls(
        &mut self,
        ui: &mut egui::Ui,
        tr: &I18n,
        secondary: Color32,
    ) {
        ui.checkbox(
            &mut self.settings.summary_bg_enabled,
            tr.t(
                "Özet arka planı kullan (Opsiyonel)",
                "Enable Summary background (Optional)",
            ),
        );
        if self.settings.summary_bg_enabled {
            ui.horizontal(|ui| {
                let mut bg_col =
                    parse_hex_color(&self.settings.summary_bg_hex, Color32::from_rgb(20, 14, 22));
                if egui::color_picker::color_edit_button_srgba(
                    ui,
                    &mut bg_col,
                    egui::color_picker::Alpha::Opaque,
                )
                .changed()
                {
                    self.settings.summary_bg_hex = color_to_hex(bg_col);
                }
                ui.label(RichText::new(tr.t("Arka Plan Rengi:", "Background Color:")).size(11.0));
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings.summary_bg_hex)
                        .desired_width(74.0),
                );
            });
            ui.add(
                egui::Slider::new(&mut self.settings.summary_bg_opacity, 0.15..=1.0)
                    .text(tr.t("Özet Arka Plan Opaklığı", "Summary Background Opacity")),
            );
        }

        ui.checkbox(
            &mut self.settings.summary_custom_text_color,
            tr.t(
                "Özel özet yazı rengi kullan (Opsiyonel)",
                "Use custom Summary text color (Optional)",
            ),
        );
        if self.settings.summary_custom_text_color {
            ui.horizontal(|ui| {
                let mut txt_col = parse_hex_color(
                    &self.settings.summary_text_hex,
                    self.text_base_color(),
                );
                if egui::color_picker::color_edit_button_srgba(
                    ui,
                    &mut txt_col,
                    egui::color_picker::Alpha::Opaque,
                )
                .changed()
                {
                    self.settings.summary_text_hex = color_to_hex(txt_col);
                }
                ui.label(RichText::new(tr.t("Özet Yazı Rengi:", "Summary Text Color:")).size(11.0));
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings.summary_text_hex)
                        .desired_width(74.0),
                );
            });
        }

        ui.checkbox(
            &mut self.settings.summary_text_outline_enabled,
            tr.t(
                "Yazı çerçevesi / kenarlık kullan",
                "Enable text outline / border",
            ),
        );
        if self.settings.summary_text_outline_enabled {
            ui.horizontal(|ui| {
                let mut out_col =
                    parse_hex_color(&self.settings.summary_text_outline_hex, Color32::BLACK);
                if egui::color_picker::color_edit_button_srgba(
                    ui,
                    &mut out_col,
                    egui::color_picker::Alpha::Opaque,
                )
                .changed()
                {
                    self.settings.summary_text_outline_hex = color_to_hex(out_col);
                }
                ui.label(
                    RichText::new(tr.t("Çerçeve / Kenarlık Rengi:", "Outline / Border Color:"))
                        .size(11.0),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings.summary_text_outline_hex)
                        .desired_width(74.0),
                );
            });
        }

        // Live mini-preview of the Summary OSD appearance (with real 8-dir text border!)
        ui.add_space(3.0);
        let prev_txt_col = if self.settings.summary_custom_text_color {
            parse_hex_color(&self.settings.summary_text_hex, self.text_base_color())
        } else {
            self.text_base_color()
        };
        let prev_outline = if self.settings.summary_text_outline_enabled {
            let oc = parse_hex_color(&self.settings.summary_text_outline_hex, Color32::BLACK);
            Some(Color32::from_rgba_unmultiplied(oc.r(), oc.g(), oc.b(), 240))
        } else {
            None
        };
        let prev_border = if self.settings.summary_text_outline_enabled
            && !self.settings.summary_text_outline_hex.eq_ignore_ascii_case("#000000")
        {
            let oc = parse_hex_color(&self.settings.summary_text_outline_hex, secondary);
            Color32::from_rgba_unmultiplied(oc.r(), oc.g(), oc.b(), 150)
        } else {
            Color32::from_rgba_unmultiplied(secondary.r(), secondary.g(), secondary.b(), 95)
        };
        let prev_frame = if self.settings.summary_bg_enabled {
            let bg = parse_hex_color(
                &self.settings.summary_bg_hex,
                Color32::from_rgb(20, 14, 22),
            );
            let a = (self.settings.summary_bg_opacity.clamp(0.15, 1.0) * 255.0) as u8;
            egui::Frame::none()
                .fill(Color32::from_rgba_unmultiplied(bg.r(), bg.g(), bg.b(), a))
                .stroke(Stroke::new(0.9_f32, prev_border))
                .rounding(Rounding::same(8.0))
                .inner_margin(egui::Margin::symmetric(6.0, 2.0))
        } else {
            egui::Frame::none()
                .fill(Color32::from_rgba_unmultiplied(255, 255, 255, 8))
                .stroke(Stroke::new(
                    0.6_f32,
                    Color32::from_rgba_unmultiplied(255, 255, 255, 24),
                ))
                .rounding(Rounding::same(8.0))
                .inner_margin(egui::Margin::symmetric(6.0, 2.0))
        };
        let sample_line = format!(
            "CPU 42% {} · GPU 12% {} · RAM 68% · FPS 144",
            format_temp(Some(58.0), &self.settings.temp_unit),
            format_temp(Some(47.0), &self.settings.temp_unit),
        );
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr.t("Önizleme:", "Preview:")).size(10.5).color(Color32::GRAY));
            prev_frame.show(ui, |ui| {
                let _ = draw_shadowed_osd_text(
                    ui,
                    &sample_line,
                    prev_txt_col,
                    prev_outline,
                    self.settings.summary_font_size.clamp(10.0, 15.0),
                    None,
                );
            });
        });
    }

    fn render_settings_action_bar(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &I18n,
        primary: Color32,
        secondary: Color32,
    ) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(RichText::new(tr.t("Ayarları Kaydet", "Save Settings")).strong().color(secondary))
                .clicked()
            {
                save_settings(&self.settings);
                self.settings_saved_snapshot = self.settings.clone();
            }
            if ui
                .button(RichText::new(tr.t("Değişiklikleri İptal Et", "Cancel Changes")))
                .clicked()
            {
                self.settings = self.settings_saved_snapshot.clone();
                self.capturing_hotkey = None;
                self.hotkey_notice.clear();
                self.apply_all_live_settings(ctx);
            }
            if ui
                .button(RichText::new(tr.t("İlk Haline Sıfırla", "Reset to Defaults")).color(primary))
                .clicked()
            {
                self.settings = AppSettings::default();
                self.widget_bg_player.clear();
                self.window_bg_player.clear();
                self.capturing_hotkey = None;
                self.hotkey_notice.clear();
                save_settings(&self.settings);
                self.settings_saved_snapshot = self.settings.clone();
                self.apply_all_live_settings(ctx);
            }
        });
    }

    fn render_tab_settings(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &I18n,
        primary: Color32,
        secondary: Color32,
    ) {
        glass_card(ui, secondary, |ui| {
            ui.label(
                RichText::new(tr.t("KURULUM & TAŞINABİLİR (PORTABLE) MOD", "SYSTEM INSTALLATION & PORTABLE MODE"))
                    .strong()
                    .size(11.0)
                    .color(secondary),
            );
            let mode_txt = if self.is_installed {
                tr.t("Durum: Sisteme Kurulu (Uygulamalar & Başlat Menüsünde görünür)", "Status: Installed (Registered in OS Apps & Start Menu)")
            } else if self.is_portable {
                tr.t("Durum: Taşınabilir (Portable) Mod", "Status: Portable Mode")
            } else {
                tr.t("Durum: Taşınabilir Çalışıyor (Henüz Sisteme Kurulmadı)", "Status: Running Portable (Not Installed to OS Apps)")
            };
            ui.label(RichText::new(mode_txt).size(11.0));
            ui.checkbox(
                &mut self.install_desktop_shortcut,
                tr.t("Masaüstü kısayolu oluştur", "Create Desktop shortcut"),
            );
            ui.horizontal(|ui| {
                if ui
                    .button(tr.t("Sisteme Kur (Uygulamalara Ekle)", "Install to OS Apps"))
                    .clicked()
                {
                    match install_current_to_system(self.install_desktop_shortcut, tr.en) {
                        Ok(msg) => {
                            self.install_status_msg = msg;
                            self.is_installed = true;
                        }
                        Err(e) => self.install_status_msg = e,
                    }
                }
                if self.is_installed
                    && ui
                        .button(RichText::new(tr.t("Sistemden Kaldır", "Uninstall")).color(primary))
                        .clicked()
                {
                    match uninstall_from_system(tr.en) {
                        Ok(msg) => {
                            self.install_status_msg = msg;
                            self.is_installed = false;
                        }
                        Err(e) => self.install_status_msg = e,
                    }
                }
            });
            if !self.install_status_msg.is_empty() {
                ui.label(RichText::new(&self.install_status_msg).size(10.5).color(secondary));
            }
        });

        ui.add_space(6.0);

        glass_card(ui, secondary, |ui| {
            ui.label(
                RichText::new(tr.t("KLAVYE KISAYOLLARI (ÖZELLEŞTİRİLEBİLİR)", "GLOBAL HOTKEYS (CUSTOMIZABLE)"))
                    .strong()
                    .size(11.0)
                    .color(secondary),
            );
            ui.add_space(3.0);

            // Row 1: Summary OSD Hotkey
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr.t("Özet Modu Aç/Kapat:", "Toggle Summary OSD:")).size(11.5));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button(tr.t("Sıfırla", "Reset")).clicked() {
                        self.capturing_hotkey = None;
                        self.hotkey_notice.clear();
                        self.settings.hotkey_summary = DEFAULT_SUMMARY_HOTKEY.to_string();
                        self.hotkeys
                            .rebind(&self.settings.hotkey_summary, &self.settings.hotkey_ghost);
                        save_settings(&self.settings);
                    }
                    let cap = self.capturing_hotkey == Some(HotkeyAction::ToggleSummary);
                    let btn_txt = if cap {
                        tr.t("Tuşlara basın... (Esc)", "Press keys... (Esc)").to_string()
                    } else {
                        self.settings.hotkey_summary.clone()
                    };
                    if ui
                        .button(
                            RichText::new(btn_txt)
                                .strong()
                                .color(if cap { primary } else { Color32::WHITE }),
                        )
                        .clicked()
                    {
                        self.capturing_hotkey = if cap {
                            None
                        } else {
                            Some(HotkeyAction::ToggleSummary)
                        };
                        self.hotkey_notice.clear();
                    }
                });
            });

            // Row 2: Ghost Mode Hotkey
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr.t("Hayalet Modu Aç/Kapat:", "Toggle Ghost Mode:")).size(11.5));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button(tr.t("Sıfırla", "Reset")).clicked() {
                        self.capturing_hotkey = None;
                        self.hotkey_notice.clear();
                        self.settings.hotkey_ghost = DEFAULT_GHOST_HOTKEY.to_string();
                        self.hotkeys
                            .rebind(&self.settings.hotkey_summary, &self.settings.hotkey_ghost);
                        save_settings(&self.settings);
                    }
                    let cap = self.capturing_hotkey == Some(HotkeyAction::ToggleGhost);
                    let btn_txt = if cap {
                        tr.t("Tuşlara basın... (Esc)", "Press keys... (Esc)").to_string()
                    } else {
                        self.settings.hotkey_ghost.clone()
                    };
                    if ui
                        .button(
                            RichText::new(btn_txt)
                                .strong()
                                .color(if cap { primary } else { Color32::WHITE }),
                        )
                        .clicked()
                    {
                        self.capturing_hotkey = if cap {
                            None
                        } else {
                            Some(HotkeyAction::ToggleGhost)
                        };
                        self.hotkey_notice.clear();
                    }
                });
            });

            ui.label(
                RichText::new(tr.t(
                    "İpucu: Kısayol kutusuna tıklayıp herhangi bir tek tuş veya kombinasyona basın (örn. Insert, F9, Ctrl+Alt+S, Win+G). İptal için Esc.",
                    "Tip: Click a shortcut button and press ANY single key or combination (e.g. Insert, F9, Ctrl+Alt+S, Win+G). Press Esc to cancel.",
                ))
                .size(10.0)
                .color(Color32::GRAY),
            );
            let hk_warn = self.hotkeys.warning();
            if !self.hotkey_notice.is_empty() {
                ui.label(RichText::new(&self.hotkey_notice).size(10.5).color(primary));
            } else if !hk_warn.is_empty() {
                ui.label(RichText::new(hk_warn).size(10.5).color(primary));
            }
        });

        ui.add_space(6.0);

        glass_card(ui, secondary, |ui| {
            ui.label(RichText::new(tr.t("GÖRÜNÜM, ÖLÇEKLEME & ŞEFFAFLIK", "APPEARANCE, SCALING & OPACITY")).strong().size(11.0).color(secondary));
            ui.horizontal(|ui| {
                ui.label(tr.t("Dil / Language:", "Language / Dil:"));
                if ui.selectable_label(self.settings.language == "tr", "Türkçe").clicked() {
                    self.settings.language = "tr".to_string();
                }
                if ui.selectable_label(self.settings.language == "en", "English").clicked() {
                    self.settings.language = "en".to_string();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(
                            RichText::new(tr.t("Tema & Arka Plan Stüdyosu →", "Open Theme & Media Studio →"))
                                .strong()
                                .color(primary),
                        )
                        .clicked()
                    {
                        self.tab = DetailTab::Themes;
                    }
                });
            });

            ui.horizontal(|ui| {
                ui.label(tr.t("Açılış Görünümü:", "Startup Mode:"));
                if ui
                    .selectable_label(
                        !self.settings.startup_mode.eq_ignore_ascii_case("window"),
                        tr.t("Kompakt Widget", "Compact Widget"),
                    )
                    .clicked()
                {
                    self.settings.startup_mode = "widget".to_string();
                }
                if ui
                    .selectable_label(
                        self.settings.startup_mode.eq_ignore_ascii_case("window"),
                        tr.t("Masaüstü Penceresi", "Desktop Window"),
                    )
                    .clicked()
                {
                    self.settings.startup_mode = "window".to_string();
                }
            });

            ui.add(
                egui::Slider::new(&mut self.settings.widget_opacity, 0.25..=1.0)
                    .text(tr.t("Widget Opaklığı", "Widget Opacity")),
            );
            ui.add(
                egui::Slider::new(&mut self.settings.window_opacity, 0.35..=1.0)
                    .text(tr.t("Pencere Opaklığı", "Window Opacity")),
            );
            ui.label(
                RichText::new(if tr.en {
                    format!(
                        "Note: Summary OSD ({}) is transparent by default and has its own optional background/color settings below.",
                        self.settings.hotkey_summary
                    )
                } else {
                    format!(
                        "Not: Özet modu ({}) varsayılan olarak şeffaftır; isteğe bağlı arka plan ve yazı rengi ayarlarını aşağıdan açabilirsiniz.",
                        self.settings.hotkey_summary
                    )
                })
                .size(10.0)
                .color(Color32::GRAY),
            );

            ui.add_space(4.0);
            // Crash-proof UI Scale: commits ONLY on drag_stopped / step button (NEVER mid-drag!) and excludes Summary OSD!
            let mut scale_committed = false;
            let scale_resp = ui.add(
                egui::Slider::new(&mut self.settings.ui_scale, 0.85..=1.35)
                    .step_by(0.05)
                    .text(tr.t(
                        "Arayüz Ölçeği (Özet Hariç)",
                        "UI Scale (Excludes Summary OSD)",
                    )),
            );
            if scale_resp.drag_stopped() || scale_resp.lost_focus() {
                scale_committed = true;
            }
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(tr.t("Hızlı Ölçek:", "Quick Scale:")).size(10.5).color(Color32::GRAY));
                for pct in [85u32, 95, 100, 110, 120, 130] {
                    let val = pct as f32 / 100.0;
                    let active = (self.settings.ui_scale - val).abs() < 0.02;
                    if ui
                        .selectable_label(active, format!("{}%", pct))
                        .clicked()
                    {
                        self.settings.ui_scale = val;
                        scale_committed = true;
                    }
                }
            });
            if scale_committed {
                self.settings.ui_scale = self.settings.ui_scale.clamp(0.85, 1.35);
                self.apply_window_geometry(ctx);
            }

            if ui
                .add(egui::Slider::new(&mut self.settings.refresh_ms, 500..=5000).text(tr.t("Yenileme (ms)", "Refresh (ms)")))
                .changed()
            {
                self.telemetry
                    .refresh_ms
                    .store(self.settings.refresh_ms, Ordering::Relaxed);
            }

            if ui
                .checkbox(&mut self.autostart_enabled, tr.t("Sistem açılışında otomatik başlat", "Launch automatically on startup"))
                .changed()
            {
                let _ = set_autostart(self.autostart_enabled);
            }

            ui.add_space(6.0);
            ui.label(
                RichText::new(tr.t("ÖLÇÜM BİRİMLERİ (OPSİYONEL)", "MEASUREMENT UNITS (OPTIONAL)"))
                    .strong()
                    .size(10.5)
                    .color(secondary),
            );
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(tr.t("Sıcaklık:", "Temperature:")).size(11.0));
                for (code, lbl) in [
                    ("C", tr.t("Santigrat (°C)", "Celsius (°C)")),
                    ("F", tr.t("Fahrenheit (°F)", "Fahrenheit (°F)")),
                    ("K", "Kelvin (K)"),
                ] {
                    if ui
                        .selectable_label(self.settings.temp_unit.eq_ignore_ascii_case(code), lbl)
                        .clicked()
                    {
                        self.settings.temp_unit = code.to_string();
                        self.osd_layout_key = 0;
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(tr.t("Ağ / Disk Hızı:", "Net / Disk Speed:")).size(11.0));
                for unit in ["MB/s", "Mbps", "KB/s"] {
                    if ui
                        .selectable_label(self.settings.speed_unit == unit, unit)
                        .clicked()
                    {
                        self.settings.speed_unit = unit.to_string();
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(tr.t("Bellek:", "Memory:")).size(11.0));
                for unit in ["GB", "MB"] {
                    if ui
                        .selectable_label(self.settings.mem_unit == unit, unit)
                        .clicked()
                    {
                        self.settings.mem_unit = unit.to_string();
                    }
                }
            });
        });

        ui.add_space(6.0);

        glass_card(ui, secondary, |ui| {
            let sum_hdr = if tr.en {
                format!("SUMMARY OSD ({}) METRICS, FONT & APPEARANCE", self.settings.hotkey_summary.to_uppercase())
            } else {
                format!("ÖZET MODU ({}) DEĞERLERİ, PUNTO & GÖRÜNÜM", self.settings.hotkey_summary.to_uppercase())
            };
            ui.label(RichText::new(sum_hdr).strong().size(11.0).color(secondary));
            ui.add(
                egui::Slider::new(&mut self.settings.summary_font_size, 9.0..=28.0)
                    .step_by(0.5)
                    .text(tr.t("Özet Punto Boyutu (pt)", "Summary Font Size (pt)")),
            );

            ui.add_space(4.0);
            self.render_summary_appearance_controls(ui, tr, secondary);

            ui.add_space(4.0);
            ui.columns(2, |cols| {
                cols[0].checkbox(&mut self.settings.sum_cpu_pct, "CPU %");
                cols[0].checkbox(&mut self.settings.sum_cpu_temp, "CPU °C");
                cols[0].checkbox(&mut self.settings.sum_gpu_pct, "GPU %");
                cols[0].checkbox(&mut self.settings.sum_gpu_temp, "GPU °C");
                cols[0].checkbox(&mut self.settings.sum_igpu_pct, "iGPU %");
                cols[1].checkbox(&mut self.settings.sum_ram_pct, "RAM %");
                cols[1].checkbox(&mut self.settings.sum_ssd_temp, "SSD °C");
                cols[1].checkbox(&mut self.settings.sum_gpu_watts, tr.t("GPU Watt (W)", "GPU Watts (W)"));
                cols[1].checkbox(&mut self.settings.sum_device_watts, tr.t("Cihaz Watt (W)", "Device Watts (W)"));
                cols[1].checkbox(&mut self.settings.sum_fps, "FPS (ETW / RTSS)");
            });
        });

        ui.add_space(6.0);

        glass_card(ui, secondary, |ui| {
            ui.label(RichText::new(tr.t("UYARI EŞİKLERİ & AYAR YÖNETİMİ", "ALERT THRESHOLDS & SETTINGS ACTIONS")).strong().size(11.0).color(secondary));
            let mut changed = false;
            changed |= ui.add(egui::Slider::new(&mut self.settings.cpu_temp_thresh, 60.0..=105.0).text("CPU °C")).changed();
            changed |= ui.add(egui::Slider::new(&mut self.settings.gpu_temp_thresh, 60.0..=100.0).text("GPU °C")).changed();
            changed |= ui.add(egui::Slider::new(&mut self.settings.cpu_use_thresh, 50.0..=100.0).text("CPU %")).changed();
            changed |= ui.add(egui::Slider::new(&mut self.settings.ram_use_thresh, 50.0..=100.0).text("RAM %")).changed();
            if changed {
                if let Ok(mut g) = self.telemetry.thresholds.write() {
                    *g = (
                        self.settings.cpu_temp_thresh,
                        self.settings.gpu_temp_thresh,
                        self.settings.cpu_use_thresh,
                        self.settings.ram_use_thresh,
                    );
                }
            }
            ui.add_space(6.0);
            self.render_settings_action_bar(ui, ctx, tr, primary, secondary);
        });
    }

    fn render_tab_updates(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tr: &I18n,
        primary: Color32,
        secondary: Color32,
    ) {
        let is_checking = self.checking_updates.load(Ordering::Relaxed);
        let is_installing = self.installing_update.load(Ordering::Relaxed);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !is_checking && !is_installing,
                    egui::Button::new(tr.t("Şimdi Denetle", "Check Now")),
                )
                .clicked()
            {
                self.trigger_update_check(ctx);
            }
            if is_checking {
                ui.spinner();
                ui.label(
                    RichText::new(tr.t("Güncellemeler denetleniyor...", "Checking for updates..."))
                        .size(10.5)
                        .color(secondary),
                );
            } else {
                ui.label(
                    RichText::new(tr.t(
                        "Açılışta ve 6 saatte bir otomatik denetlenir.",
                        "Checked automatically at startup and every 6 hours.",
                    ))
                    .size(10.5)
                    .color(Color32::GRAY),
                );
            }
        });

        ui.add_space(6.0);
        let res_opt = self.update_result.read().ok().and_then(|g| g.clone());
        let action_msg = self
            .update_action_msg
            .read()
            .map(|g| g.clone())
            .unwrap_or_default();

        if is_installing || !action_msg.is_empty() {
            glass_card(ui, primary, |ui| {
                ui.horizontal(|ui| {
                    if is_installing {
                        ui.spinner();
                    }
                    let banner_txt = if !action_msg.is_empty() {
                        action_msg.clone()
                    } else {
                        tr.t(
                            "Şu anda güncelleme yapılıyor, lütfen bekleyin...",
                            "Updating right now, please wait...",
                        )
                        .to_string()
                    };
                    ui.label(
                        RichText::new(banner_txt)
                            .color(if is_installing { primary } else { secondary })
                            .strong()
                            .size(11.5),
                    );
                });
            });
            ui.add_space(6.0);
        }

        if let Some(res) = res_opt {
            glass_card(ui, secondary, |ui| {
                ui.label(
                    RichText::new(format!("babbs v{} ({})", APP_VERSION, res.checked_at))
                        .strong()
                        .color(secondary),
                );
                ui.label(&res.app_status_msg);
                if res.app_update_available && !res.app_download_url.is_empty() {
                    let btn_txt = if is_installing {
                        tr.t("Şu anda güncelleme yapılıyor...", "Updating right now...")
                    } else {
                        tr.t(
                            "Onayla ve babbs Güncellemesini Kur",
                            "Confirm & Install babbs Update",
                        )
                    };
                    if ui
                        .add_enabled(
                            !is_installing,
                            egui::Button::new(RichText::new(btn_txt).strong().color(primary)),
                        )
                        .clicked()
                    {
                        self.installing_update.store(true, Ordering::SeqCst);
                        if let Ok(mut g) = self.update_action_msg.write() {
                            *g = tr
                                .t(
                                    "Şu anda babbs güncellemesi indiriliyor ve kuruluyor, lütfen bekleyin...",
                                    "Downloading & installing babbs update right now, please wait...",
                                )
                                .to_string();
                        }
                        let url = res.app_download_url.clone();
                        let en = tr.en;
                        let msg_arc = Arc::clone(&self.update_action_msg);
                        let inst_flag = Arc::clone(&self.installing_update);
                        let ctx_bg = ctx.clone();
                        std::thread::spawn(move || {
                            let res_msg = match download_and_apply_app_update(&url, en) {
                                Ok(m) => {
                                    ctx_bg.send_viewport_cmd(ViewportCommand::Close);
                                    m
                                }
                                Err(e) => e,
                            };
                            if let Ok(mut g) = msg_arc.write() {
                                *g = res_msg;
                            }
                            inst_flag.store(false, Ordering::SeqCst);
                            ctx_bg.request_repaint();
                        });
                    }
                }
            });

            ui.add_space(6.0);

            glass_card(ui, secondary, |ui| {
                ui.label(
                    RichText::new(tr.t("SİSTEM GÜNCELLEMELERİ (ÖNEMLİ & İSTEĞE BAĞLI)", "SYSTEM UPDATES (IMPORTANT & OPTIONAL)"))
                        .strong()
                        .size(11.0)
                        .color(secondary),
                );
                ui.label(&res.os_status_msg);

                if !res.important_updates.is_empty() {
                    ui.add_space(4.0);
                    ui.label(RichText::new(tr.t("Önemli Güncellemeler:", "Important Updates:")).strong().color(primary));
                    for u in &res.important_updates {
                        ui.label(RichText::new(format!("• {} ({:.1} MB)", u.title, u.size_mb)).size(11.0));
                    }
                    let btn_txt = if is_installing {
                        tr.t("Şu anda güncelleme yapılıyor...", "Updating right now...")
                    } else {
                        tr.t(
                            "Onayla ve Önemli Güncellemeleri Kur",
                            "Confirm & Install Important Updates",
                        )
                    };
                    if ui
                        .add_enabled(!is_installing, egui::Button::new(btn_txt))
                        .clicked()
                    {
                        self.installing_update.store(true, Ordering::SeqCst);
                        if let Ok(mut g) = self.update_action_msg.write() {
                            *g = tr
                                .t(
                                    "Şu anda önemli sistem güncellemeleri indiriliyor ve kuruluyor, lütfen bekleyin...",
                                    "Downloading & installing important system updates right now, please wait...",
                                )
                                .to_string();
                        }
                        let en = tr.en;
                        let msg_arc = Arc::clone(&self.update_action_msg);
                        let inst_flag = Arc::clone(&self.installing_update);
                        let ctx_bg = ctx.clone();
                        std::thread::spawn(move || {
                            let m = install_windows_updates(false, en);
                            if let Ok(mut g) = msg_arc.write() {
                                *g = m;
                            }
                            inst_flag.store(false, Ordering::SeqCst);
                            ctx_bg.request_repaint();
                        });
                    }
                }

                if !res.optional_updates.is_empty() {
                    ui.add_space(6.0);
                    ui.label(RichText::new(tr.t("İsteğe Bağlı Güncellemeler:", "Optional Updates:")).strong().color(secondary));
                    for u in &res.optional_updates {
                        ui.label(RichText::new(format!("• {} ({:.1} MB)", u.title, u.size_mb)).size(11.0));
                    }
                    let btn_txt = if is_installing {
                        tr.t("Şu anda güncelleme yapılıyor...", "Updating right now...")
                    } else {
                        tr.t(
                            "Onayla ve İsteğe Bağlı Güncellemeleri de Kur",
                            "Confirm & Install Optional Updates Too",
                        )
                    };
                    if ui
                        .add_enabled(!is_installing, egui::Button::new(btn_txt))
                        .clicked()
                    {
                        self.installing_update.store(true, Ordering::SeqCst);
                        if let Ok(mut g) = self.update_action_msg.write() {
                            *g = tr
                                .t(
                                    "Şu anda isteğe bağlı sistem güncellemeleri indiriliyor ve kuruluyor, lütfen bekleyin...",
                                    "Downloading & installing optional system updates right now, please wait...",
                                )
                                .to_string();
                        }
                        let en = tr.en;
                        let msg_arc = Arc::clone(&self.update_action_msg);
                        let inst_flag = Arc::clone(&self.installing_update);
                        let ctx_bg = ctx.clone();
                        std::thread::spawn(move || {
                            let m = install_windows_updates(true, en);
                            if let Ok(mut g) = msg_arc.write() {
                                *g = m;
                            }
                            inst_flag.store(false, Ordering::SeqCst);
                            ctx_bg.request_repaint();
                        });
                    }
                }
            });
        } else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(tr.t("Güncellemeler denetleniyor...", "Checking for updates..."));
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn desktop_sidebar_nav_item(
    ui: &mut egui::Ui,
    icon_kind: u8,
    label: &str,
    active: bool,
    badge_dot: bool,
    primary: Color32,
    secondary: Color32,
    text_col: Color32,
) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 36.0), egui::Sense::click());
    let hovered = resp.hovered();

    let bg = if active {
        Color32::from_rgba_unmultiplied(secondary.r(), secondary.g(), secondary.b(), 30)
    } else if hovered {
        Color32::from_rgba_unmultiplied(255, 255, 255, 14)
    } else {
        Color32::TRANSPARENT
    };
    let painter = ui.painter();
    if bg != Color32::TRANSPARENT {
        painter.rect_filled(rect, Rounding::same(8.0), bg);
    }

    // Windows 11 Settings / Discord signature left vertical accent indicator bar
    if active {
        let bar = egui::Rect::from_min_max(
            egui::pos2(rect.left() + 2.0, rect.top() + 8.0),
            egui::pos2(rect.left() + 5.0, rect.bottom() - 8.0),
        );
        painter.rect_filled(bar, Rounding::same(2.0), primary);
    }

    let fg = if active {
        text_col
    } else if hovered {
        Color32::from_rgba_unmultiplied(text_col.r(), text_col.g(), text_col.b(), 230)
    } else {
        Color32::from_rgba_unmultiplied(text_col.r(), text_col.g(), text_col.b(), 175)
    };
    let icon_col = if active { primary } else { fg };
    let ic = egui::pos2(rect.left() + 21.0, rect.center().y);
    let st = Stroke::new(1.5_f32, icon_col);

    // Crisp custom-drawn geometric vector icons (works identically on all fonts/OSes!)
    match icon_kind {
        0 => {
            // Overview: 2x2 dashboard grid
            let d = 5.5;
            let sz = Vec2::splat(4.5);
            painter.rect_stroke(egui::Rect::from_min_size(ic + Vec2::new(-d, -d), sz), 1.0, st);
            painter.rect_stroke(egui::Rect::from_min_size(ic + Vec2::new(1.0, -d), sz), 1.0, st);
            painter.rect_stroke(egui::Rect::from_min_size(ic + Vec2::new(-d, 1.0), sz), 1.0, st);
            painter.rect_stroke(egui::Rect::from_min_size(ic + Vec2::new(1.0, 1.0), sz), 1.0, st);
        }
        1 => {
            // Hardware: microchip square with pins
            let chip = egui::Rect::from_center_size(ic, Vec2::splat(9.0));
            painter.rect_stroke(chip, 1.5, st);
            for off in [-2.5f32, 2.5] {
                painter.line_segment([egui::pos2(ic.x + off, chip.top() - 2.5), egui::pos2(ic.x + off, chip.top())], st);
                painter.line_segment([egui::pos2(ic.x + off, chip.bottom()), egui::pos2(ic.x + off, chip.bottom() + 2.5)], st);
                painter.line_segment([egui::pos2(chip.left() - 2.5, ic.y + off), egui::pos2(chip.left(), ic.y + off)], st);
                painter.line_segment([egui::pos2(chip.right(), ic.y + off), egui::pos2(chip.right() + 2.5, ic.y + off)], st);
            }
        }
        2 => {
            // Processes: 3 horizontal activity bars
            for (i, len) in [11.0f32, 8.0, 10.0].iter().enumerate() {
                let y = ic.y - 4.0 + (i as f32) * 4.0;
                painter.line_segment([egui::pos2(ic.x - 5.5, y), egui::pos2(ic.x - 5.5 + *len, y)], st);
            }
        }
        3 => {
            // Themes & Media: sleek stacked diamond / layers swatch icon
            let top = egui::pos2(ic.x, ic.y - 5.2);
            let right = egui::pos2(ic.x + 5.8, ic.y - 1.5);
            let mid = egui::pos2(ic.x, ic.y + 2.0);
            let left = egui::pos2(ic.x - 5.8, ic.y - 1.5);
            painter.line_segment([top, right], st);
            painter.line_segment([right, mid], st);
            painter.line_segment([mid, left], st);
            painter.line_segment([left, top], st);
            painter.line_segment([egui::pos2(ic.x - 5.5, ic.y + 2.2), egui::pos2(ic.x, ic.y + 5.5)], st);
            painter.line_segment([egui::pos2(ic.x, ic.y + 5.5), egui::pos2(ic.x + 5.5, ic.y + 2.2)], st);
        }
        4 => {
            // Settings: slider lines with knobs
            painter.line_segment([egui::pos2(ic.x - 6.0, ic.y - 3.0), egui::pos2(ic.x + 6.0, ic.y - 3.0)], st);
            painter.circle_filled(egui::pos2(ic.x - 1.5, ic.y - 3.0), 2.2, icon_col);
            painter.line_segment([egui::pos2(ic.x - 6.0, ic.y + 3.0), egui::pos2(ic.x + 6.0, ic.y + 3.0)], st);
            painter.circle_filled(egui::pos2(ic.x + 2.0, ic.y + 3.0), 2.2, icon_col);
        }
        _ => {
            // Updates: downward arrow into tray
            painter.line_segment([egui::pos2(ic.x, ic.y - 5.5), egui::pos2(ic.x, ic.y + 2.5)], st);
            painter.line_segment([egui::pos2(ic.x - 3.2, ic.y - 0.5), egui::pos2(ic.x, ic.y + 2.8)], st);
            painter.line_segment([egui::pos2(ic.x + 3.2, ic.y - 0.5), egui::pos2(ic.x, ic.y + 2.8)], st);
            painter.line_segment([egui::pos2(ic.x - 5.0, ic.y + 5.2), egui::pos2(ic.x + 5.0, ic.y + 5.2)], st);
        }
    }

    painter.text(
        egui::pos2(rect.left() + 36.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(13.0),
        fg,
    );

    if badge_dot {
        painter.circle_filled(egui::pos2(rect.right() - 12.0, rect.center().y), 3.6, primary);
    }

    resp
}

fn desktop_sidebar_mini_btn(
    ui: &mut egui::Ui,
    label: &str,
    active: bool,
    primary: Color32,
    secondary: Color32,
    text_col: Color32,
) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 29.0), egui::Sense::click());
    let hovered = resp.hovered();
    let bg = if active {
        Color32::from_rgba_unmultiplied(primary.r(), primary.g(), primary.b(), 46)
    } else if hovered {
        Color32::from_rgba_unmultiplied(secondary.r(), secondary.g(), secondary.b(), 34)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 10)
    };
    let stroke_col = if active {
        primary
    } else if hovered {
        Color32::from_rgba_unmultiplied(secondary.r(), secondary.g(), secondary.b(), 120)
    } else {
        Color32::from_rgba_unmultiplied(secondary.r(), secondary.g(), secondary.b(), 45)
    };
    let fg = if active {
        text_col
    } else {
        Color32::from_rgba_unmultiplied(text_col.r(), text_col.g(), text_col.b(), 215)
    };
    ui.painter().rect(rect, Rounding::same(7.0), bg, Stroke::new(1.0_f32, stroke_col));
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(11.5),
        fg,
    );
    resp
}

pub fn load_system_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let candidates: &[&str] = if cfg!(windows) {
        &[
            r"C:\Windows\Fonts\segoeui.ttf",
            r"C:\Windows\Fonts\arial.ttf",
        ]
    } else {
        &[
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
        ]
    };

    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("system_ui".to_owned(), egui::FontData::from_owned(bytes));
            if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                fam.insert(0, "system_ui".to_owned());
            }
            break;
        }
    }
    ctx.set_fonts(fonts);
}

fn configure_visuals(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.visuals = egui::Visuals::dark();
    style.visuals.window_fill = Color32::from_rgb(24, 18, 28);
    style.visuals.panel_fill = Color32::TRANSPARENT;
    style.visuals.popup_shadow = egui::epaint::Shadow::NONE;
    style.visuals.override_text_color = Some(Color32::from_rgb(245, 232, 230));
    style.visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(40, 32, 44);
    style.visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(76, 32, 48);
    style.visuals.widgets.active.weak_bg_fill = Color32::from_rgb(108, 38, 60);
    style.visuals.widgets.inactive.rounding = Rounding::same(6.0);
    style.visuals.widgets.hovered.rounding = Rounding::same(6.0);
    style.visuals.widgets.active.rounding = Rounding::same(6.0);
    ctx.set_style(style);
}

#[cfg(test)]
mod clamp_tests {
    use super::*;

    #[test]
    fn single_monitor_never_escapes_any_edge() {
        let mons = [MonitorRect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        }];
        assert_eq!(clamp_pos_during_drag(-150, -40, 480, 294, -50, -10, &mons), (0, 0));
        assert_eq!(
            clamp_pos_during_drag(1800, 900, 480, 294, 1900, 1000, &mons),
            (1920 - 480, 1040 - 294)
        );
        assert_eq!(
            clamp_pos_strict_monitor(1700, 800, 660, 580, &mons),
            (1920 - 660, 1040 - 580)
        );
    }

    #[test]
    fn dual_monitors_allow_smooth_crossing_but_block_outer_edges() {
        let mons = [
            MonitorRect {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            },
            MonitorRect {
                left: 1920,
                top: 0,
                right: 3840,
                bottom: 1040,
            },
        ];
        // Straddling x=1920 border during drag is allowed!
        assert_eq!(
            clamp_pos_during_drag(1750, 100, 480, 294, 1950, 120, &mons),
            (1750, 100)
        );
        // Outer left edge blocked
        assert_eq!(
            clamp_pos_during_drag(-200, 100, 480, 294, 10, 120, &mons),
            (0, 100)
        );
        // Outer right edge of 2nd monitor blocked
        assert_eq!(
            clamp_pos_during_drag(3700, 100, 480, 294, 3800, 120, &mons),
            (3840 - 480, 100)
        );
        // On mode switch while mostly on monitor 2, clamps cleanly into monitor 2
        assert_eq!(
            clamp_pos_strict_monitor(3500, 700, 660, 580, &mons),
            (3840 - 660, 1040 - 580)
        );
    }

    #[test]
    fn asymmetric_l_shaped_monitors_block_dead_corner() {
        let mons = [
            MonitorRect {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            MonitorRect {
                left: 1920,
                top: 200,
                right: 3200,
                bottom: 920,
            },
        ];
        // Dragging into dead space above monitor 2 (y=50, x=2100) snaps into monitor 2's top (200)
        let (cx, cy) = clamp_pos_during_drag(2100, 50, 480, 294, 2200, 210, &mons);
        assert!(cx >= 1920 && cx + 480 <= 3200);
        assert!(cy >= 200 && cy + 294 <= 920);
    }
}
