# babbs (`v2.2.5` — Rust Edition)

> Formerly **PulseGlass** — now **`babbs`**!

A blazing-fast, ultra-lightweight, glassmorphic desktop hardware monitor, full standard desktop application, ultra-compact OSD summary strip, customizable theme & animated background studio, and system utility rewritten from scratch in **Rust** (`egui`/`eframe`) for **Windows** and **Linux**.

---

## 📸 Screenshots

### Standard Desktop Application Window (`Pencere` Mode — Native OS Window + Left Sidebar Navigation)
![Desktop Application Window](Assets/screenshots/desktop-window.png)

### Compact Widget & Ultra-Compact Summary Strip (Customizable Hotkey, default `Ctrl + Enter`)
| Compact Widget | Summary Strip (Pure OSD) |
| :---: | :---: |
| ![Compact Widget](Assets/screenshots/compact-widget.png) | ![Summary Strip](Assets/screenshots/summary-strip.png) |

### Detailed Dashboard & Complete Hardware Specifications
| Overview (RAM DDR/MHz + Live SSD R/W) | Hardware Details (All Brands/Models, RAM DDR/MHz, SSD R/W) |
| :---: | :---: |
| ![Detailed Overview](Assets/screenshots/detailed-overview.png) | ![Hardware Details](Assets/screenshots/hardware.png) |

### Theme & Media Studio (Images / Animated GIF / Video + Auto-Palette + 12 Minimal Presets)
![Theme Studio](Assets/screenshots/themes.png)

### Settings & Update Center
| Settings (Hotkeys, Safe Scaling, Summary OSD Style) | Update Center |
| :---: | :---: |
| ![Settings](Assets/screenshots/settings.png) | ![Update Center](Assets/screenshots/updates.png) |

---

## ✨ What's New in `v2.2.5`

- **Clean App Title (`babbs`):**
  - Window titlebar, Windows Installed Apps `DisplayName`, Start Menu / Desktop shortcuts, and Linux `.desktop` entries now display cleanly as **`babbs`** (no `"Hardware Monitor"` suffix), with automatic `DisplayName` sync on update.
- **Automatic `PulseGlass` → `babbs` System Migration on In-App Update:**
  - Updating from any legacy `PulseGlass` installation now automatically migrates the installation folder (`C:\Program Files\PulseGlass` → `C:\Program Files\babbs`), executable filename (`PulseGlass.exe` → `babbs.exe`), Windows Installed Apps registration (`DisplayName` & synced `DisplayVersion`), Start Menu & Desktop shortcuts (`babbs.lnk`), and Autostart entry cleanly on first launch — zero manual reinstall needed!
- **Full RAM Hardware Telemetry (DDR Generation, Rated & Active MHz, Bandwidth & Per-Stick Brand/Model):**
  - Pure native SMBIOS Type 17 parsing (`GetSystemFirmwareTable` on Windows / DMI on Linux, `< 0.5 ms`, zero Admin, zero PowerShell!) displaying exact **DDR generation** (`DDR3` / `DDR4` / `DDR5` / `LPDDR4` / `LPDDR5`), **rated & active MHz**, **populated/total slots**, **theoretical hardware peak bandwidth (`GB/s`)**, **live memory usage & live page I/O (`MB/s`)**, and **every physical RAM stick's Brand & Part Number** (with JEDEC manufacturer decoding).
- **SSD Hardware Max Read/Write Speed vs Live Read/Write Usage:**
  - Displays each drive's **Brand & Model** (including direct NVMe Identify Controller detection), **interface/PCIe link spec**, **hardware max sequential Read/Write speeds (`MB/s`)**, and **real-time current Read/Write throughput** (via English PDH counters on Windows / `/proc/diskstats` on Linux — live at all times, zero lag!).
- **Complete Brand & Model Discovery for Every Hardware Component:**
  - Dedicated **System / Laptop Brand & Model**, **Motherboard Brand & Model**, **BIOS Vendor & Version**, **CPU Socket & Full Model**, **Discrete & Integrated GPU Models**, **Per-Stick RAM Brand/Part Numbers**, **Physical SSD/HDD Models**, and **Active Network Adapter Brand/Model + Hardware Link Speed (`Gbps`/`Mbps`)**.
- **Ultra-Compact, Zero-Jitter Fixed Summary OSD:**
  - Stripped excess whitespace, margins, and bulky separators (`·` compact format) to make the Summary OSD as small and clean as possible while locking to an exact fixed worst-case envelope — zero clipping/overflow and zero box resizing when digits change from `0%` to `100%`!
- **Standard Desktop Application Window (`Pencere`), `babbs` Rebrand & Multi-Distro Support:**
  - True Windows 11 Settings / Discord-style left navigation sidebar + centered normal-Z-order native dark-titlebar window, optional desktop startup mode, customizable units, and seamless settings migration from `PulseGlass`.

---

## 🚀 Getting Started

### Windows
- **Option A — System Installer (Windows Installed Apps & Start Menu):**
  Download and run `babbs-Setup.exe` from [**Releases**](https://github.com/yafermys/babbs/releases) (also lets you extract Portable mode).
- **Option B — Portable (Single Executable):**
  Download `babbs.exe` from [**Releases**](https://github.com/yafermys/babbs/releases) and run it directly. You can also install it into Windows Apps anytime from **Settings → Install to OS Apps**.

### Linux
Download the package for your distribution from [**Releases**](https://github.com/yafermys/babbs/releases):
- **Ubuntu / Debian / Mint / Pop!_OS:** `sudo apt install ./babbs_2.2.5_amd64.deb`
- **Fedora / RHEL / openSUSE:** `sudo dnf install ./babbs-2.2.5-1.x86_64.rpm`
- **Universal AppImage:** `chmod +x babbs-2.2.5-x86_64.AppImage && ./babbs-2.2.5-x86_64.AppImage`
- **Arch / Universal Tarball:** Extract `babbs-2.2.5-linux-x86_64.tar.gz` and run `./babbs` (or `./install.sh` to add to your desktop menu)
- **Standalone Portable Binary:** `chmod +x babbs-linux-x86_64 && ./babbs-linux-x86_64`

### Build from Source (Windows & Linux)
```bash
# Portable executable
cargo build --release --bin babbs

# Windows standalone setup wizard (embeds target/release/babbs.exe)
cargo build --release --bin babbs-Setup --features embed-app
```

---

## 📄 License

This project is licensed under the MIT License.
