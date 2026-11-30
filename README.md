# PulseGlass Hardware Monitor (`v2.1.1` — Rust Edition)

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

## ✨ What's New in `v2.1.1`

- **Ultra-Lightweight Performance & Accuracy Engine:**
  - **Zero-bloat startup:** Replaced full startup process scanning with targeted CPU+RAM initialization (~15 MB less idle RAM & faster launch).
  - **Smart background polling:** Process table only refreshes when the `Processes` tab is active (with per-PID path caching and dead-PID pruning); physical SSD temperature uses a fast temp-only refresh on existing drives; `D3DKMT` FFI symbols & DXGI adapters are cached once; Summary OSD skips 60 FPS gauge animation wakeups for near-0% gaming overlay overhead; compiled with full **fat LTO + size optimization (`opt-level = "s"`)**.
- **Complete GPU & Multi-Architecture CPU Telemetry (Intel, AMD Ryzen Zen 1–5 & APUs):**
  - **Universal DXGI + PDH GPU Monitor + Auto-Retrying NVML + D3DKMT + Intel IGCL (`ControlLib.dll`):** Live utilization, clock speed, temperature (including SoC/Package die sensor for on-die iGPUs), and accurate **Dedicated VRAM vs Shared GPU Memory** separation for both dGPU and iGPU.
  - **AMD Ryzen Zen 1–5 (`Family 17h–1Ah`) Support:** Direct SMN temperature reading (`THM_TCON_CUR_TMP` `0x00059800`) via signed PawnIO `AMDFamily17.bin` with automatic `Tctl/Tdie` offset handling, wildcard ACPI thermal zone fallback, and full Radeon 610M–890M/Vega APU classification.
- **Optional Summary OSD Background & Colors + Fixed Width + Rock-Solid Always-on-Top:**
  - Optionally enable a rounded glass background pill, custom background color, opacity, and custom text color for Summary OSD (with live preview in both **Settings** and **Themes** tabs) — transparent by default.
  - Summary OSD locks to a fixed width so values never jitter/resize, never drops behind other windows on toggle, and **Always-on-Top (`Üstte`)** works reliably across Compact, Detail, Full Window, and Summary modes with a non-intrusive Z-order watchdog.
- **Minimal Theme Presets & Clean UTF-8 Turkish Windows Update Titles:**
  - Redesigned the 12 curated theme presets into a sleek 3×4 minimal chip grid; Windows Update scanning now uses UTF-8 Base64 encoding so Turkish characters (`İ, ı, Ğ, ğ, Ş, ş, Ç, ç, Ö, ö, Ü, ü`) always render crisply.

---

## 🚀 Getting Started

### Windows
- **Option A — System Installer (Windows Installed Apps & Start Menu):**
  Download and run `PulseGlass-Setup.exe` from [**Releases**](https://github.com/yafermys/PulseGlass/releases) (also lets you extract Portable mode).
- **Option B — Portable (Single Executable):**
  Download `PulseGlass.exe` from [**Releases**](https://github.com/yafermys/PulseGlass/releases) and run it directly. You can also install it into Windows Apps anytime from **Settings → Install to OS Apps**.

### Linux
Download the package for your distribution from [**Releases**](https://github.com/yafermys/PulseGlass/releases):
- **Ubuntu / Debian / Mint / Pop!_OS:** `sudo apt install ./pulseglass_2.1.1_amd64.deb`
- **Fedora / RHEL / openSUSE:** `sudo dnf install ./pulseglass-2.1.1-1.x86_64.rpm`
- **Universal AppImage:** `chmod +x PulseGlass-2.1.1-x86_64.AppImage && ./PulseGlass-2.1.1-x86_64.AppImage`
- **Arch / Universal Tarball:** Extract `pulseglass-2.1.1-linux-x86_64.tar.gz` and run `./pulseglass` (or `./install.sh` to add to your desktop menu)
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
