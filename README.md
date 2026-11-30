# PulseGlass Hardware Monitor (`v2.2.1` — Rust Edition)

A blazing-fast, ultra-lightweight, glassmorphic desktop hardware monitor, pure OSD summary strip, customizable theme & animated background studio, and system utility rewritten from scratch in **Rust** (`egui`/`eframe`) for **Windows** and **Linux**.

---

## 📸 Screenshots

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

## ✨ What's New in `v2.2.1`

- **Native Desktop Application Window Mode (`Pencere`):**
  - Switching to **Window (`Pencere`)** mode now turns PulseGlass into a true native OS desktop window with a **standard Windows dark-mode titlebar** (theme-matched via Windows DWM `DwmSetWindowAttribute`), native Minimize / Maximize / Windows 11 Snap Layouts / Close buttons, full edge resizing, and a unified single-row app toolbar — while **Widget** and **Summary OSD** modes stay sleek floating borderless overlays!
- **Fullscreen Mode + Titlebar Toggle (`F11` / `Esc`):**
  - Added a crisp vector Fullscreen toggle button right between Minimize (`—`) and Close (`×`) in the header bar (plus `F11` / `Esc` shortcuts) to expand PulseGlass into a full-screen hardware dashboard and restore seamlessly.
- **Customizable Summary OSD Text Outline/Border, Background & Colors:**
  - Every Summary OSD character now supports a crisp **8-direction customizable outline/border color** alongside optional rounded background pill, background color, opacity, and custom text color — with live inline preview in both **Settings** and **Themes** tabs.
- **Optional Measurement Units (`°C` / `°F` / `K`, `MB/s` / `Mbps` / `KB/s`, `GB` / `MB`):**
  - Switch temperature units (**Celsius**, **Fahrenheit**, **Kelvin**), network/disk speeds (**MB/s**, **Mbps**, **KB/s**), and memory units (**GB**, **MB**) live across every widget, dashboard, hardware card, process list, and Summary OSD.
- **Live Update Progress Feedback:**
  - Clicking **Update** now immediately displays a highlighted progress banner with an animated spinner (`"Şu anda güncelleme yapılıyor..."` / `"Updating right now..."`) and locks duplicate clicks while downloading/installing.
- **Broadened Multi-Hardware Compatibility & Ultra-Lightweight Engine:**
  - Verified support across **Intel Core (6th–14th Gen & Core Ultra)**, **AMD Ryzen Zen 1–5 (`Family 17h–1Ah` SMN `Tctl/Tdie` via PawnIO)**, **NVIDIA (NVML + Optimus auto-retry)**, **AMD Radeon dGPU & APU (`610M–890M` / Vega)**, **Intel UHD/Iris/Arc (`DXGI` + `PDH` + `D3DKMT` + `IGCL`)**, **iGPU-only laptops** (automatic Summary OSD fallback), and **non-admin NVMe/RAID disk size fallback**.
  - Compiled with **fat LTO + `opt-level = "s"`** (~23% smaller binary, ~15 MB less idle RAM, near-0% gaming overlay overhead).

---

## 🚀 Getting Started

### Windows
- **Option A — System Installer (Windows Installed Apps & Start Menu):**
  Download and run `PulseGlass-Setup.exe` from [**Releases**](https://github.com/yafermys/PulseGlass/releases) (also lets you extract Portable mode).
- **Option B — Portable (Single Executable):**
  Download `PulseGlass.exe` from [**Releases**](https://github.com/yafermys/PulseGlass/releases) and run it directly. You can also install it into Windows Apps anytime from **Settings → Install to OS Apps**.

### Linux
Download the package for your distribution from [**Releases**](https://github.com/yafermys/PulseGlass/releases):
- **Ubuntu / Debian / Mint / Pop!_OS:** `sudo apt install ./pulseglass_2.2.1_amd64.deb`
- **Fedora / RHEL / openSUSE:** `sudo dnf install ./pulseglass-2.2.1-1.x86_64.rpm`
- **Universal AppImage:** `chmod +x PulseGlass-2.2.1-x86_64.AppImage && ./PulseGlass-2.2.1-x86_64.AppImage`
- **Arch / Universal Tarball:** Extract `pulseglass-2.2.1-linux-x86_64.tar.gz` and run `./pulseglass` (or `./install.sh` to add to your desktop menu)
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
