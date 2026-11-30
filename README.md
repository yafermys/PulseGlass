# PulseGlass Hardware Monitor (`v2.2.2` — Rust Edition)

A blazing-fast, ultra-lightweight, glassmorphic desktop hardware monitor, full standard desktop application, pure OSD summary strip, customizable theme & animated background studio, and system utility rewritten from scratch in **Rust** (`egui`/`eframe`) for **Windows** and **Linux**.

---

## 📸 Screenshots

### Standard Desktop Application Window (`Pencere` Mode — Native OS Window + Left Sidebar Navigation)
![Desktop Application Window](Assets/screenshots/desktop-window.png)

### Compact Widget & Summary Strip (Customizable Hotkey, default `Ctrl + Enter`)
| Compact Widget | Summary Strip (Pure OSD) |
| :---: | :---: |
| ![Compact Widget](Assets/screenshots/compact-widget.png) | ![Summary Strip](Assets/screenshots/summary-strip.png) |

### Detailed Dashboard & Hardware Details
| Overview | Hardware Details (NVMe M.2, GPU, PawnIO) |
| :---: | :---: |
| ![Detailed Overview](Assets/screenshots/detailed-overview.png) | ![Hardware Details](Assets/screenshots/hardware.png) |

### Theme & Media Studio (Images / Animated GIF / Video + Auto-Palette + 12 Minimal Presets)
![Theme Studio](Assets/screenshots/themes.png)

### Settings & Update Center
| Settings (Hotkeys, Safe Scaling, Summary OSD Style) | Update Center |
| :---: | :---: |
| ![Settings](Assets/screenshots/settings.png) | ![Update Center](Assets/screenshots/updates.png) |

---

## ✨ What's New in `v2.2.2`

- **True Standard Desktop Application Format (`Pencere` Mode — Like Chrome, Discord & Windows Settings):**
  - **Authentic Desktop Layout:** Completely redesigned `FullWindow` (and `F11` Fullscreen) into a modern **Left Navigation Sidebar (`224 px`) + Right Main Content Pane** with crisp custom vector icons, active left accent indicator, Windows 11 Settings-style page title headers, and a bottom-docked live vitals strip (`CPU • GPU • RAM • Temp`) + mode controls.
  - **Normal Desktop Window Behavior:** Opens **centered on the active monitor** (`1120 × 720`, resizable down to `820 × 520`), uses **normal desktop Z-order by default (`Always on Top` OFF)** so it switches cleanly behind/in front of browsers, Discord, and other apps just like any standard application (with an optional `Üstte` pin toggle inside the sidebar if needed).
  - **Native OS Window Chrome:** Full dark-mode Windows titlebar (`DwmSetWindowAttribute` dark mode + rounded corners + theme-matched caption & border colors), native Minimize / Maximize / Windows 11 Snap Layouts / Close buttons, and Taskbar / Alt+Tab integration.
  - **Optional Desktop Startup Mode:** Choose in **Settings** (`Açılış Görünümü`) whether PulseGlass launches directly as a **Standard Desktop Window** or as a **Compact Floating Widget**.
- **Fullscreen Mode + Titlebar Toggle (`F11` / `Esc`):**
  - Crisp vector Fullscreen toggle button between Minimize (`—`) and Close (`×`) plus `F11` / `Esc` shortcuts.
- **Customizable Summary OSD Text Outline/Border, Background & Units (`°C`/`°F`/`K`, `MB/s`/`Mbps`/`KB/s`, `GB`/`MB`):**
  - 8-direction customizable text outline color, optional background pill, live measurement unit switching, live update spinner feedback, and broad Intel / AMD Ryzen (`Zen 1–5` SMN via PawnIO) / NVIDIA / Radeon / iGPU hardware compatibility.

---

## 🚀 Getting Started

### Windows
- **Option A — System Installer (Windows Installed Apps & Start Menu):**
  Download and run `PulseGlass-Setup.exe` from [**Releases**](https://github.com/yafermys/PulseGlass/releases) (also lets you extract Portable mode).
- **Option B — Portable (Single Executable):**
  Download `PulseGlass.exe` from [**Releases**](https://github.com/yafermys/PulseGlass/releases) and run it directly. You can also install it into Windows Apps anytime from **Settings → Install to OS Apps**.

### Linux
Download the package for your distribution from [**Releases**](https://github.com/yafermys/PulseGlass/releases):
- **Ubuntu / Debian / Mint / Pop!_OS:** `sudo apt install ./pulseglass_2.2.2_amd64.deb`
- **Fedora / RHEL / openSUSE:** `sudo dnf install ./pulseglass-2.2.2-1.x86_64.rpm`
- **Universal AppImage:** `chmod +x PulseGlass-2.2.2-x86_64.AppImage && ./PulseGlass-2.2.2-x86_64.AppImage`
- **Arch / Universal Tarball:** Extract `pulseglass-2.2.2-linux-x86_64.tar.gz` and run `./pulseglass` (or `./install.sh` to add to your desktop menu)
- **Standalone Portable Binary:** `chmod +x pulseglass-linux-x86_64 && ./pulseglass-linux-x86_64`

### Build from Source (Windows & Linux)
```bash
# Portable executable
cargo build --release --bin PulseGlass

# Windows standalone setup wizard (embeds target/release/PulseGlass.exe)
cargo build --release --bin PulseGlass-Setup --features embed-app
```

---

## 📄 License

This project is licensed under the MIT License.
