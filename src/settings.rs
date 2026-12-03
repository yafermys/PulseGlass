use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub widget_opacity: f32,
    pub window_opacity: f32,
    pub ui_scale: f32,
    pub summary_font_size: f32,
    pub summary_bg_enabled: bool,
    pub summary_bg_hex: String,
    pub summary_bg_opacity: f32,
    pub summary_custom_text_color: bool,
    pub summary_text_hex: String,
    pub summary_text_outline_enabled: bool,
    pub summary_text_outline_hex: String,
    pub temp_unit: String,
    pub speed_unit: String,
    pub mem_unit: String,
    pub refresh_ms: u64,
    pub primary_hex: String,
    pub secondary_hex: String,
    pub bg_hex: String,
    pub card_hex: String,
    pub text_hex: String,
    pub corner_radius: f32,
    pub border_width: f32,
    pub custom_theme_name: String,
    pub bg_sync_modes: bool,
    pub widget_bg_media: String,
    pub window_bg_media: String,
    pub bg_media_dim: f32,
    pub bg_media_fit: String,
    pub auto_theme_from_bg: bool,
    pub cpu_temp_thresh: f32,
    pub gpu_temp_thresh: f32,
    pub cpu_use_thresh: f32,
    pub ram_use_thresh: f32,
    pub pos_x: Option<f32>,
    pub pos_y: Option<f32>,
    pub sum_cpu_pct: bool,
    pub sum_cpu_temp: bool,
    pub sum_gpu_pct: bool,
    pub sum_gpu_temp: bool,
    pub sum_igpu_pct: bool,
    pub sum_ram_pct: bool,
    pub sum_ssd_temp: bool,
    pub sum_gpu_watts: bool,
    pub sum_device_watts: bool,
    pub sum_fps: bool,
    pub language: String,
    pub startup_mode: String,
    pub topmost: bool,
    pub desktop_pinned: bool,
    pub hotkey_summary: String,
    pub hotkey_ghost: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            widget_opacity: 0.80,
            window_opacity: 0.94,
            ui_scale: 1.0,
            summary_font_size: 13.5,
            summary_bg_enabled: false,
            summary_bg_hex: "#140E16".to_string(),
            summary_bg_opacity: 0.78,
            summary_custom_text_color: false,
            summary_text_hex: "#FFF1EB".to_string(),
            summary_text_outline_enabled: true,
            summary_text_outline_hex: "#000000".to_string(),
            temp_unit: "C".to_string(),
            speed_unit: "MB/s".to_string(),
            mem_unit: "GB".to_string(),
            refresh_ms: 1000,
            primary_hex: "#FF4D6D".to_string(),
            secondary_hex: "#FFB085".to_string(),
            bg_hex: "#140E16".to_string(),
            card_hex: "#221B26".to_string(),
            text_hex: "#FFF1EB".to_string(),
            corner_radius: 16.0,
            border_width: 1.1,
            custom_theme_name: "Nar Çiçeği".to_string(),
            bg_sync_modes: true,
            widget_bg_media: String::new(),
            window_bg_media: String::new(),
            bg_media_dim: 0.48,
            bg_media_fit: "cover".to_string(),
            auto_theme_from_bg: true,
            cpu_temp_thresh: 85.0,
            gpu_temp_thresh: 85.0,
            cpu_use_thresh: 90.0,
            ram_use_thresh: 90.0,
            pos_x: None,
            pos_y: None,
            sum_cpu_pct: true,
            sum_cpu_temp: true,
            sum_gpu_pct: true,
            sum_gpu_temp: true,
            sum_igpu_pct: false,
            sum_ram_pct: true,
            sum_ssd_temp: true,
            sum_gpu_watts: false,
            sum_device_watts: false,
            sum_fps: true,
            language: "tr".to_string(),
            startup_mode: "widget".to_string(),
            topmost: true,
            desktop_pinned: false,
            hotkey_summary: "Ctrl+Enter".to_string(),
            hotkey_ghost: "Shift+Enter".to_string(),
        }
    }
}

pub fn is_portable_mode() -> bool {
    if std::env::args().any(|a| a.eq_ignore_ascii_case("--portable")) {
        return true;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join("portable.flag").exists()
                || dir.join("babbs.json").exists()
                || dir.join("pulseglass.json").exists()
            {
                return true;
            }
        }
    }
    false
}

pub fn config_path() -> PathBuf {
    if is_portable_mode() {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                return dir.join("babbs.json");
            }
        }
    }
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("babbs").join("settings.json")
}

fn legacy_config_path() -> Option<PathBuf> {
    if is_portable_mode() {
        return std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|d| d.join("pulseglass.json")));
    }
    dirs::config_dir().map(|b| b.join("PulseGlass").join("settings.json"))
}

pub fn load_settings() -> AppSettings {
    let path = config_path();
    if let Ok(text) = fs::read_to_string(&path) {
        let clean = text.trim_start_matches('\u{FEFF}');
        if let Ok(s) = serde_json::from_str::<AppSettings>(clean) {
            return s;
        }
    }
    // Seamless settings migration from previous PulseGlass config folder
    if let Some(old_path) = legacy_config_path() {
        if let Ok(text) = fs::read_to_string(&old_path) {
            let clean = text.trim_start_matches('\u{FEFF}');
            if let Ok(s) = serde_json::from_str::<AppSettings>(clean) {
                save_settings(&s);
                return s;
            }
        }
    }
    AppSettings::default()
}

pub fn save_settings(s: &AppSettings) {
    let path = config_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(s) {
        let _ = fs::write(path, json);
    }
}

pub fn parse_hex_color(hex: &str, fallback: egui::Color32) -> egui::Color32 {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&clean[0..2], 16),
            u8::from_str_radix(&clean[2..4], 16),
            u8::from_str_radix(&clean[4..6], 16),
        ) {
            return egui::Color32::from_rgb(r, g, b);
        }
    }
    fallback
}

pub fn color_to_hex(c: egui::Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}

pub fn format_temp(temp_c: Option<f32>, unit: &str) -> String {
    match temp_c {
        Some(c) => match unit {
            "F" | "f" => format!("{:.0}°F", c * 9.0 / 5.0 + 32.0),
            "K" | "k" => format!("{:.0} K", c + 273.15),
            _ => format!("{:.0}°C", c),
        },
        None => match unit {
            "F" | "f" => "--°F".to_string(),
            "K" | "k" => "-- K".to_string(),
            _ => "--°C".to_string(),
        },
    }
}

pub fn temp_unit_suffix(unit: &str) -> &'static str {
    match unit {
        "F" | "f" => "°F",
        "K" | "k" => " K",
        _ => "°C",
    }
}

pub fn format_speed(mb_per_sec: f32, unit: &str) -> String {
    match unit {
        "Mbps" => format!("{:.1} Mbps", mb_per_sec * 8.0),
        "KB/s" => format!("{:.0} KB/s", mb_per_sec * 1024.0),
        _ => format!("{:.2} MB/s", mb_per_sec),
    }
}

pub fn format_mem_single(gb: f32, unit: &str) -> String {
    match unit {
        "MB" => format!("{:.0} MB", gb * 1024.0),
        _ => {
            if gb >= 0.95 {
                format!("{:.1} GB", gb)
            } else if gb > 0.005 {
                format!("{:.0} MB", (gb * 1024.0).round())
            } else {
                "N/A".to_string()
            }
        }
    }
}

pub fn format_mem_pair(used_gb: f32, total_gb: f32, unit: &str) -> String {
    if total_gb <= 0.01 && used_gb <= 0.01 {
        return "N/A".to_string();
    }
    match unit {
        "MB" => {
            if total_gb > 0.01 {
                format!("{:.0} / {:.0} MB", used_gb * 1024.0, total_gb * 1024.0)
            } else {
                format!("{:.0} MB", used_gb * 1024.0)
            }
        }
        _ => {
            if total_gb > 0.01 {
                format!("{:.1} / {:.1} GB", used_gb, total_gb)
            } else {
                format!("{:.2} GB", used_gb)
            }
        }
    }
}

pub fn format_ram_mb(mb: f32, unit: &str) -> String {
    match unit {
        "MB" => format!("{:.0} MB", mb),
        _ => {
            if mb >= 1024.0 {
                format!("{:.2} GB", mb / 1024.0)
            } else {
                format!("{:.0} MB", mb)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_color_parses_correctly() {
        let c = parse_hex_color("#FF4D6D", egui::Color32::WHITE);
        assert_eq!(c, egui::Color32::from_rgb(255, 77, 109));
        assert_eq!(color_to_hex(c), "#FF4D6D");
    }

    #[test]
    fn unit_conversions_are_accurate() {
        assert_eq!(format_temp(Some(0.0), "C"), "0°C");
        assert_eq!(format_temp(Some(0.0), "F"), "32°F");
        assert_eq!(format_temp(Some(0.0), "K"), "273 K");
        assert_eq!(format_temp(Some(100.0), "F"), "212°F");
        assert_eq!(format_temp(Some(100.0), "K"), "373 K");
        assert_eq!(format_temp(None, "F"), "--°F");
        assert_eq!(format_temp(None, "K"), "-- K");
        assert_eq!(format_speed(10.0, "MB/s"), "10.00 MB/s");
        assert_eq!(format_speed(10.0, "Mbps"), "80.0 Mbps");
        assert_eq!(format_speed(1.5, "KB/s"), "1536 KB/s");
        assert_eq!(format_mem_pair(1.0, 8.0, "GB"), "1.0 / 8.0 GB");
        assert_eq!(format_mem_pair(1.0, 8.0, "MB"), "1024 / 8192 MB");
    }

    #[test]
    fn default_settings_roundtrip() {
        let s = AppSettings::default();
        let json = serde_json::to_string(&s).unwrap();
        let back: AppSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.primary_hex, "#FF4D6D");
        assert!(back.sum_fps);
        assert!(back.sum_ssd_temp);
        assert!((back.summary_font_size - 13.5).abs() < 0.01);
        assert!(!back.summary_bg_enabled);
        assert_eq!(back.summary_bg_hex, "#140E16");
        assert!((back.summary_bg_opacity - 0.78).abs() < 0.01);
        assert!(!back.summary_custom_text_color);
        assert_eq!(back.summary_text_hex, "#FFF1EB");
        assert!(back.summary_text_outline_enabled);
        assert_eq!(back.summary_text_outline_hex, "#000000");
        assert_eq!(back.temp_unit, "C");
        assert_eq!(back.speed_unit, "MB/s");
        assert_eq!(back.mem_unit, "GB");
    }
}
